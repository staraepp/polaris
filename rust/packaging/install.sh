#!/bin/sh
# Installs Polaris (the native Rust app) on Linux from a GitHub release.
#   curl -fsSL https://polaris.sstarvfx.com/install.sh | sh
# The script installs the plain binary from the rolling `rust-latest` release
# by default; --deb, --appimage and --version TAG pick another package.
set -eu

repo=${POLARIS_REPO:-staraepp/polaris}
tag=${POLARIS_TAG:-rust-latest}
mode=tar
bin_dir=${POLARIS_BIN_DIR:-$HOME/.local/bin}
uninstall=0

say() { printf '%s\n' "$*"; }
die() { printf 'polaris-install: %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<EOF
Install Polaris (the native Rust app) on Linux.

  curl -fsSL https://polaris.sstarvfx.com/install.sh | sh

Downloads the latest main build (the rust-latest release) and installs the
plain binary as "polaris" in ~/.local/bin. Run it from the app menu or a
terminal.

Options:
  --deb          install the .deb package instead (Debian/Ubuntu, uses sudo)
  --appimage     install the AppImage instead
  --dir DIR      install the binary in DIR (default ~/.local/bin)
  --version TAG  install release TAG (default rust-latest; a rust-v* tag for a
                 tagged release)
  --uninstall    remove the installed binary and its menu entry
  --help         show this help

Environment:
  POLARIS_DOWNLOAD_BASE  download URL prefix to use instead of GitHub
                         (https://github.com/$repo/releases/download/\$tag)
EOF
}

while [ $# -gt 0 ]; do
  case $1 in
    --deb) mode=deb ;;
    --appimage) mode=appimage ;;
    --tar) mode=tar ;;
    --dir)
      [ $# -ge 2 ] || die "--dir needs a folder"
      bin_dir=$2
      shift
      ;;
    --dir=*) bin_dir=${1#*=} ;;
    --version)
      [ $# -ge 2 ] || die "--version needs a tag"
      tag=$2
      shift
      ;;
    --version=*) tag=${1#*=} ;;
    --uninstall) uninstall=1 ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
  shift
done

case $bin_dir in
  "~") bin_dir=$HOME ;;
  "~/"*) bin_dir=$HOME/${bin_dir#\~/} ;;
esac

data_dir=${XDG_DATA_HOME:-$HOME/.local/share}

if [ "$uninstall" = 1 ]; then
  removed=0
  for f in "$bin_dir/polaris" "$data_dir/applications/polaris-rust.desktop" \
    "$data_dir/icons/hicolor/256x256/apps/polaris-rust.png"; do
    if [ -e "$f" ]; then
      rm -f "$f"
      say "removed $f"
      removed=1
    fi
  done
  if [ "$removed" = 1 ]; then
    if command -v update-desktop-database >/dev/null 2>&1; then
      update-desktop-database "$data_dir/applications" >/dev/null 2>&1 || true
    fi
    say "Polaris removed. Your data in ~/.polaris was left alone; delete it to remove projects, settings and threads."
    say "A .deb install is removed with: sudo apt remove polaris-rust"
  else
    say "Nothing to remove in $bin_dir."
  fi
  exit 0
fi

os=$(uname -s 2>/dev/null || echo unknown)
if [ "$os" != Linux ]; then
  die "this script installs Polaris on Linux (this system is $os). Download the .dmg for macOS or the -setup.exe installer for Windows from https://github.com/$repo/releases"
fi

machine=$(uname -m)
case $machine in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) die "no Linux build for $machine (the builds are x86_64 and aarch64)" ;;
esac

if command -v ldd >/dev/null 2>&1; then
  if ldd --version 2>&1 | head -1 | grep -qi musl; then
    die "the Linux builds need glibc 2.35 or newer and do not run on musl systems (such as Alpine)"
  fi
fi
if command -v getconf >/dev/null 2>&1; then
  glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }' || true)
  if [ -n "${glibc:-}" ]; then
    if ! awk -v v="$glibc" 'BEGIN { split(v, a, "."); exit !((a[1] + 0 > 2) || (a[1] + 0 == 2 && a[2] + 0 >= 35)) }'; then
      die "the Linux builds need glibc 2.35 or newer (this system has $glibc)"
    fi
  fi
fi

base=${POLARIS_DOWNLOAD_BASE:-https://github.com/$repo/releases/download/$tag}

tmp=$(mktemp -d "${TMPDIR:-/tmp}/polaris-install.XXXXXX") || die "could not make a temporary folder"
cleanup() { rm -rf "$tmp"; }
trap cleanup 0
trap 'exit 1' HUP INT TERM

fetch() { # url, destination
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 --connect-timeout 20 "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -q --tries=3 -O "$2" "$1"
  else
    die "need curl or wget to download Polaris"
  fi
}

download() { # asset name, saved under $tmp under the same name
  name=$1
  say "Downloading $base/$name"
  fetch "$base/$name" "$tmp/$name" || die "could not download $base/$name"
  fetch "$base/$name.sha256" "$tmp/$name.sha256" 2>/dev/null || die "could not download the checksum for $name"
  expected=$(awk 'NR == 1 { print $1 }' "$tmp/$name.sha256")
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$name" | awk '{ print $1 }')
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$name" | awk '{ print $1 }')
  else
    say "Note: no sha256sum or shasum found; skipping the checksum check."
    return 0
  fi
  [ "$expected" = "$actual" ] || die "checksum mismatch for $name; the download may be corrupt, try again"
}

install_binary() { # source, destination
  dest=$2
  mkdir -p "$(dirname "$dest")" || die "could not create $(dirname "$dest")"
  if command -v install >/dev/null 2>&1; then
    install -m 755 "$1" "$dest" || die "could not write $dest"
  else
    cp "$1" "$dest" && chmod 755 "$dest" || die "could not write $dest"
  fi
}

check_libs() {
  if command -v ldd >/dev/null 2>&1; then
    missing=$(ldd "$1" 2>/dev/null | awk '/not found/ { print $1 }' | tr '\n' ' ' || true)
    if [ -n "$missing" ]; then
      printf 'polaris-install: warning: missing shared libraries: %s\n' "$missing" >&2
      say "Install fontconfig, libvulkan, libxkbcommon and libwayland-client (names vary by distro)."
    fi
  fi
}

path_hint() {
  case ":$PATH:" in
    *":$bin_dir:"*) say "Run: polaris" ;;
    *)
      say "Note: $bin_dir is not on your PATH."
      say "Run it as $bin_dir/polaris, or add it: export PATH=\"$bin_dir:\$PATH\""
      ;;
  esac
}

run_root() {
  if [ "$(id -u)" = 0 ]; then
    "$@"
  elif command -v sudo >/dev/null 2>&1; then
    sudo "$@"
  else
    die "this needs root; run the script as root or install sudo"
  fi
}

case $mode in
  tar)
    asset="Polaris-linux-$arch.tar.gz"
    download "$asset"
    mkdir "$tmp/unpack"
    tar -xzf "$tmp/$asset" -C "$tmp/unpack" || die "could not unpack $asset"
    install_binary "$tmp/unpack/polaris-rust" "$bin_dir/polaris"
    check_libs "$bin_dir/polaris"
    say "Installed Polaris at $bin_dir/polaris"
    path_hint
    say "The first start adds Polaris to your app menu."
    ;;
  appimage)
    asset="Polaris-linux-$arch.AppImage"
    download "$asset"
    install_binary "$tmp/$asset" "$bin_dir/polaris"
    check_libs "$bin_dir/polaris"
    say "Installed the AppImage at $bin_dir/polaris"
    path_hint
    say "The AppImage needs FUSE; if it will not start, run: $bin_dir/polaris --appimage-extract-and-run"
    ;;
  deb)
    asset="Polaris-linux-$arch.deb"
    download "$asset"
    if command -v apt-get >/dev/null 2>&1; then
      run_root apt-get install -y "$tmp/$asset" || die "apt-get could not install the package"
    elif command -v dpkg >/dev/null 2>&1; then
      run_root dpkg -i "$tmp/$asset" || die "dpkg could not install the package"
    else
      die "the .deb is for Debian and Ubuntu; use the default install or --appimage"
    fi
    say "Installed Polaris (package polaris-rust). Run: polaris-rust"
    ;;
esac

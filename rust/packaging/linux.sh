#!/bin/bash
# Packs the built binary as a tar.gz for any distro and a .deb for Debian and Ubuntu.
#   rust/packaging/linux.sh <x86_64|aarch64>
set -euo pipefail
arch=$1
case $arch in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  *) echo "unknown architecture: $arch" >&2; exit 2 ;;
esac
rust=$(cd "$(dirname "$0")/.." && pwd)
dist=$rust/../dist
work=$(mktemp -d)
mkdir -p "$dist"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$rust/Cargo.toml" | head -1)

mkdir "$work/tar"
install -m755 "$rust/target/release/polaris" "$work/tar/polaris-rust"
install -m644 "$rust/../LICENSE" "$work/tar/LICENSE"
tar -czf "$dist/Polaris-linux-$arch.tar.gz" -C "$work/tar" polaris-rust LICENSE

deb=$work/deb
install -Dm755 "$rust/target/release/polaris" "$deb/usr/bin/polaris-rust"
install -Dm644 "$rust/polaris-app/assets/polaris.png" "$deb/usr/share/icons/hicolor/256x256/apps/polaris-rust.png"
install -Dm644 "$rust/../LICENSE" "$deb/usr/share/doc/polaris-rust/copyright"
mkdir -p "$deb/usr/share/applications" "$deb/DEBIAN"
cat > "$deb/usr/share/applications/polaris-rust.desktop" <<'ENTRY'
[Desktop Entry]
Type=Application
Name=Polaris Rust
Comment=Coding agents in one native window
Exec=polaris-rust %U
Icon=polaris-rust
Terminal=false
Categories=Development;
StartupWMClass=polaris-rust
ENTRY
cat > "$deb/DEBIAN/control" <<CONTROL
Package: polaris-rust
Version: $version
Architecture: $deb_arch
Maintainer: staraepp (https://github.com/staraepp/polaris)
Depends: libc6 (>= 2.35), libfontconfig1, libxkbcommon0, libvulkan1
Recommends: git, curl, libwayland-client0
Suggests: bubblewrap, gh, openssh-client
Section: devel
Priority: optional
Description: Coding agents in one native window
 Runs Claude Code, Codex and OpenCode with your own accounts.
CONTROL
dpkg-deb --build --root-owner-group "$deb" "$dist/Polaris-linux-$arch.deb" >/dev/null
rm -rf "$work"

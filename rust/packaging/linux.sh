#!/bin/bash
# Packs the built binary as an AppImage and a tar.gz for any distro, and a .deb
# for Debian and Ubuntu.
#   rust/packaging/linux.sh <x86_64|aarch64>
set -euo pipefail
arch=$1
# The AppImage tool (1.9.1) and runtime (20251108) are pinned by checksum.
case $arch in
  x86_64)
    deb_arch=amd64
    tool_sum=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    runtime_sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    deb_arch=arm64
    tool_sum=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    runtime_sum=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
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
if command -v dpkg-deb >/dev/null; then
  dpkg-deb --build --root-owner-group "$deb" "$dist/Polaris-linux-$arch.deb" >/dev/null
elif [ -n "${CI:-}" ]; then
  echo "dpkg-deb is missing" >&2
  exit 1
else
  echo "dpkg-deb is missing: skipping the .deb" >&2
fi
fetch() { # url, sha256, file
  curl -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c - >/dev/null
  chmod +x "$3"
}
fetch "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" "$tool_sum" "$work/appimagetool"
fetch "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" "$runtime_sum" "$work/runtime"

app=$work/Polaris.AppDir
install -Dm755 "$rust/target/release/polaris" "$app/usr/bin/polaris"
install -Dm644 "$rust/polaris-app/assets/polaris.png" "$app/polaris-rust.png"
install -Dm644 "$rust/../LICENSE" "$app/usr/share/doc/polaris-rust/copyright"
sed 's/^Exec=polaris-rust /Exec=polaris /' "$deb/usr/share/applications/polaris-rust.desktop" > "$app/polaris-rust.desktop"
ln -s usr/bin/polaris "$app/AppRun"
ARCH=$arch "$work/appimagetool" --appimage-extract-and-run --no-appstream --runtime-file "$work/runtime" "$app" "$dist/Polaris-linux-$arch.AppImage"
rm -rf "$work"

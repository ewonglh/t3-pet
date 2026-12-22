#!/usr/bin/env bash
# Assembles an unsigned Linux preview .deb for t3-pet.
#
# Usage: bash scripts/release/make-linux-deb.sh [binary] [out-dir] [version] [arch] [icons-dir]
# Inputs may also be set via APP_BINARY, APP_OUT_DIR, APP_VERSION, APP_ARCH and APP_ICONS_DIR;
# arguments win. Relative paths resolve against the repo root. Defaults:
#   binary     target/release/t3pet-app
#   out-dir    dist
#   version    first `version = "..."` in the workspace Cargo.toml
#   arch       `uname -m`
#   icons-dir  build/icons
#
# Outputs:
#   <out-dir>/t3-pet_<version>_<deb-arch>.deb
set -euo pipefail

fail() {
  echo "make-linux-deb: $*" >&2
  exit 1
}

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/../.." && pwd)"

resolve() {
  case "$1" in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s\n' "$repo_root/$1" ;;
  esac
}

binary="$(resolve "${1:-${APP_BINARY:-target/release/t3pet-app}}")"
out_dir="$(resolve "${2:-${APP_OUT_DIR:-dist}}")"
version="${3:-${APP_VERSION:-}}"
arch="${4:-${APP_ARCH:-}}"
icons_dir="$(resolve "${5:-${APP_ICONS_DIR:-build/icons}}")"

if [ -z "$version" ]; then
  version="$(sed -nE 's/^version = "([^"]+)".*/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
fi
[ -n "$version" ] || fail "could not read the workspace version from $repo_root/Cargo.toml; set APP_VERSION"
case "$version" in
  */*|*' '*) fail "invalid version '$version'; set APP_VERSION to a plain version such as 0.7.2" ;;
esac

if [ -z "$arch" ]; then
  arch="$(uname -m)"
fi
case "$arch" in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  armv7l) deb_arch=armhf ;;
  i686) deb_arch=i386 ;;
  amd64|arm64|armhf|i386) deb_arch="$arch" ;;
  *) fail "unsupported architecture '$arch'; expected x86_64, aarch64, armv7l, i686, amd64, arm64, armhf or i386 (set APP_ARCH)" ;;
esac

[ -f "$binary" ] || fail "binary not found: $binary (build it first: cargo build --locked --release -p t3pet-app)"
[ -x "$binary" ] || fail "binary is not executable: $binary"

[ -d "$icons_dir" ] || fail "icons directory not found: $icons_dir (build the app first: cargo build --locked --release -p t3pet-app)"
# build.rs writes build/icons/hicolor/<size>x<size>/apps/t3-pet.png; accept either build/icons
# (the default) or the hicolor directory itself.
if [ -d "$icons_dir/hicolor" ]; then
  hicolor_dir="$icons_dir/hicolor"
else
  hicolor_dir="$icons_dir"
fi
[ -f "$hicolor_dir/256x256/apps/t3-pet.png" ] || fail "missing icon: $hicolor_dir/256x256/apps/t3-pet.png (build.rs writes the icons on Linux; build the app first)"

[ -f "$repo_root/LICENSE" ] || fail "LICENSE not found: $repo_root/LICENSE"

command -v dpkg-deb >/dev/null 2>&1 || fail "dpkg-deb not found (install dpkg: sudo apt-get install dpkg)"

stage_dir="$out_dir/t3-pet_${version}_${deb_arch}"
deb="$out_dir/t3-pet_${version}_${deb_arch}.deb"

mkdir -p "$out_dir"
rm -rf "$stage_dir"
rm -f "$deb"

mkdir -p \
  "$stage_dir/DEBIAN" \
  "$stage_dir/usr/bin" \
  "$stage_dir/usr/share/applications" \
  "$stage_dir/usr/share/doc/t3-pet"

# The newest glibc the binary asks for: apt then refuses the package on an older system, instead of
# installing an app that cannot start.
glibc="$(grep -aoE 'GLIBC_2\.[0-9]+' "$binary" | sed 's/^GLIBC_//' | sort -Vu | tail -n 1 || true)"
[ -n "$glibc" ] || fail "could not read the glibc version $binary needs"

# winit opens the X11 libraries at run time, so ldd does not list them. The pet cannot draw without
# Vulkan or EGL.
cat > "$stage_dir/DEBIAN/control" <<CONTROL
Package: t3-pet
Version: ${version}
Architecture: ${deb_arch}
Maintainer: ewonglh <alternativeley@gmail.com>
Section: utils
Priority: optional
Depends: libc6 (>= ${glibc}), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxrandr2, libssl3 | libssl3t64, zlib1g, libzstd1, libvulkan1 | libegl1
Recommends: mesa-vulkan-drivers | libgl1-mesa-dri
Description: T3 Pet desktop overlay (X11 preview)
 Unsigned preview build of the T3 Pet overlay for X11 desktops; installs the binary, a desktop entry and hicolor icons.
CONTROL
[ -s "$stage_dir/DEBIAN/control" ] || fail "could not write $stage_dir/DEBIAN/control"
chmod 644 "$stage_dir/DEBIAN/control"

cp "$binary" "$stage_dir/usr/bin/t3pet-app" || fail "could not copy $binary to $stage_dir/usr/bin/t3pet-app"
chmod 755 "$stage_dir/usr/bin/t3pet-app" || fail "could not make $stage_dir/usr/bin/t3pet-app executable"

cat > "$stage_dir/usr/share/applications/t3-pet.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=T3 Pet
Comment=Desktop pet that follows your T3 Code sessions
Exec=/usr/bin/t3pet-app
Icon=t3-pet
Terminal=false
Categories=Utility;
StartupNotify=false
DESKTOP
[ -s "$stage_dir/usr/share/applications/t3-pet.desktop" ] || fail "could not write $stage_dir/usr/share/applications/t3-pet.desktop"
chmod 644 "$stage_dir/usr/share/applications/t3-pet.desktop"

icon_count=0
for size_dir in "$hicolor_dir"/*x*/; do
  [ -d "$size_dir" ] || continue
  size="$(basename "$size_dir")"
  src="$size_dir/apps/t3-pet.png"
  [ -f "$src" ] || continue
  dest_dir="$stage_dir/usr/share/icons/hicolor/$size/apps"
  mkdir -p "$dest_dir"
  cp "$src" "$dest_dir/t3-pet.png" || fail "could not copy $src to $dest_dir/t3-pet.png"
  chmod 644 "$dest_dir/t3-pet.png" || fail "could not chmod $dest_dir/t3-pet.png"
  icon_count=$((icon_count + 1))
done
[ "$icon_count" -gt 0 ] || fail "no <size>x<size>/apps/t3-pet.png icons found in $hicolor_dir"

cp "$repo_root/LICENSE" "$stage_dir/usr/share/doc/t3-pet/copyright" || fail "could not copy $repo_root/LICENSE to $stage_dir/usr/share/doc/t3-pet/copyright"
chmod 644 "$stage_dir/usr/share/doc/t3-pet/copyright" || fail "could not chmod $stage_dir/usr/share/doc/t3-pet/copyright"

dpkg-deb --root-owner-group --build "$stage_dir" "$deb" || fail "dpkg-deb could not build $deb"
[ -f "$deb" ] || fail "dpkg-deb did not produce $deb"

rm -rf "$stage_dir"

echo "make-linux-deb: built $deb ($version, $deb_arch, $icon_count icons)"

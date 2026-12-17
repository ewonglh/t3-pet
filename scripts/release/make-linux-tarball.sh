#!/usr/bin/env bash
# Assembles an unsigned Linux preview tarball for t3-pet.
#
# Usage: bash scripts/release/make-linux-tarball.sh [binary] [out-dir] [version] [arch]
# Inputs may also be set via APP_BINARY, APP_OUT_DIR, APP_VERSION and APP_ARCH; arguments win.
# Relative paths resolve against the repo root. Defaults:
#   binary   target/release/t3pet-app
#   out-dir  dist
#   version  first `version = "..."` in the workspace Cargo.toml
#   arch     `uname -m`
#
# Outputs:
#   <out-dir>/t3pet-app-linux-<arch>/t3pet-app
#   <out-dir>/t3pet-app-linux-<arch>/LICENSE
#   <out-dir>/t3pet-app-linux-<arch>/README-linux-preview.txt
#   <out-dir>/t3pet-app-linux-<arch>.tar.gz
set -euo pipefail

fail() {
  echo "make-linux-tarball: $*" >&2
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

if [ -z "$version" ]; then
  version="$(sed -nE 's/^version = "([^"]+)".*/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
fi
[ -n "$version" ] || fail "could not read the workspace version from $repo_root/Cargo.toml; set APP_VERSION"

if [ -z "$arch" ]; then
  arch="$(uname -m)"
fi
case "$arch" in
  ""|.|..|*/*) fail "invalid architecture '$arch'; set APP_ARCH to a plain machine name such as x86_64" ;;
esac

[ -f "$binary" ] || fail "binary not found: $binary (build it first: cargo build --locked --release -p t3pet-app)"
[ -x "$binary" ] || fail "binary is not executable: $binary"

[ -f "$repo_root/LICENSE" ] || fail "LICENSE not found: $repo_root/LICENSE"

command -v tar >/dev/null 2>&1 || fail "tar not found"

stage_name="t3pet-app-linux-$arch"
stage_dir="$out_dir/$stage_name"
tarball="$out_dir/$stage_name.tar.gz"

mkdir -p "$out_dir"
rm -rf "$stage_dir"
rm -f "$tarball"
mkdir -p "$stage_dir"

cp "$binary" "$stage_dir/t3pet-app" || fail "could not copy $binary to $stage_dir/t3pet-app"
chmod +x "$stage_dir/t3pet-app" || fail "could not make $stage_dir/t3pet-app executable"
cp "$repo_root/LICENSE" "$stage_dir/LICENSE" || fail "could not copy $repo_root/LICENSE to $stage_dir/LICENSE"

cat > "$stage_dir/README-linux-preview.txt" <<README
t3-pet ${version} - unsigned Linux preview (X11)

This tarball is an unsigned preview built for X11, including XWayland on
Wayland desktops. Wayland itself is not implemented yet.

Run it from a terminal:

    ./t3pet-app

Runtime needs:
- X11 (libx11) and libxkbcommon, plus OpenSSL where the build requires it.
- A Secret Service provider (over D-Bus) to store the pairing token.
- A StatusNotifier host for the tray icon; GNOME needs an extension.
README
[ -s "$stage_dir/README-linux-preview.txt" ] || fail "could not write $stage_dir/README-linux-preview.txt"

tar -czf "$tarball" -C "$out_dir" "$stage_name" || fail "could not package $tarball"

echo "make-linux-tarball: built $stage_dir ($version)"
echo "make-linux-tarball: packaged $tarball"
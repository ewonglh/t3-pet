#!/usr/bin/env bash
# Assembles the macOS app bundle for t3-pet, ad-hoc signs it, and zips it for CI.
#
# Usage: bash scripts/release/make-macos-app.sh [binary] [out-dir] [version]
# Inputs may also be set via APP_BINARY, APP_OUT_DIR and APP_VERSION; arguments win.
# Relative paths resolve against the repo root. Defaults:
#   binary   target/release/t3pet-app
#   out-dir  dist
#   version  first `version = "..."` in the workspace Cargo.toml
#
# Outputs:
#   <out-dir>/t3-pet.app/Contents/MacOS/t3pet-app
#   <out-dir>/t3-pet.app/Contents/Info.plist
#   <out-dir>/t3-pet.app/Contents/PkgInfo
#   <out-dir>/t3pet-app-macos.zip
set -euo pipefail

fail() {
  echo "make-macos-app: $*" >&2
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

if [ -z "$version" ]; then
  version="$(sed -nE 's/^version = "([^"]+)".*/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
fi
[ -n "$version" ] || fail "could not read the workspace version from $repo_root/Cargo.toml; set APP_VERSION"

[ -f "$binary" ] || fail "binary not found: $binary (build it first: cargo build --locked --release -p t3pet-app)"
[ -x "$binary" ] || fail "binary is not executable: $binary"

for tool in codesign ditto; do
  command -v "$tool" >/dev/null 2>&1 || fail "$tool not found; run this on macOS"
done

app_dir="$out_dir/t3-pet.app"
contents_dir="$app_dir/Contents"
macos_dir="$contents_dir/MacOS"
executable="$macos_dir/t3pet-app"
zip_path="$out_dir/t3pet-app-macos.zip"

mkdir -p "$out_dir"
rm -rf "$app_dir"
rm -f "$zip_path"
mkdir -p "$macos_dir"

cp "$binary" "$executable" || fail "could not copy $binary to $executable"
chmod +x "$executable" || fail "could not make $executable executable"

printf 'APPL????' > "$contents_dir/PkgInfo" || fail "could not write $contents_dir/PkgInfo"

cat > "$contents_dir/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>t3-pet</string>
	<key>CFBundleDisplayName</key>
	<string>t3-pet</string>
	<key>CFBundleIdentifier</key>
	<string>dev.t3.pet</string>
	<key>CFBundleExecutable</key>
	<string>t3pet-app</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${version}</string>
	<key>CFBundleVersion</key>
	<string>${version}</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>LSUIElement</key>
	<true/>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>
PLIST
[ -s "$contents_dir/Info.plist" ] || fail "could not write $contents_dir/Info.plist"

codesign --force --deep --sign - "$app_dir" || fail "codesign failed for $app_dir"
codesign --verify --deep --strict --verbose=2 "$app_dir" || fail "codesign verification failed for $app_dir"
ditto -c -k --keepParent "$app_dir" "$zip_path" || fail "could not package $zip_path"

echo "make-macos-app: built $app_dir ($version)"
echo "make-macos-app: packaged $zip_path"
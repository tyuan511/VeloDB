#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "Usage: $0 <arm64-binary> <version> <output-directory>" >&2
  exit 2
fi

binary=$1
version=$2
output_dir=$3

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a version in X.Y.Z format, got $version." >&2
  exit 2
fi
if [[ "$(lipo -archs "$binary")" != arm64 ]]; then
  echo "Expected an arm64-only macOS binary at $binary." >&2
  exit 1
fi

repo_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$output_dir"
staging=$(mktemp -d "$output_dir/.velodb-package.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT

image_root="$staging/image"
app="$image_root/VeloDB.app"
contents="$app/Contents"

mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$binary" "$contents/MacOS/velodb"
ln -s /Applications "$image_root/Applications"

cp "$repo_root/assets/AppIcon.icns" "$contents/Resources/AppIcon.icns"
cp "$repo_root/macos/Info.plist" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $version" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $version" "$contents/Info.plist"

python3 "$repo_root/scripts/bundle-driver-runtime.py" "$contents"
plutil -lint "$contents/Info.plist"
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$contents/Helpers/uv"
  codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$app"
else
  codesign --force --sign - "$contents/Helpers/uv"
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"

name="VeloDB-v${version}-macos-arm64.dmg"
hdiutil create -quiet -srcfolder "$image_root" -volname VeloDB -fs HFS+ -format UDZO "$staging/$name"
hdiutil verify -quiet "$staging/$name"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$staging/$name"
  codesign --verify --strict "$staging/$name"
fi

if [[ -n "${APPLE_API_KEY_PATH:-}" && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
  xcrun notarytool submit "$staging/$name" \
    --key "$APPLE_API_KEY_PATH" \
    --key-id "$APPLE_API_KEY_ID" \
    --issuer "$APPLE_API_ISSUER_ID" \
    --wait
  xcrun stapler staple "$staging/$name"
  xcrun stapler validate "$staging/$name"
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_ID_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
  xcrun notarytool submit "$staging/$name" \
    --apple-id "$APPLE_ID" \
    --password "$APPLE_ID_PASSWORD" \
    --team-id "$APPLE_TEAM_ID" \
    --wait
  xcrun stapler staple "$staging/$name"
  xcrun stapler validate "$staging/$name"
fi

mv -f "$staging/$name" "$output_dir/$name"
printf 'Created %s\n' "$output_dir/$name"

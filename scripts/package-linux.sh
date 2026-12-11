#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "Usage: $0 <binary-directory> <version> <output-directory>" >&2
  exit 2
fi

binary_dir=$1
version=$2
output_dir=$3

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Expected a version in X.Y.Z format, got $version." >&2
  exit 2
fi

for name in velodeck velodeck-mcp; do
  if [[ ! -x "$binary_dir/$name" ]]; then
    echo "Expected a built binary at $binary_dir/$name." >&2
    exit 1
  fi
done

repo_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$output_dir"

name="VeloDeck-v${version}-linux-x86_64"
archive="$output_dir/$name.tar.gz"
staging=$(mktemp -d "$output_dir/.velodeck-package.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT

folder="$staging/$name"
mkdir -p "$folder"
install -m 755 "$binary_dir/velodeck" "$folder/velodeck"
install -m 755 "$binary_dir/velodeck-mcp" "$folder/velodeck-mcp"
cp "$repo_root/README.md" "$folder/README.md"

tar -czf "$archive" -C "$staging" "$name"
rm -rf "$folder"
printf 'Created %s\n' "$archive"

#!/usr/bin/env bash
set -euo pipefail

tag="${1:-${GITHUB_REF_NAME:-}}"
if [[ ! "$tag" =~ ^v([0-9]+)\.([0-9]+)\.([0-9]+)$ ]]; then
  echo "Expected a release tag like v0.1.0, got: ${tag:-<empty>}" >&2
  exit 1
fi

version="${tag#v}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

cargo_version="$(awk '
  /^\[workspace\.package\]/ { in_section=1; next }
  /^\[/ { in_section=0 }
  in_section && /^version[[:space:]]*=[[:space:]]*"/ {
    sub(/^version[[:space:]]*=[[:space:]]*"/, "")
    sub(/".*/, "")
    print
    exit
  }
' "$root/Cargo.toml")"

ios_version="$(awk '
  /<key>CFBundleShortVersionString<\/key>/ {
    getline
    sub(/.*<string>/, "")
    sub(/<\/string>.*/, "")
    print
    exit
  }
' "$root/ios/Info.plist")"

for entry in "Cargo:$cargo_version" "iOS:$ios_version"; do
  name="${entry%%:*}"
  actual="${entry#*:}"
  if [[ "$actual" != "$version" ]]; then
    echo "$name version mismatch: tag is $version, metadata is ${actual:-<empty>}" >&2
    exit 1
  fi
done

if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
  printf 'version=%s\n' "$version" >> "$GITHUB_OUTPUT"
else
  printf 'version=%s\n' "$version"
fi

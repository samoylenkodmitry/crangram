#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
TARGET="${1:-aarch64-apple-ios-sim}"
PROFILE="${PROFILE:-debug}"
APP_NAME="CranGram"

case "$PROFILE" in
  release) PROFILE_FLAG="--release" ;;
  debug)
    # Match the release panic strategy. Unwinding the debug app exceeds
    # the Darwin compact unwind table's 24-bit offset range.
    export CARGO_PROFILE_DEV_PANIC=abort
    PROFILE_FLAG=""
    ;;
  *) echo "PROFILE must be 'debug' or 'release', got '$PROFILE'" >&2; exit 1 ;;
esac

export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-16.0}"

cargo build --locked --manifest-path "$ROOT/Cargo.toml" \
  -p crangram-app --bin crangram-ios \
  --target "$TARGET" --no-default-features --features "${CRANGRAM_IOS_FEATURES:-ios}" $PROFILE_FLAG >&2

BIN="$ROOT/target/$TARGET/$PROFILE/crangram-ios"
APP="$ROOT/target/$TARGET/$PROFILE/$APP_NAME.app"

rm -rf "$APP"
mkdir -p "$APP"
cp "$BIN" "$APP/$APP_NAME"
cp "$ROOT/ios/Info.plist" "$APP/Info.plist"
python3 "$ROOT/scripts/release/apple-version.py" "$APP/Info.plist"
cp "$ROOT/platform/apple/PrivacyInfo.xcprivacy" "$APP/PrivacyInfo.xcprivacy"

USAGE="$ROOT/target/cranpose/crangram-app-usage.plist"
if [ -f "$USAGE" ]; then
  /usr/libexec/PlistBuddy -c "Merge $USAGE" "$APP/Info.plist" >/dev/null
fi

case "$TARGET" in
  *-sim) ICON_PLATFORM="iphonesimulator" ;;
  *) ICON_PLATFORM="iphoneos" ;;
esac
ICON_PLIST="$ROOT/target/$TARGET/$PROFILE/app-icon.plist"
xcrun actool "$ROOT/ios/Assets.xcassets" \
  --compile "$APP" \
  --platform "$ICON_PLATFORM" \
  --minimum-deployment-target "$IPHONEOS_DEPLOYMENT_TARGET" \
  --target-device iphone --target-device ipad \
  --app-icon AppIcon \
  --output-partial-info-plist "$ICON_PLIST" \
  --output-format human-readable-text --notices --warnings --errors >&2
/usr/libexec/PlistBuddy -c "Merge $ICON_PLIST" "$APP/Info.plist" >/dev/null

build_version="$(xcrun vtool -show-build-version "$APP/$APP_NAME" 2>/dev/null || true)"
case "$build_version" in
  *LC_BUILD_VERSION*) ;;
  *)
    echo "$APP_NAME carries no LC_BUILD_VERSION -- iOS will run it letterboxed." >&2
    echo "$build_version" >&2
    exit 1
    ;;
esac

if [ "${CRANGRAM_UNSIGNED:-false}" != "true" ]; then
  if [ -n "${CODESIGN_ENTITLEMENTS:-}" ]; then
    codesign --force --sign "${CODESIGN_IDENTITY:--}" --entitlements "$CODESIGN_ENTITLEMENTS" "$APP" >&2
  else
    codesign --force --sign "${CODESIGN_IDENTITY:--}" "$APP" >&2
  fi
fi

echo "$APP"

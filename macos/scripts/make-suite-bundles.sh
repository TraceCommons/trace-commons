#!/usr/bin/env bash
# Derive the fork's two other NEAR AI apps from a built Gateway bundle.
#
# The Apps Manager and the standalone Chat are the Gateway's executable in
# bundles of their own: the same code, dylib and resources, with a different
# identifier, name and NearAIAppRole in Info.plist (see
# Sources/TraceCommonsApp/Suite/AppRole.swift). Run make-app-bundle.sh
# first; this copies its output and re-signs each copy ad hoc.
#
# Fork-only, development bundles: no release signing, no DMG. Both copies
# keep the Gateway's icon until they have their own.
#
# usage: make-suite-bundles.sh [output-dir]   (default: .build/suite)
set -euo pipefail

cd "$(dirname "$0")/.."
PACKAGE_DIR="$PWD"
# shellcheck source=channel.sh
. ./scripts/channel.sh
load_channel

SOURCE="$PACKAGE_DIR/.build/$TC_BUNDLE_NAME.app"
OUT="${1:-$PACKAGE_DIR/.build/suite}"
if [ ! -d "$SOURCE" ]; then
  echo "FATAL: no $SOURCE -- run scripts/make-app-bundle.sh first" >&2
  exit 1
fi

feature_env="$(/usr/libexec/PlistBuddy -c "Print :TCFeatureEnvironment" "$SOURCE/Contents/Info.plist" 2>/dev/null || true)"
if [ "$feature_env" = "production" ]; then
  echo "FATAL: $SOURCE uses the production feature profile (near_ai_apps_suite_v1 omitted) -- build with TC_CHANNEL=staging" >&2
  exit 1
fi

mkdir -p "$OUT"
rm -rf "$OUT/$TC_BUNDLE_NAME.app"
ditto "$SOURCE" "$OUT/$TC_BUNDLE_NAME.app"

derive() {
  local role="$1" name="$2" suffix="$3"
  local app="$OUT/$name.app"
  local plist="$app/Contents/Info.plist"
  rm -rf "$app"
  ditto "$SOURCE" "$app"
  /usr/libexec/PlistBuddy \
    -c "Set :CFBundleIdentifier $TC_BUNDLE_ID$suffix" \
    -c "Set :CFBundleName $name" \
    -c "Set :CFBundleDisplayName $name" \
    -c "Add :NearAIAppRole string $role" \
    -c "Delete :LSHasLocalizedDisplayName" \
    -c "Delete :CFBundleURLTypes" \
    -c "Delete :SUFeedURL" \
    -c "Set :SUEnableAutomaticChecks false" \
    "$plist" 2>/dev/null || true
  # Each key again, loudly: the batch above tolerates the keys a channel
  # may not carry, so the ones this script exists for are checked here.
  for want in "CFBundleIdentifier=$TC_BUNDLE_ID$suffix" "CFBundleName=$name" "NearAIAppRole=$role"; do
    key="${want%%=*}"
    got="$(/usr/libexec/PlistBuddy -c "Print :$key" "$plist")"
    if [ "$got" != "${want#*=}" ]; then
      echo "FATAL: $app has $key '$got', expected '${want#*=}'" >&2
      exit 1
    fi
  done
  # The Gateway's display name must not follow into the copies.
  rm -rf "$app/Contents/Resources/en.lproj/InfoPlist.strings"
  codesign --force --sign - --timestamp=none "$app" >/dev/null 2>&1
  echo "built $app"
}

derive apps-manager "NEAR AI Apps Manager" ".apps-manager"
derive chat "NEAR AI Chat" ".chat"
codesign --force --sign - --timestamp=none "$OUT/$TC_BUNDLE_NAME.app" >/dev/null 2>&1 || true
echo "suite in $OUT"

#!/usr/bin/env bash
# Derive the fork's other NEAR AI app, the standalone Chat, from a built
# Gateway bundle.
#
# Chat is the Gateway's executable in a bundle of its own: the same code,
# dylib and resources, with a different identifier, name and NearAIAppRole
# in Info.plist (see Sources/TraceCommonsApp/Suite/AppRole.swift). Run
# make-app-bundle.sh first; this copies its output and re-signs the copy ad
# hoc.
#
# The Apps Manager is retired (Ron, 2026-12-14; NearAISuite.hasAppsManager):
# its list is Explore, in Chat and on the Gateway's Home. It is no longer
# built, and a copy an earlier run left in the output folder is removed.
#
# Fork-only, development bundles: no release signing, no DMG. The copy
# keeps the Gateway's icon until it has its own.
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

rm -rf "$OUT/NEAR AI Apps Manager.app"
derive chat "NEAR AI Chat" ".chat"
codesign --force --sign - --timestamp=none "$OUT/$TC_BUNDLE_NAME.app" >/dev/null 2>&1 || true
echo "suite in $OUT"

#!/usr/bin/env bash
# Derive the standalone NEAR AI Chat app from a built Gateway bundle.
#
# Chat is the Gateway's executable in a bundle of its own (chat-bundle.sh).
# Run make-app-bundle.sh first; this copies its output and re-signs the copy
# ad hoc.
#
# The Apps Manager is retired (Ron, 2026-12-14; NearAISuite.hasAppsManager):
# its list is Explore, in Chat and on the Gateway's Home. It is no longer
# built, and a copy an earlier run left in the output folder is removed.
#
# These are development bundles: no release signing, no DMG, no update feed.
# The release Chat is built by make-release-dmg.sh with TC_RELEASE_CHAT=1.
# The Chat copy keeps the Gateway's icon until it has its own.
#
# usage: make-suite-bundles.sh [output-dir]   (default: .build/suite)
set -euo pipefail

cd "$(dirname "$0")/.."
PACKAGE_DIR="$PWD"
# shellcheck source=channel.sh
. ./scripts/channel.sh
# shellcheck source=chat-bundle.sh
. ./scripts/chat-bundle.sh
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

rm -rf "$OUT/NEAR AI Apps Manager.app"
# A channel without Chat release values (staging) still gets a development
# copy, under the same derived id and the default name.
CHAT_NAME="${TC_CHAT_BUNDLE_NAME:-NEAR AI Chat}"
derive_chat_bundle "$SOURCE" "$OUT/$CHAT_NAME.app" "$TC_BUNDLE_ID.chat" "$CHAT_NAME"
codesign --force --sign - --timestamp=none "$OUT/$CHAT_NAME.app" >/dev/null 2>&1
echo "built $OUT/$CHAT_NAME.app"
codesign --force --sign - --timestamp=none "$OUT/$TC_BUNDLE_NAME.app" >/dev/null 2>&1 || true
echo "suite in $OUT"

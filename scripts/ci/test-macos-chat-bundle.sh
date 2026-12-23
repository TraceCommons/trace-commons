#!/usr/bin/env bash
# The NEAR AI Chat bundle derived from a Gateway bundle (chat-bundle.sh), and
# the channel values that drive it (channel.sh).
#
# - production carries every Chat value and derives Chat's bundle id from the
#   Gateway's; staging carries none; a channel file with only some is refused;
# - a release copy has Chat's identity and role, its own feed, the Gateway's
#   Sparkle key, and none of the Gateway's URL types or display-name strings;
# - a development copy has no feed and never checks;
# - a release copy of a bundle with no Sparkle key is refused.
#
# Seconds, no build. Needs PlistBuddy, so it runs on macOS (clients.yml).
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
failures=0
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

fail() {
  echo "FAIL: $*" >&2
  failures=$((failures + 1))
}
pass() { echo "ok: $*"; }

channel() {
  env -u TC_FEATURE_PROFILE TC_CHANNEL="$1" bash -c '
    source "$2/macos/scripts/channel.sh"
    load_channel && printf "%s|%s|%s\n" "$TC_CHANNEL_HAS_CHAT" "${TC_CHAT_BUNDLE_ID:-}" "${TC_CHAT_SPARKLE_FEED_URL:-}"
  ' _ "$1" "${2:-$repo}" 2>/dev/null
}

got="$(channel production)" || got="refused"
want="1|ai.tracecommons.shell.chat|https://storage.googleapis.com/tracecommons-flatpak/updates/appcast-chat.xml"
[[ "$got" == "$want" ]] && pass "production carries Chat's values" || fail "production gave '$got', expected '$want'"
got="$(channel staging)" || got="refused"
[[ "$got" == "0||" ]] && pass "staging carries no Chat values" || fail "staging gave '$got'"

# A production file with one Chat key dropped is refused.
mkdir -p "$scratch/tree/macos/scripts" "$scratch/tree/macos/channels" "$scratch/tree/scripts"
cp "$repo/macos/scripts/channel.sh" "$scratch/tree/macos/scripts/"
cp -R "$repo/scripts/feature-flags" "$scratch/tree/scripts/"
mkdir -p "$scratch/tree/crates/trace-commons-contributor"
cp -R "$repo/crates/trace-commons-contributor/feature-flags" "$scratch/tree/crates/trace-commons-contributor/"
cp "$repo/macos/channels/"*.env "$scratch/tree/macos/channels/"
# The copy loads as it stands, so a refusal below is the dropped key's.
if channel production "$scratch/tree" >/dev/null; then
  pass "the copied tree loads production"
else
  fail "the copied tree does not load production, so the refusals below prove nothing"
fi
for key in TC_CHAT_PROFILE TC_CHAT_SPARKLE_FEED_URL; do
  grep -v "^$key=" "$repo/macos/channels/production.env" >"$scratch/tree/macos/channels/production.env"
  if channel production "$scratch/tree" >/dev/null; then
    fail "a production file without $key was accepted"
  else
    pass "a production file without $key is refused"
  fi
done

if [[ ! -x /usr/libexec/PlistBuddy ]]; then
  fail "PlistBuddy is needed to check the derived bundle"
else
  # shellcheck source=../../macos/scripts/chat-bundle.sh
  source "$repo/macos/scripts/chat-bundle.sh"
  gateway="$scratch/Near.ai.app"
  mkdir -p "$gateway/Contents/MacOS" "$gateway/Contents/Resources/en.lproj"
  cat >"$gateway/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>ai.tracecommons.shell</string>
  <key>CFBundleName</key><string>Near.ai</string>
  <key>CFBundleExecutable</key><string>TraceCommonsApp</string>
  <key>LSHasLocalizedDisplayName</key><true/>
  <key>CFBundleURLTypes</key>
  <array><dict><key>CFBundleURLSchemes</key><array><string>tracecommons</string></array></dict></array>
  <key>SUFeedURL</key><string>https://example.invalid/appcast.xml</string>
  <key>SUPublicEDKey</key><string>KEY</string>
  <key>SUEnableAutomaticChecks</key><true/>
</dict>
</plist>
EOF
  echo '"CFBundleDisplayName" = "NEAR AI Gateway";' >"$gateway/Contents/Resources/en.lproj/InfoPlist.strings"
  read_key() { /usr/libexec/PlistBuddy -c "Print :$2" "$1/Contents/Info.plist" 2>/dev/null; }

  chat="$scratch/release/NEAR AI Chat.app"
  feed="https://example.invalid/appcast-chat.xml"
  if derive_chat_bundle "$gateway" "$chat" ai.tracecommons.shell.chat "NEAR AI Chat" "$feed" >/dev/null 2>&1; then
    for want in "CFBundleIdentifier=ai.tracecommons.shell.chat" "CFBundleName=NEAR AI Chat" \
      "CFBundleDisplayName=NEAR AI Chat" "NearAIAppRole=chat" "SUFeedURL=$feed" \
      "SUPublicEDKey=KEY" "SUEnableAutomaticChecks=true"; do
      got="$(read_key "$chat" "${want%%=*}")"
      [[ "$got" == "${want#*=}" ]] && pass "release copy: ${want%%=*}" ||
        fail "release copy has ${want%%=*} '$got', expected '${want#*=}'"
    done
    read_key "$chat" CFBundleURLTypes >/dev/null && fail "release copy claims the Gateway's URL types" ||
      pass "release copy claims no URL types"
    [[ -e "$chat/Contents/Resources/en.lproj/InfoPlist.strings" ]] &&
      fail "release copy keeps the Gateway's display-name strings" || pass "release copy drops the Gateway's strings"
    [[ "$(read_key "$gateway" CFBundleIdentifier)" == ai.tracecommons.shell ]] &&
      pass "the Gateway bundle is left as it was" || fail "deriving Chat changed the Gateway bundle"
  else
    fail "the release copy was refused"
  fi

  dev="$scratch/dev/NEAR AI Chat.app"
  if derive_chat_bundle "$gateway" "$dev" ai.tracecommons.shell.chat "NEAR AI Chat" >/dev/null 2>&1; then
    read_key "$dev" SUFeedURL >/dev/null && fail "development copy has a feed" || pass "development copy has no feed"
    [[ "$(read_key "$dev" SUEnableAutomaticChecks)" == false ]] &&
      pass "development copy never checks" || fail "development copy checks for updates"
  else
    fail "the development copy was refused"
  fi

  /usr/libexec/PlistBuddy -c "Delete :SUPublicEDKey" "$gateway/Contents/Info.plist"
  if derive_chat_bundle "$gateway" "$scratch/nokey/NEAR AI Chat.app" ai.tracecommons.shell.chat \
    "NEAR AI Chat" "$feed" >/dev/null 2>&1; then
    fail "a release copy of a bundle with no Sparkle key was accepted"
  else
    pass "a release copy of a bundle with no Sparkle key is refused"
  fi
fi

if ((failures > 0)); then
  echo "$failures Chat bundle check(s) failed." >&2
  exit 1
fi
echo "the Chat bundle derives as it should"

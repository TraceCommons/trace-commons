#!/usr/bin/env bash
# Derive the standalone NEAR AI Chat bundle from a built Gateway bundle.
#
# Sourced by make-suite-bundles.sh (development) and make-release-dmg.sh
# (release). Chat is the Gateway's executable in a bundle of its own: the
# same code, dylib and resources, with its own identifier and name and
# `NearAIAppRole` = chat in Info.plist (Sources/TraceCommonsApp/Suite/
# AppRole.swift). This copies the bundle and rewrites that identity; it signs
# nothing, so the caller signs the copy as its path requires.
#
#   derive_chat_bundle <gateway.app> <chat.app> <bundle id> <name> [feed url]
#
# With a feed URL the copy keeps Sparkle and checks that appcast (a release
# Chat updates itself from its own feed, signed with the Gateway's key). With
# none it carries no feed and never checks (a development copy).
#
# The copy drops the Gateway's URL types: the invite link scheme belongs to
# the Gateway alone, and two bundles claiming it would let Launch Services
# hand an invite to either. It drops the Gateway's localized display name
# too, so Finder shows the copy's own name.

derive_chat_bundle() {
  local source="$1" app="$2" bundle_id="$3" name="$4" feed="${5:-}"
  local plist="$app/Contents/Info.plist"
  if [[ ! -d "$source" ]]; then
    echo "FATAL: no Gateway bundle at $source" >&2
    return 1
  fi
  rm -rf "$app"
  ditto "$source" "$app" || return 1

  # Keys a channel may not carry are deleted one by one, tolerating absence;
  # the ones this function exists for are set, then checked below.
  local key
  for key in CFBundleURLTypes LSHasLocalizedDisplayName NearAIAppRole; do
    /usr/libexec/PlistBuddy -c "Delete :$key" "$plist" >/dev/null 2>&1 || true
  done
  /usr/libexec/PlistBuddy \
    -c "Set :CFBundleIdentifier $bundle_id" \
    -c "Set :CFBundleName $name" \
    -c "Add :NearAIAppRole string chat" \
    "$plist" || return 1
  /usr/libexec/PlistBuddy -c "Set :CFBundleDisplayName $name" "$plist" >/dev/null 2>&1 ||
    /usr/libexec/PlistBuddy -c "Add :CFBundleDisplayName string $name" "$plist" || return 1
  /usr/libexec/PlistBuddy -c "Delete :SUFeedURL" "$plist" >/dev/null 2>&1 || true
  /usr/libexec/PlistBuddy -c "Delete :SUEnableAutomaticChecks" "$plist" >/dev/null 2>&1 || true
  if [[ -n "$feed" ]]; then
    # A release copy: Sparkle needs the public key the Gateway was built
    # with, or it would trust no update at all.
    if ! /usr/libexec/PlistBuddy -c "Print :SUPublicEDKey" "$plist" >/dev/null 2>&1; then
      echo "FATAL: $source carries no SUPublicEDKey; a Chat with a feed and no key could never update" >&2
      return 1
    fi
    /usr/libexec/PlistBuddy \
      -c "Add :SUFeedURL string $feed" \
      -c "Add :SUEnableAutomaticChecks bool true" \
      "$plist" || return 1
  else
    /usr/libexec/PlistBuddy -c "Add :SUEnableAutomaticChecks bool false" "$plist" || return 1
  fi
  rm -rf "$app/Contents/Resources/en.lproj/InfoPlist.strings"

  # Each identity key again, loudly.
  local want got
  for want in "CFBundleIdentifier=$bundle_id" "CFBundleName=$name" \
    "CFBundleDisplayName=$name" "NearAIAppRole=chat"; do
    key="${want%%=*}"
    got="$(/usr/libexec/PlistBuddy -c "Print :$key" "$plist" 2>/dev/null)"
    if [[ "$got" != "${want#*=}" ]]; then
      echo "FATAL: $app has $key '$got', expected '${want#*=}'" >&2
      return 1
    fi
  done
  if /usr/libexec/PlistBuddy -c "Print :CFBundleURLTypes" "$plist" >/dev/null 2>&1; then
    echo "FATAL: $app still claims the Gateway's URL types" >&2
    return 1
  fi
  got="$(/usr/libexec/PlistBuddy -c "Print :SUFeedURL" "$plist" 2>/dev/null || true)"
  if [[ "$got" != "$feed" ]]; then
    echo "FATAL: $app has feed '$got', expected '$feed'" >&2
    return 1
  fi
}

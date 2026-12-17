# NEAR AI Chat installs the Gateway

Status: draft, 2026-12-16. Owner decisions are marked (Zaki, 2026-12-16);
everything marked "builder's call" or "Claude's call" may be changed in
review.

## Intent

Chat ships as its own DMG and cask (the Chat release change on branch
`release-chat-app`). Someone who downloads only the Chat DMG has no
Gateway, and today the only way to get one from inside Chat is the
Gateway card in Explore, whose Install button opens
`https://gateway.near.ai/download/latest` in the browser. The person then
has to open the DMG and drag the app to Applications themselves.

Chat should get the Gateway onto the Mac for them, in one step, from inside
the app (Zaki, 2026-12-16: "dmg chat users maybe we can offer an easier
path", approach 1 chosen).

## Goals

- In Chat installed from the DMG, one Install action downloads the current
  Gateway, checks it, puts it in Applications and opens it, with progress
  shown in Chat and no browser, Finder window or drag.
- Chat offers this once when it first opens on a Mac with no Gateway, and
  keeps offering it from the Explore card for as long as there is none.
- Chat installed with Homebrew never downloads anything itself: it shows
  the Homebrew command instead (Zaki, 2026-12-16: "homebrew users will just
  need to install gateway from the cli via homebrew").

## Non-goals

- Updating the Gateway. Once installed it updates itself (Sparkle) or
  through Homebrew, as today.
- Installing any other app. The partner cards stay as they are.
- Chat requiring the Gateway. Chat keeps working without it.
- Windows, Linux, Tauri.

## Anti-goals

- Running or installing anything that is not our Developer ID–signed,
  notarized Gateway. A failed check leaves nothing on disk outside Chat's
  temporary folder, and installs nothing.
- Asking for an administrator password, or using a privileged helper.
- Overwriting or deleting anything already in Applications.
- Nagging: the one-time offer appears once; dismissing it is final.

## Approaches considered

1. **Chat downloads, checks and installs the Gateway itself.** One step for
   the person; most code, and that code needs a careful security review.
   **Chosen** (Zaki, 2026-12-16).
2. Chat guides the browser download and ticks the step off when the
   Gateway appears. Cheap, but barely easier than today: the person still
   opens the DMG and drags.
3. A signed `.pkg` installer. Needs an Installer signing certificate, a new
   release artifact and an administrator password, for a result no
   smoother than 1.

## Behaviour

### Where it appears

- **The Explore card.** Unchanged condition (`ExploreCards.offersGatewayInstall`):
  Chat, no Gateway installed. Its Install button now starts the in-app
  install instead of opening the browser.
- **The one-time offer.** On Chat's first open on a Mac with no Gateway,
  shown once, after sign-in if sign-in is showing. Dismissing it ("Not
  now") or finishing it records a flag and it never appears again; the
  Explore card remains. Its form (a sheet over the chat window) is Claude's
  call. Its existence is approved (Zaki, 2026-12-16: "there should be
  something in the chat app that helps you install gateway"); its wording
  is not yet (see "Wording").

### Homebrew Chat

When `HomebrewDetector` reports Chat as managed by the `near-ai-chat` cask,
Install does not download. It shows the command
`brew install --cask trace-commons` with a Copy button, in the same place
the progress would show. Nothing else changes.

### The install, step by step (DMG Chat)

States shown in place of the Install button: downloading (with progress
and Cancel), checking, installing, done (the Gateway opens, and the card
turns to Open on Chat's next activation, as today), failed.

1. **Download.** `GET https://gateway.near.ai/download/latest` (the
   existing `AppsManagerEntry.gatewayDownload`). Every hop of the redirect
   chain must be `https`. The body goes to a new directory under Chat's
   temporary directory, mode 0700. Refuse a body over 1 GiB (builder may
   tune; today's DMG is far smaller). Cancel deletes it.
2. **Check the disk image before mounting it.** The release signs the DMG
   with the Developer ID (`make-release-dmg.sh:327`) and staples its
   notarization ticket to it (`:370`); the app inside carries no ticket of
   its own. So the DMG is checked first, with `SecStaticCodeCreateWithPath`
   on the `.dmg` and `SecStaticCodeCheckValidityWithErrors`
   (`kSecCSStrictValidate`), against:

   ```
   anchor apple generic
   and certificate leaf[subject.OU] = "KXSWJN7WY8"
   and certificate 1[field.1.2.840.113635.100.6.2.6]
   and certificate leaf[field.1.2.840.113635.100.6.1.13]
   and notarized
   ```

   The stapled ticket lets `notarized` pass offline. Nothing is mounted
   until this passes, so the system's disk-image parsers never read bytes
   that are not ours (Claude's call, from the builder check).
3. **Mount.** `hdiutil attach -nobrowse -readonly -noautoopen -mountrandom
   <temp dir> -plist <dmg>`. The volume root must hold exactly one `.app`;
   the `Applications` symlink the release puts beside it
   (`make-release-dmg.sh:312`) and hidden filesystem entries (names starting
   with `.`) are ignored. Anything else is a failure.
4. **Check the app on the image**, with `SecStaticCodeCheckValidityWithErrors`
   and flags `kSecCSStrictValidate | kSecCSCheckAllArchitectures |
   kSecCSCheckNestedCode`, against the same requirement without
   `notarized` (the app's notarization is the DMG's, checked in step 2)
   and with the identity added:

   ```
   anchor apple generic
   and identifier "<gateway bundle id>"
   and certificate leaf[subject.OU] = "KXSWJN7WY8"
   and certificate 1[field.1.2.840.113635.100.6.2.6]
   and certificate leaf[field.1.2.840.113635.100.6.1.13]
   ```

   `<gateway bundle id>` is Chat's own bundle id with the trailing `.chat`
   removed (production: `ai.tracecommons.shell`), never a literal and never
   read from the download. The team id is a constant beside it. The two
   certificate fields require a Developer ID Application certificate.
5. **Destination.** `/Applications/<the app's own bundle name>.app`.
   If anything already exists at that path, stop and fail ("something is
   already there"). If `/Applications` is not writable by this user, fall
   back (below).
6. **Copy.** `ditto` the app to `/Applications/.<name>.app.installing`,
   run the same check (step 4) on the copy, then rename it into place.
   Any failure removes the partial copy.
7. **Clean up, always.** Detach the image (`hdiutil detach`, `-force` on a
   second attempt) and delete the temporary directory, on success, failure
   and Cancel alike.
8. **Open** the installed Gateway with `NSWorkspace.openApplication`.

Quarantine: the copy is made without the quarantine attribute, so macOS
does not ask "downloaded from the Internet?" on first open. Steps 2 and 4
require the Developer ID and the notarization ticket, and both checks
enforce revocation online (`kSecCSEnforceRevocationChecks`), which is the
check Gatekeeper's first-launch assessment would otherwise add: a revoked
ticket or certificate refuses the install (Claude's call; to keep the
macOS prompt instead, set `com.apple.quarantine` on the copy). The
partial copy is re-checked against the requirement, not against the code
hash of the app checked on the image; only a process running as the same
user could swap it between the two.

### Builds that are not production

The URL always serves the production Gateway, so the in-app install runs
only when Chat's own bundle id is the production Chat id
(`ai.tracecommons.shell.chat`). Any other build (debug, staging, a
development bundle) keeps today's browser button (Claude's call).

### Failure and fallback

Any failure shows one short line and a "Download in browser" button that
opens the existing download URL, which is today's behaviour. Write
failures in step 5 or 6 (a non-administrator account, a full disk) go
straight to that fallback. Signature failures are not retried.

### Logging

Label-only, per the repo's convention: the stage reached and a failure
label (`download_http`, `too_large`, `mount`, `not_one_app`,
`image_signature`, `signature`, `exists`, `not_writable`, `copy`). No URLs, paths, sizes or
error strings from the network.

## Wording (approved by Zaki, 2026-12-16: "build it")

- Offer title: "Add the Gateway"
- Offer body: the existing Gateway line, `AppsManagerWords.gatewayLine`,
  so the claim about what the Gateway does is the one already approved.
- Offer buttons: "Install" (primary), "Not now"
- Progress: "Downloading the Gateway", "Checking the Gateway",
  "Installing the Gateway"
- Homebrew: "Install the Gateway with Homebrew:" then the command, and
  "Copy"
- Failure: "Couldn't install the Gateway." then the button
  "Download in browser"
- Cancel, beside the download's progress: "Cancel" (added while
  building; the one word not in the list Zaki approved)

## Constraints

- macOS 14 floor, Chat not sandboxed (as today).
- No new dependency: Security.framework, `hdiutil`, `ditto`, URLSession.
- Wording goes through the shared copy tables the way `AppsManagerWords`
  does, once approved.
- Builds and tests through `~/.claude/turn-locks/turn.sh`.

## Tests (the keep kinds only)

- The disk-image check refuses an unsigned or ad hoc–signed DMG, and
  nothing is mounted when it does.
- The app check refuses an ad hoc–signed bundle and a bundle signed with the
  right id but not by KXSWJN7WY8 (build a tiny bundle in the test and sign
  it ad hoc; security rule).
- The requirement's identifier is derived from the running bundle id,
  `.chat` removed, and an id without `.chat` refuses to build a
  requirement at all.
- An existing destination is never overwritten, and a failed copy leaves
  no partial bundle (crash and partial-write safety).
- A redirect to `http` and a body over the cap are refused (untrusted
  input).
- Homebrew-managed Chat never starts a download.

## Verification before merge

The automated tests cannot reach a real download. Before merge, one
manual end-to-end run on a Mac with no Gateway, using a locally built Chat
carrying the production Chat bundle id: install from the one-time offer,
then confirm the Gateway is in /Applications, opens, and passes
`spctl -a -vv` and `codesign --verify --deep --strict`; then the same with
the Gateway already present (no offer, card says Open), and with
/Applications made unwritable (falls back to the browser). Claude's call.

## Left to the builder

File layout (a `GatewayInstaller` beside the Suite views is suggested), how
progress is plumbed to the views, the exact `hdiutil` plist parsing, and
whether the download uses a delegate or `bytes(for:)`. The feature lands
after, or on top of, the Chat release change, since Chat does not ship
before it.

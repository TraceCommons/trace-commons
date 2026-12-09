# The NEAR AI launcher inside the Gateway (1.0.36)

## Intent

#2381 built the NEAR AI Apps Manager (the "launcher") as a second bundle of
the Gateway's executable, made by a development-only script. The owner wants
it in front of every macOS user in 1.0.36, together with Chat and the proof
seal, without adding apps to the release pipeline (owner, 2026-12-09:
"integrate launcher into gateway, on for all"; Chat and proof seal on too;
on by default in the build rather than a remote switch).

## Goals

- The production Gateway shows the launcher: the Apps window, the apps in the
  menu-bar panel, and the edge rail's mini chat.
- `chat_main_experience`, `near_ai_apps_suite` and `chat_proof_seal` are on
  by default in production 1.0.36, with no published manifest needed.
- One app, one DMG, one Homebrew cask, one update feed, as today.

## Non-goals

- Shipping the separate Apps Manager or Chat bundles. The development suite
  (`make-suite-bundles.sh`, the three roles) keeps working as it does.
- New launcher wording. The draft words move to the core's copy tables as
  they are; Ron's sign-off on them is not a gate (owner, "on for all").
- A remote kill switch. Turning any of the three off takes a release.

## Anti-goals

- A production user with nothing but the Gateway installed sees a card,
  button or menu item that leads nowhere (a card for an app that is not
  installed, "Open Apps Manager" with no Apps Manager).
- A dev suite (three bundles side by side) changes behaviour: the Apps
  Manager still draws the shared surfaces there, and the Gateway hands off.

## Approaches

1. **Host the launcher in the Gateway** (picked by the owner). With the suite
   flag on and no Apps Manager bundle installed, the Gateway opens the Apps
   window itself and puts the apps in its own menu-bar panel and rail.
2. **Ship Apps Manager and Chat as their own apps.** Two more signed,
   notarized bundles in the DMG and cask, each needing its own update feed
   (the derived bundles have Sparkle removed). Rejected: far more pipeline
   work and a slower 1.0.36.

## Design

### Who hosts the launcher

`NearAISuite.drawsSharedSurfaces` already answers true for a Gateway with no
Apps Manager installed. The same answer now also means "this Gateway hosts
the launcher" (`NearAISuite.hostsLauncher`, true for the Apps Manager, and
for a Gateway that draws the shared surfaces while the suite flag is on).

### In a Gateway that hosts the launcher

- **Apps window.** The Gateway declares the `AppsManagerWindowScene` window
  (id `near-ai-apps-manager`), never opened at launch (suppressed on macOS
  15+, declared after the primary windows on 14). It shows `AppsManagerView`;
  the suite first run (`SuiteFirstRunView`) stays the Apps Manager bundle's.
- **File > Open Apps** opens that window (`OpenAppsManagerMenuItem` opens the
  window in-process instead of launching a bundle).
- **Menu-bar panel** lists the apps under its top row (`SuiteMenuApps`), as
  the Apps Manager's does.
- **Edge rail** shows the mini chat (`EdgeRailMiniChat`) on its Chat peek.
- **Cards** follow what this Gateway can open: Chat is on this Mac when
  Chat is enabled and opens the Gateway's Chat window; Gateway opens the
  Monitor. A pure function, `AppsManagerCards.onThisMac(role:installed:
  chatInProcess:)`, decides which cards show, and is table-tested.

### Flags

- Registry: the three flags default true; `registry_version` bumps.
- Production profile gains `near_ai_apps_suite_v1` and `chat_proof_seal_v1`.
  The three leave every profile's `remote_enable` (the validator refuses a
  default-true flag there). Every profile's `registry_version` bumps, and the
  production plist fixture digests are regenerated.
- `make-suite-bundles.sh`'s refusal of production builds is kept: the
  derived bundles are still development-only.

### Copy

`AppsManagerWords`, `ChatAppWords` and the partner catalogue lines move to a
new core table, `apps_manager_copy` in `trace-commons-contributor`, exported
over the C ABI as `tc_apps_manager_copy()` (both header copies), decoded in
`TCShellCore`. Swift keeps no literal launcher text.

## Constraints

- macOS 14 floor; no new dependencies.
- No new notices (copy guide rule 9): the launcher adds a window, a menu item
  and panel rows, no banner or notification.
- `chat_main_experience` is read by the Windows app as well. Its default
  turning true turns Chat on in the Windows 1.0.36 too (open question below).

## Open question for the owner

- Should Chat also be on by default on Windows in 1.0.36? Default: yes, the
  registry has one default for every platform; the alternative is a Windows
  profile-level hold, which the registry does not support today.

## Left to the builder

Scene ordering per macOS version, how the Gateway's `OpenMonitor` handler
routes `.chat` from the launcher, and test placement.

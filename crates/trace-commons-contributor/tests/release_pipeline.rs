//! Pins the invariants of the release path. These files are shell scripts and
//! workflow YAML, so the assertions are deliberately textual: a YAML parser
//! would mean a new dependency, and the properties worth pinning here (an env
//! contract, a mandatory flag, an exclusion) are visible in the text.
//!
//! What this file CANNOT prove: that signing, notarization, or a flatpak build
//! actually work. Only a real run against real credentials shows that. See
//! `docs/release-runbook.md` for those gates.

use std::path::PathBuf;
// Only the bash-invoking tests below use this, and they are all `cfg(unix)`
// -- the scripts they run are bash describing a macOS bundle. Left ungated,
// the import is unused on Windows, and these tests build under
// `-D warnings`, so that is a build failure rather than a lint.
#[cfg(unix)]
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// Reads a repository file with line endings normalized to LF.
///
/// Git on Windows defaults `core.autocrlf` to true, so a Windows checkout
/// delivers these workflow and script files with CRLF endings -- 1367 pairs
/// in `release-apps.yml` alone. Every assertion below is textual by design
/// (see the module comment), so an unnormalized read makes each one
/// platform-dependent: `contains` of any multi-line fragment stops matching,
/// and byte offsets computed from line lengths drift. Normalizing once here
/// keeps the tests asserting about content rather than about the checkout
/// that produced it.
fn read(relative: &str) -> String {
    let path = repo_root().join(relative);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    raw.replace("\r\n", "\n")
}

/// Executes `macos/scripts/info-plist.sh`, so it is unix-only: the script is
/// bash describing a macOS bundle, and Windows has no `bash` on PATH to run
/// it with. Without this gate the test does not skip on Windows, it panics
/// with `NotFound "program not found"` -- a failure about the runner rather
/// than about the plist.
///
/// The gate is per-test rather than on the whole target: most of this file
/// pins Windows release behaviour (`windows_msix_*`,
/// `ci_packages_and_validates_the_windows_app_feed_identity`,
/// `windows_signing_is_timestamped`), and those are exactly the assertions
/// most worth running ON Windows.
#[cfg(unix)]
#[test]
fn info_plist_script_injects_the_version_it_is_given() {
    let script = repo_root().join("macos/scripts/info-plist.sh");
    let output = Command::new("bash")
        .arg(&script)
        .args(["0.4.2", "17"])
        .output()
        .expect("failed to run info-plist.sh");
    assert!(
        output.status.success(),
        "info-plist.sh failed: {}",
        String::from_utf8_lossy(&output.stderr),
    );
    let plist = String::from_utf8_lossy(&output.stdout);

    assert!(
        plist.contains("<key>CFBundleShortVersionString</key><string>0.4.2</string>"),
        "the short version was not injected:\n{plist}"
    );
    assert!(
        plist.contains("<key>CFBundleVersion</key><string>17</string>"),
        "the build version was not injected:\n{plist}"
    );
    // A release must never ship the placeholder the old heredoc hardcoded.
    assert!(
        !plist.contains("0.1.0"),
        "the hardcoded 0.1.0 is still present:\n{plist}"
    );
    // This assertion used to run the other way, requiring LSUIElement, because
    // the app was a menu-bar utility and "grows a Dock icon" was the
    // regression. That decision was reversed deliberately: on a notched Mac
    // with a full menu bar the status item is assigned a frame in the dead
    // band past the notch and never drawn, which makes a menu-bar-only app
    // unreachable rather than merely discreet. The Dock icon is now the way
    // in, so LSUIElement returning is the regression.
    assert!(
        !plist.contains("<key>LSUIElement</key>"),
        "LSUIElement is back; the app would lose its Dock icon:\n{plist}"
    );
    // The artwork can sit in Contents/Resources and still not be used:
    // without these keys macOS falls back to the generic application icon,
    // which looks exactly like a build that forgot the artwork.
    //
    // Both are asserted because losing either is a silent downgrade rather
    // than a failure. CFBundleIconName resolves AppIcon out of Assets.car --
    // the macOS 26 icon with the Liquid Glass treatment -- and dropping it
    // quietly demotes the app to the flat legacy icns, which still renders
    // and so would pass any check that only asked whether an icon appeared.
    assert!(
        plist.contains("<key>CFBundleIconName</key><string>AppIcon</string>"),
        "CFBundleIconName lost; the Dock would fall back to the legacy icns:\n{plist}"
    );
    assert!(
        plist.contains("<key>CFBundleIconFile</key><string>AppIcon</string>"),
        "CFBundleIconFile lost; the Dock would show the generic icon:\n{plist}"
    );
    assert!(
        plist.contains("<key>CFBundleIdentifier</key><string>ai.tracecommons.shell</string>"),
        "bundle id lost"
    );
    // A dead deep link is the silent, severe regression this test exists for:
    // nothing crashes and nothing logs, the app simply stops answering invite
    // mail. That is how the gap survived to 0.3.0, with onOpenURL wired and
    // nothing declared.
    //
    // Two assertions, not one. A declaration carrying a renamed or mistyped
    // scheme passes a presence-only check while leaving the link just as dead.
    //
    // The limit is worth stating: this proves the plist DECLARES the scheme.
    // It cannot prove LaunchServices ROUTES it, which depends on the
    // registration database and on which bundle wins when several claim the
    // same identifier. That half is the manual gate in the release runbook,
    // so a green test here is not proof the feature works.
    assert!(
        plist.contains("<key>CFBundleURLTypes</key>"),
        "CFBundleURLTypes lost; tracecommons:// invite links would go dead:\n{plist}"
    );
    assert!(
        plist.contains("<string>tracecommons</string>"),
        "the tracecommons scheme is not declared:\n{plist}"
    );
}

#[test]
fn bundle_script_passes_its_version_through_to_the_plist() {
    let script = read("macos/scripts/make-app-bundle.sh");
    assert!(
        script.contains("info-plist.sh"),
        "make-app-bundle.sh must delegate to info-plist.sh rather than \
         carrying its own heredoc, or the two will drift"
    );
    assert!(
        !script.contains("CFBundleShortVersionString"),
        "the plist heredoc is still inline in make-app-bundle.sh"
    );
}

#[test]
fn swift_manifest_takes_the_library_path_from_the_environment() {
    let manifest = read("macos/Package.swift");
    assert!(
        manifest.contains("environment[\"TC_FFI_LIB_DIR\"]"),
        "Package.swift must read the FFI library search path from \
         TC_FFI_LIB_DIR. Hardcoding ../target/debug makes a release build \
         link against a directory that does not exist in CI."
    );
    // The env var is read once and reused; a literal debug path left in a
    // linkerSettings block would silently win for that target. Check within
    // .unsafeFlags blocks to avoid false positives from comments or later content.
    let unsafe_flags_count = manifest.matches(".unsafeFlags([").count();
    assert!(
        unsafe_flags_count >= 2,
        "unsafeFlags spelling changed; the hardcoded-path scan is now vacuous"
    );
    let hardcoded_in_linker_settings = manifest.split(".unsafeFlags([").skip(1).any(|section| {
        // Each section runs from .unsafeFlags([ to the next ]) that closes it
        section
            .split("])")
            .next()
            .is_some_and(|flags| flags.contains("../target/debug"))
    });
    assert!(
        !hardcoded_in_linker_settings,
        "a linkerSettings block still hardcodes ../target/debug"
    );
}

#[test]
fn bundle_script_exports_the_library_path_and_can_skip_adhoc_signing() {
    let script = read("macos/scripts/make-app-bundle.sh");
    assert!(
        script.contains("export TC_FFI_LIB_DIR="),
        "make-app-bundle.sh must export TC_FFI_LIB_DIR so swift build links \
         against target/$CONFIG"
    );
    assert!(
        script.contains("TC_SKIP_ADHOC_SIGN:-"),
        "the release path must be able to skip the ad-hoc signature rather \
         than have make-release-dmg.sh re-sign over it"
    );
    assert!(
        script.contains("TC_SKIP_ADHOC_SIGN:-0}\" != \"1\""),
        "the guard must skip codesigning when TC_SKIP_ADHOC_SIGN is set to 1; \
         inverting the condition would ad-hoc-sign every release build"
    );
}

#[test]
fn release_dmg_notarizes_with_an_api_key_not_a_password() {
    let script = read("macos/scripts/make-release-dmg.sh");
    // Filter out comments to assert against code, not prose.
    let code = script
        .lines()
        .filter(|line| line.trim_start().is_empty() || !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");

    // API key credentials must be required and actually used.
    for required in [
        "MACOS_NOTARY_ASC_KEY_P8_BASE64",
        "MACOS_NOTARY_ASC_KEY_ID",
        "MACOS_NOTARY_ASC_ISSUER_ID",
    ] {
        assert!(
            code.contains(required),
            "make-release-dmg.sh must require {required} in executable code"
        );
    }

    // The API key must actually be passed to notarytool, not just required.
    assert!(
        code.contains("--key \"$WORK/notary.p8\""),
        "notarytool must be called with --key pointing to the decoded API key file"
    );
    assert!(
        code.contains("--key-id"),
        "notarytool must be called with --key-id"
    );
    assert!(
        code.contains("--issuer"),
        "notarytool must be called with --issuer"
    );

    // Old Apple ID + password credentials are completely gone from code.
    for gone in ["MACOS_NOTARY_APPLE_ID", "MACOS_NOTARY_PASSWORD"] {
        assert!(
            !code.contains(gone),
            "{gone} is still in executable code; the Apple ID + app-specific password \
             path was replaced by the ASC API key"
        );
    }
    assert!(
        !code.contains("store-credentials"),
        "notarytool store-credentials is no longer in executable code"
    );

    // Hardened runtime and stapling are still present in code.
    assert!(
        code.contains("--options runtime"),
        "hardened runtime is required for notarization"
    );
    assert!(
        code.contains("stapler staple"),
        "an unstapled DMG fails for a user who is offline"
    );

    // Version parameters must be required, not defaulted.
    assert!(
        code.contains("${1:?"),
        "SHORT_VERSION must be required with ${{1:?...}}"
    );
    assert!(
        code.contains("${2:?"),
        "BUILD_VERSION must be required with ${{2:?...}}"
    );
}

#[test]
fn release_apps_workflow_is_tag_driven_and_per_platform_runnable() {
    let workflow = read(".github/workflows/release-apps.yml");
    assert!(workflow.contains("app-v*"), "must trigger on app-v* tags");
    assert!(
        workflow.contains("workflow_dispatch"),
        "one platform must be re-runnable without cutting a tag"
    );
    // Independent jobs, not matrix legs: the packaging steps share nothing,
    // and one platform failing must not block the others.
    for job in ["  macos:", "  windows:", "  linux-flatpak:"] {
        assert!(workflow.contains(job), "missing job {job}");
    }
}

/// An `app-v*` tag push builds and publishes macOS and the Windows MSIX
/// (`windows-app`). The Windows zips (`windows`) and the Linux GTK app are
/// not released on tags: they stay reachable from a workflow_dispatch, which
/// never publishes them. Those jobs' `if:` must therefore require a
/// dispatch, not merely omit `push`: a later edit that adds
/// `github.event_name == 'push' ||` back would quietly resume their
/// production releases.
#[test]
fn a_tag_push_releases_macos_and_the_windows_msix_only() {
    let apps = executable_text(&read(".github/workflows/release-apps.yml"));
    for job in ["  windows:", "  linux-flatpak:"] {
        let start = apps
            .find(&format!("\n{job}\n"))
            .unwrap_or_else(|| panic!("missing job {job}"));
        let body = &apps[start + 1..];
        let if_at = body
            .find("    if:")
            .unwrap_or_else(|| panic!("{job} has no if:"));
        let runs_on = body[if_at..]
            .find("runs-on:")
            .unwrap_or_else(|| panic!("{job} has no runs-on:"));
        let gate = &body[if_at..if_at + runs_on];
        assert!(
            gate.contains("github.event_name == 'workflow_dispatch' &&"),
            "{job} must run only on a workflow_dispatch; its gate is `{gate}`"
        );
        assert!(
            !gate.contains("'push'"),
            "{job} must not run on a tag push; its gate is `{gate}`"
        );
    }

    for job in ["macos", "windows-app"] {
        let start = apps
            .find(&format!("\n  {job}:\n"))
            .unwrap_or_else(|| panic!("missing job {job}"));
        let body = &apps[start + 1..];
        let if_at = body
            .find("    if:")
            .unwrap_or_else(|| panic!("{job} has no if:"));
        let runs_on = body[if_at..]
            .find("runs-on:")
            .unwrap_or_else(|| panic!("{job} has no runs-on:"));
        assert!(
            body[if_at..if_at + runs_on].contains("github.event_name == 'push' ||"),
            "the {job} job must build on a tag push"
        );
    }
}

#[test]
fn release_tags_are_checked_against_the_versions_the_binaries_report() {
    let apps = read(".github/workflows/release-apps.yml");
    assert!(
        apps.contains("crates/trace-commons-contributor-gtk/Cargo.toml"),
        "the app release must compare its tag with the Linux shell package version"
    );
    assert!(
        apps.contains("PACKAGE_VERSION") && apps.contains("TAG_VERSION"),
        "the app release must refuse a tag/package version mismatch"
    );

    let contributor = read(".github/workflows/release-contributor.yml");
    for manifest in [
        "crates/trace-commons-contributor/Cargo.toml",
        "crates/trace-commons-contributor-ffi/Cargo.toml",
    ] {
        assert!(
            contributor.contains(manifest),
            "the contributor release must check {manifest} against its tag"
        );
    }
    assert!(
        contributor.contains("PACKAGE_VERSION") && contributor.contains("TAG_VERSION"),
        "the contributor release must refuse a tag/package version mismatch"
    );
    assert!(
        contributor.contains("missing configuration")
            && contributor.contains("TRACE_COMMONS_UPDATE_PUBLIC_KEY_HEX"),
        "the contributor release must fail before building when \
         TRACE_COMMONS_UPDATE_PUBLIC_KEY_HEX is absent"
    );
    assert!(
        !executable_text(&contributor).contains("WINGET_PKGS_TOKEN"),
        "the contributor release must not require WINGET_PKGS_TOKEN; winget \
         is submitted by hand"
    );
    assert!(
        contributor.contains("needs: release-config"),
        "the signed contributor build must wait for release configuration preflight"
    );
}

/// release-apps.yml gained the same pre-flight release-contributor.yml has
/// had since it was written, but with its OWN credential list, so a missing
/// credential fails the run before a notarized DMG, a signed MSIX and two GCS
/// buckets have already moved.
///
/// The list is not release-contributor's: this workflow never reads
/// WINGET_PKGS_TOKEN, and its update manifests fetch their signing key from
/// Secret Manager rather than from vars.TRACE_COMMONS_UPDATE_PUBLIC_KEY_HEX.
/// Requiring either would fail releases over configuration nothing in the
/// file consumes, so this test asserts their ABSENCE as firmly as it asserts
/// the presence of the rest.
#[test]
fn the_app_release_checks_its_own_credentials_before_it_signs_anything() {
    let apps = read(".github/workflows/release-apps.yml");
    assert!(
        apps.contains("missing configuration"),
        "release-apps.yml must refuse a tag push with missing configuration"
    );

    // Comments stripped throughout: the pre-flight's own comment names the
    // two credentials it deliberately excludes, and a naive `contains` would
    // read that explanation as the violation it warns against.
    let apps_code = executable_text(&apps);

    // Every secret and variable release-apps.yml actually consumes.
    for required in [
        "MACOS_CERTIFICATE_P12_BASE64",
        "MACOS_CERTIFICATE_PASSWORD",
        "MACOS_SIGNING_IDENTITY",
        "MACOS_NOTARY_ASC_KEY_P8_BASE64",
        "MACOS_NOTARY_ASC_KEY_ID",
        "MACOS_NOTARY_ASC_ISSUER_ID",
        "SPARKLE_PUBLIC_ED_KEY",
        "GCP_WIF_PROVIDER",
        "GCP_FLATPAK_PUBLISHER_SA",
    ] {
        // Twice at minimum: once in the pre-flight's env block, once where it
        // is spent. A name that appears only at the point of use is a
        // credential the pre-flight does not cover.
        assert!(
            apps_code.matches(required).count() >= 2,
            "release-apps.yml spends {required} but its release-config \
             pre-flight does not check for it"
        );
    }

    for absent in ["WINGET_PKGS_TOKEN", "TRACE_COMMONS_UPDATE_PUBLIC_KEY_HEX"] {
        assert!(
            !apps_code.contains(absent),
            "release-apps.yml must not require {absent} -- nothing in this \
             workflow reads it, and demanding it would fail releases over \
             configuration that belongs to release-contributor.yml"
        );
    }

    // A tag push builds the Windows MSIX, which signs with Azure Trusted
    // Signing, so the pre-flight checks all six AZURE_SIGNING_* values
    // before macOS or Windows signs anything.
    let config_start = apps_code
        .find("  release-config:")
        .expect("release-apps.yml must have a release-config job");
    let config_job = &apps_code[config_start..];
    let config_job = &config_job[..config_job.find("\n  version:").unwrap_or(config_job.len())];
    for name in [
        "AZURE_SIGNING_CLIENT_ID",
        "AZURE_SIGNING_TENANT_ID",
        "AZURE_SIGNING_SUBSCRIPTION_ID",
        "AZURE_SIGNING_ENDPOINT",
        "AZURE_SIGNING_ACCOUNT",
        "AZURE_SIGNING_PROFILE",
    ] {
        assert!(
            config_job.matches(name).count() >= 2,
            "release-config must check {name}: a tag push signs the Windows \
             MSIX with it"
        );
    }
    // Publishing dispatches use the release credentials. A main dispatch
    // publishes only Windows, and a tag dispatch must match the version.
    assert!(
        config_job.contains("if: github.event_name == 'push' || inputs.publish_windows_app"),
        "the credential pre-flight must also run for a publishing dispatch"
    );
    assert!(
        config_job
            .contains(r#"if [ "$REF" = "refs/heads/main" ] && [ "$PLATFORM" = windows ]; then"#),
        "a main branch dispatch may publish only with platform=windows"
    );
    assert!(
        config_job.contains(r#""$REF" = "refs/tags/app-v$INPUT_VERSION""#),
        "a tag dispatch must run on the matching app-v<version> tag"
    );

    // The AZURE_SIGNING_* values are environment variables on `release`, so a
    // pre-flight job without the environment reads them as empty and refuses
    // every release. This is the single line that keeps the pre-flight from
    // being a permanent outage rather than a guard.
    //
    // Sliced out of apps_code, not apps: the job's own comment quotes
    // `environment: release` while explaining why it is there, so the same
    // assertion over the raw file would hold with the declaration deleted.
    assert!(
        config_job.contains("environment: release"),
        "the release-config job must declare `environment: release` or the \
         AZURE_SIGNING_* variables read as empty and it refuses every release"
    );

    // Every job that signs or publishes waits for it.
    for job in [
        "  macos:",
        "  windows:",
        "  windows-app:",
        "  linux-flatpak:",
    ] {
        let start = apps_code
            .find(job)
            .unwrap_or_else(|| panic!("missing job {job}"));
        let body = &apps_code[start..];
        let needs_line = body
            .lines()
            .find(|line| line.trim_start().starts_with("needs:"))
            .unwrap_or_else(|| panic!("{job} has no needs:"));
        assert!(
            needs_line.contains("release-config"),
            "{job} signs or publishes, so it must wait for release-config; \
             its needs line is `{needs_line}`"
        );
    }
}

/// The publish job's gate allows a partial run (at least one platform
/// succeeded), so the release notes must not unconditionally describe all
/// three platforms -- otherwise a Linux-only or macOS-only run tells
/// contributors on a platform that did NOT build to install from a URL
/// that either 404s or silently serves the previous release, and they end
/// up on an old build believing it is the new tag. Each platform's
/// paragraph, and the brew line specifically, must be conditioned on that
/// platform's job result.
#[test]
fn release_notes_only_describe_platforms_that_actually_succeeded() {
    let workflow = read(".github/workflows/release-apps.yml");
    for needed in [
        "needs.macos.result",
        "needs.windows.result",
        "needs.linux-flatpak.result",
    ] {
        assert!(
            workflow.contains(needed),
            "the publish step must branch the release notes on {needed}, \
             not assume every platform succeeded"
        );
    }
    // The brew line must sit INSIDE a shell conditional on MACOS_RESULT, not
    // merely after it. An earlier version of this test compared positions --
    // MACOS_RESULT appearing before `brew install --cask` -- which could not
    // fail: MACOS_RESULT is declared in the step's `env:` block, and a step's
    // env always precedes its `run:` body, so the assertion held even with the
    // brew line emitted unconditionally. Walk the run body instead and require
    // the line to be lexically inside a macOS test.
    let publish_step_start = workflow
        .find("name: Publish")
        .expect("publish step must exist");
    let publish_step = &workflow[publish_step_start..];
    let publish_lines: Vec<&str> = publish_step.lines().collect();
    let brew_line_idx = publish_lines
        .iter()
        .position(|line| line.contains("brew install --cask"))
        .expect("release notes must mention brew install");

    let mut guarded = false;
    for line in publish_lines[..brew_line_idx].iter().rev() {
        let t = line.trim();
        // A `fi` closes the nearest conditional before we reach an opening
        // test, so the brew line is outside it.
        if t == "fi" {
            break;
        }
        if t.starts_with("if ") && t.contains("MACOS_RESULT") {
            guarded = true;
            break;
        }
    }
    assert!(
        guarded,
        "the `brew install --cask` line must be emitted inside a shell \
         conditional on MACOS_RESULT. The cask ships only a macOS artifact, so \
         advertising it on a run whose macOS job failed points contributors at \
         something that does not exist."
    );
}

/// dtolnay/rust-toolchain is pinned to a commit SHA of its master branch
/// (not a `@stable`/`@1.96`-style ref), so it cannot infer the toolchain
/// from the ref name and `toolchain:` becomes a required input. Plain
/// string counting, not a YAML parser: every `dtolnay/rust-toolchain`
/// usage must be matched by a `toolchain: "` input somewhere in the file.
#[test]
fn every_rust_toolchain_usage_pins_a_toolchain_input() {
    for path in [
        ".github/workflows/release-apps.yml",
        ".github/workflows/release-contributor.yml",
    ] {
        let workflow = read(path);
        let uses_count = workflow.matches("dtolnay/rust-toolchain@").count();
        let toolchain_count = workflow.matches("toolchain: \"").count();
        assert!(
            uses_count > 0,
            "{path}: expected at least one dtolnay/rust-toolchain usage"
        );
        assert_eq!(
            uses_count, toolchain_count,
            "{path}: every dtolnay/rust-toolchain usage must carry a \
             `toolchain:` input -- pinned to a commit SHA, the action \
             cannot infer the toolchain from the ref name"
        );
    }
}

/// Every `toolchain: "..."` literal in the release workflows must equal the
/// workspace `rust-version`.
///
/// These are deliberately literals rather than a `scripts/ci/msrv-floor.sh`
/// derivation, and that choice is right: the floor has to be known BEFORE a
/// toolchain is installed, and the script reads it with `cargo metadata`, so
/// deriving here would make a signed release depend on the runner image
/// shipping cargo. Keeping the literal is not the problem. Leaving it
/// unchecked is, and that is what this closes.
///
/// Nothing else compares these values.
/// `every_rust_toolchain_usage_pins_a_toolchain_input` is plain string
/// counting -- it asserts a `toolchain:` input EXISTS beside every action
/// usage and never reads what it says -- and `ci.yml`'s msrv-floor job
/// derives the floor independently, so it goes green on the new floor while
/// these stay on the old one. A bump therefore leaves `main` green and fails
/// every release leg at tag time, having compiled nothing. That is the
/// `contributor-v0.10.0` shape, which this repository has already shipped
/// once.
///
/// `flatpak_manifest_bundles_a_pinned_rust_toolchain_per_arch` does redden on
/// a bump, but it points at the flatpak manifest rather than at these lines:
/// updating the manifest and that test is enough to get green again with
/// every workflow literal still stale. A tripwire beside the bug rather than
/// on it is worse than none, because the green run it produces feels earned.
#[test]
fn release_workflow_toolchain_literals_match_the_workspace_floor() {
    let root = read("Cargo.toml");
    // Comment lines mention the floor in prose ("rust-version = 1.96",
    // unquoted), so match only a real key with a quoted value.
    let floor = root
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| line.strip_prefix("rust-version = \""))
        .and_then(|rest| rest.split('"').next())
        .expect("root Cargo.toml must declare rust-version under [workspace.package]");

    for path in [
        ".github/workflows/release-apps.yml",
        ".github/workflows/release-contributor.yml",
    ] {
        let workflow = read(path);
        let needle = "toolchain: \"";
        let literals: Vec<&str> = workflow
            .match_indices(needle)
            .filter_map(|(at, _)| workflow[at + needle.len()..].split('"').next())
            .collect();
        assert!(
            !literals.is_empty(),
            "{path}: expected at least one `toolchain: \"...\"` literal"
        );
        for literal in literals {
            assert_eq!(
                literal, floor,
                "{path} pins `toolchain: \"{literal}\"`, but the workspace \
                 declares `rust-version = \"{floor}\"` in Cargo.toml. Change \
                 the workflow literal to \"{floor}\" (every `toolchain:` line \
                 in both release workflows, not just this one). They are \
                 deliberately literals rather than a msrv-floor.sh \
                 derivation, so nothing updates them for you when the floor \
                 moves; left stale, every release leg installs the wrong \
                 toolchain and fails at tag time having compiled nothing."
            );
        }
    }
}

/// Both workflows sign Windows binaries with the same duplicated dlib logic,
/// so both must be pinned. Reading only one leaves the other free to drop the
/// timestamp -- and an untimestamped Trusted Signing signature keeps validating
/// for about three days, so no same-day run would catch it.
///
/// `release-apps.yml`'s windows job no longer inlines this logic: it calls
/// out to `scripts/windows/setup-trusted-signing.ps1` and
/// `scripts/windows/sign-with-trusted-signing.ps1`. `release-contributor.yml`
/// still inlines it. So for `release-apps.yml` the label under test is the
/// workflow text PLUS both extracted scripts' text -- the properties this
/// test pins are properties of what that job actually runs, wherever the
/// text for it now lives -- while `release-contributor.yml` is checked
/// against its own (still-inline) text alone.
#[test]
fn windows_signing_is_timestamped() {
    let apps = format!(
        "{}\n{}\n{}",
        read(".github/workflows/release-apps.yml"),
        read("scripts/windows/setup-trusted-signing.ps1"),
        read("scripts/windows/sign-with-trusted-signing.ps1"),
    );
    assert_windows_signing_is_hardened(
        ".github/workflows/release-apps.yml (+ scripts/windows/*.ps1)",
        &apps,
    );

    let contributor = read(".github/workflows/release-contributor.yml");
    assert_windows_signing_is_hardened(".github/workflows/release-contributor.yml", &contributor);
}

/// W25-D2 (a): a Windows build proves the app reaches the Credential Manager
/// before it ships, as the Mac's launch check proves the signed app reaches
/// its keychain. The release job runs the verifier on the signed publish tree
/// after the signatures are checked and before anything is packaged; the
/// client CI job runs it on every Windows app change. Comments stripped, so a
/// step that was commented out does not count.
#[test]
fn the_windows_app_reaches_the_credential_manager_before_it_ships() {
    const VERIFIER: &str = "scripts/windows/verify-credential-store.ps1";
    let apps = executable_text(&read(".github/workflows/release-apps.yml"));
    let windows_job = &apps[apps
        .find("\n  windows:\n")
        .expect("release-apps.yml has a windows job")..];
    let at = |needle: &str| {
        windows_job
            .find(needle)
            .unwrap_or_else(|| panic!("release-apps.yml windows job is missing `{needle}`"))
    };
    let check = at(VERIFIER);
    assert!(
        at("- name: Verify the app signatures") < check,
        "the credential-store check must run on the signed app"
    );
    assert!(
        check < at("- name: Package the app"),
        "the credential-store check must pass before the app is packaged"
    );
    assert!(
        windows_job[check..].contains("app-publish/TraceCommons.exe"),
        "the release check must launch the shipped publish tree's app"
    );

    let clients = executable_text(&read(".github/workflows/clients.yml"));
    assert!(
        clients.contains(&format!("../{VERIFIER}")),
        "clients.yml must run the credential-store check on the Windows app"
    );
    assert!(
        clients.contains("'credential_store_self_check::' --ignored"),
        "clients.yml must run the FFI self-check against the real Credential Manager"
    );

    let verifier = read(VERIFIER);
    assert!(verifier.contains("TRACE_COMMONS_CREDENTIAL_STORE_CHECK_OUT"));
    assert!(verifier.contains("StartsWith('reachable')"));
}

fn assert_windows_signing_is_hardened(label: &str, text: &str) {
    // Microsoft's dlib driven by signtool, NOT the marketplace action -- so the
    // client can be verified by content before it runs in a job that holds
    // signing authority.
    assert!(
        text.contains("Azure.CodeSigning.Dlib.dll"),
        "{label}: Windows signing drives Microsoft's Trusted Signing dlib via signtool"
    );
    assert!(
        !text.contains("azure/trusted-signing-action"),
        "{label}: the marketplace action was deliberately replaced by the SHA-verified \
         dlib; reintroducing it drops the content check"
    );
    assert!(
        text.contains("TRUSTED_SIGNING_CLIENT_SHA256")
            && text.contains("Refusing to expand a potentially tampered"),
        "{label}: the signing client must be verified by SHA-256 and fail closed before \
         extraction"
    );
    // Trusted Signing certificates are valid for roughly three days. Without
    // an RFC3161 countersignature the signature stops validating days after
    // release -- a failure no same-day test would catch.
    assert!(
        text.contains("/tr http://timestamp.acs.microsoft.com"),
        "{label}: every sign invocation needs an RFC3161 timestamp server: Trusted \
         Signing certificates carry ~3-day validity, so the countersignature \
         is the only reason a signature outlives them"
    );
    assert!(
        text.contains("/td SHA256"),
        "{label}: the timestamp digest algorithm must be pinned alongside /tr"
    );
    assert!(
        text.contains("signtool") || text.contains("Get-AuthenticodeSignature"),
        "{label}: the signature must be verified in the job, not assumed"
    );
    // Each real `signtool ... sign` invocation must carry its own /tr
    // timestamp flag. A `contains("/tr ")` check alone (as above) only
    // proves at least one sign call is timestamped -- it says nothing about
    // a second `signtool sign` added later without one, which would pass
    // that check while shipping an untimestamped binary. Comments mention
    // "/tr " in prose (see above), so count only non-comment lines.
    let executable_lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    // Match the ACT of signing, not one spelling of it. An earlier version
    // filtered on the literal `TS_SIGNTOOL" sign`, so a sign call written with
    // any other variable or an absolute path counted as zero invocations and
    // made the >= comparison below vacuously true -- the exact regression this
    // assertion exists to catch.
    let sign_invocations = executable_lines
        .iter()
        .filter(|line| {
            let l = line.to_lowercase();
            // " sign " with BOTH spaces: `-Filter signtool.exe` contains
            // " signtool", whose prefix is " sign", so a looser test counts the
            // tool-discovery line as an invocation.
            l.contains("signtool") && l.contains(" sign ")
        })
        .count();
    assert!(
        sign_invocations > 0,
        "{label}: found no signtool sign invocation at all -- either the \
         Windows signing step was removed or this detector no longer matches it"
    );
    let tr_flags = executable_lines
        .iter()
        .filter(|line| line.contains("/tr "))
        .count();
    assert!(
        tr_flags >= sign_invocations,
        "{label}: found {sign_invocations} `signtool sign` invocation(s) but \
         only {tr_flags} /tr flag(s) -- every sign call must be timestamped"
    );
}

fn extract_between<'a>(haystack: &'a str, prefix: &str, suffix: char) -> &'a str {
    let start = haystack
        .find(prefix)
        .unwrap_or_else(|| panic!("expected to find {prefix:?}"))
        + prefix.len();
    let end = haystack[start..]
        .find(suffix)
        .unwrap_or_else(|| panic!("expected a closing {suffix:?} after {prefix:?}"));
    &haystack[start..start + end]
}

/// A comment in both workflows claims "the test pins the hash constant in
/// each", but the only check was that the identifier
/// TRUSTED_SIGNING_CLIENT_SHA256 appears in each file -- never that the two
/// files' hash and version constants actually AGREE. They are
/// byte-identical today, which makes the gap latent rather than visible: a
/// bump to one file without the other would sign with mismatched
/// expectations and nothing here would catch it.
///
/// The hash constant is still duplicated directly between the two workflow
/// files: `release-apps.yml`'s windows job passes its
/// `TRUSTED_SIGNING_CLIENT_SHA256` env var into
/// `scripts/windows/setup-trusted-signing.ps1` as `-ExpectedSha256` rather
/// than hardcoding it, but `release-contributor.yml` still hardcodes its own
/// copy inline -- so the two workflow-level values must still agree.
///
/// The nuget version pin moved when `release-apps.yml`'s windows job was
/// wired to the extracted scripts: it no longer sets `$nugetVersion` itself
/// and instead relies on `setup-trusted-signing.ps1`'s own default
/// (`-NuGetVersion`, unset by the caller). `release-contributor.yml` still
/// sets `$nugetVersion` inline. The duplication that must not drift is now
/// between the script's default and the contributor workflow's inline value.
#[test]
fn duplicated_windows_signing_constants_do_not_drift_between_workflows() {
    let apps = read(".github/workflows/release-apps.yml");
    let contributor = read(".github/workflows/release-contributor.yml");

    let apps_hash = extract_between(&apps, "TRUSTED_SIGNING_CLIENT_SHA256: ", '\n').trim();
    let contributor_hash =
        extract_between(&contributor, "TRUSTED_SIGNING_CLIENT_SHA256: ", '\n').trim();
    assert_eq!(
        apps_hash, contributor_hash,
        "release-apps.yml and release-contributor.yml pin different \
         TRUSTED_SIGNING_CLIENT_SHA256 values -- these must agree or one \
         workflow is trusting a different signing-client binary than the \
         other"
    );
    assert!(
        !apps.contains("$nugetVersion"),
        "release-apps.yml's windows job inlines $nugetVersion again -- it \
         should be relying on setup-trusted-signing.ps1's -NuGetVersion \
         default instead, or this test is checking the wrong value"
    );

    let script = read("scripts/windows/setup-trusted-signing.ps1");
    let apps_version = extract_between(&script, "NuGetVersion = '", '\'');
    let contributor_version = extract_between(&contributor, "$nugetVersion = \"", '"');
    assert_eq!(
        apps_version, contributor_version,
        "scripts/windows/setup-trusted-signing.ps1's default -NuGetVersion \
         and release-contributor.yml's inline $nugetVersion pin different \
         Microsoft.Trusted.Signing.Client nuget versions -- these must \
         agree, since the pinned SHA-256 is only valid for one version"
    );
}

#[test]
fn flatpak_manifest_has_its_vendored_sources_enabled() {
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    assert!(
        !manifest.contains("only-arches: []"),
        "the cargo-sources.json entry is still disabled, so the \
         network-sandboxed cargo build cannot resolve any crate"
    );
    let sources =
        repo_root().join("crates/trace-commons-contributor-gtk/flatpak/cargo-sources.json");
    assert!(
        sources.exists(),
        "cargo-sources.json must be generated and committed; \
         `cargo --offline build` has no crates without it"
    );
    // The confinement argument only holds if the grants stay narrow.
    assert!(
        manifest.contains("--filesystem=~/.claude/projects:ro")
            && manifest.contains("--filesystem=~/.codex/sessions:ro"),
        "the two read-only session roots must remain the only filesystem grants"
    );
    assert!(
        !manifest.contains("--filesystem=home"),
        "a blanket home grant defeats the point of shipping this confined"
    );
    // The third grant is the host link's runtime directory (host-daemon
    // mode, docs/superpowers/specs/2026-11-17-linux-flatpak-host-daemon-design.md):
    // one socket and one lock file, never the host state directory that
    // holds the device key.
    assert!(
        manifest.contains("--filesystem=xdg-run/trace-commons:create"),
        "the window reaches the host daemon through the host link's runtime \
         directory and nothing wider"
    );
    assert!(
        !manifest.contains("--filesystem=xdg-config"),
        "the host state directory holds the device key; the sandbox must not \
         be granted it to reach the daemon socket"
    );
    assert_eq!(
        manifest.matches("--filesystem=").count(),
        3,
        "the two read-only session roots and the host link's runtime \
         directory must be the ONLY filesystem grants; another would widen \
         what a transcript-reading app can reach"
    );
}

#[test]
fn flatpak_manifest_grants_network_to_the_in_sandbox_daemon() {
    // The daemon runs inside the sandbox and talks to the Trace Commons
    // server and NEAR AI; without --share=network it cannot enroll, upload
    // or reach inference. Only the finish-args section is checked, so a
    // comment mentioning the flag cannot satisfy this.
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    let finish_args: Vec<&str> = manifest
        .lines()
        .skip_while(|l| !l.starts_with("finish-args:"))
        .skip(1)
        .take_while(|l| l.starts_with(' ') || l.is_empty())
        .map(str::trim)
        .collect();
    assert!(
        finish_args.contains(&"- --share=network"),
        "finish-args must include --share=network, or the in-sandbox daemon \
         cannot reach the server or NEAR AI"
    );
}

#[test]
fn cargo_sources_json_looks_like_a_real_generated_source_list() {
    // Plain std::fs plus a manual scan, deliberately: a JSON dependency for
    // one test is not worth it, and this is only meant to catch the file
    // being truncated, replaced with `{}`, or hand-edited into something
    // without checksums -- not to catch drift against Cargo.lock.
    //
    // This once compared url-count against sha256-count, with a note saying
    // that a `type: git` dependency would emit a url and a commit but no
    // sha256, and that if the GTK crate ever gained one the comparison
    // should move to `"type": "archive"` occurrences. It gained one: the
    // embedded IronWire proxy is a git dependency, and this file now carries
    // git sources alongside the registry archives. So the check is the one
    // that note prescribed -- every *archive* carries a checksum, and the
    // urls account for exactly the archives plus the git sources, so a
    // dropped entry of either kind still fails.
    let sources = read("crates/trace-commons-contributor-gtk/flatpak/cargo-sources.json");
    let trimmed = sources.trim();
    assert!(
        trimmed.starts_with('[') && trimmed.ends_with(']'),
        "cargo-sources.json must be a JSON array, as flatpak-cargo-generator.py \
         produces; got something else entirely"
    );
    let url_count = sources.matches("\"url\"").count();
    let sha256_count = sources.matches("\"sha256\"").count();
    let archive_count = sources.matches("\"type\": \"archive\"").count();
    let git_count = sources.matches("\"type\": \"git\"").count();
    assert!(
        url_count > 0,
        "cargo-sources.json is empty or missing url entries; \
         it looks truncated or hand-edited"
    );
    assert!(
        archive_count > 0,
        "cargo-sources.json has no registry archives at all; \
         it looks truncated or hand-edited"
    );
    assert_eq!(
        archive_count, sha256_count,
        "every archive source must carry a sha256; a hand-edited or \
         corrupted file could drop checksums silently, which is exactly \
         what this manifest's own comment warns against"
    );
    assert_eq!(
        url_count,
        archive_count + git_count,
        "every source must carry a url, and the only two kinds this \
         generator emits are archives and git checkouts; a count that does \
         not add up means an entry was dropped or a new source kind \
         appeared that this scan does not understand"
    );

    // Cheap half of the drift problem: catch a `cargo update` inside the
    // GTK crate that was never followed by regenerating cargo-sources.json.
    // This does not parse TOML (no new dependency) -- it walks Cargo.lock's
    // `[[package]]` blocks by hand, which is stable enough for this format.
    // It cannot catch every kind of drift (a source removed but a stale
    // entry left behind, for instance), but a registry package in the
    // lockfile with no matching vendor entry is exactly the failure that
    // would otherwise surface 60 minutes into a release job, at the
    // network-sandboxed `cargo --offline build` step.
    let lockfile = read("crates/trace-commons-contributor-gtk/Cargo.lock");
    for block in lockfile.split("[[package]]").skip(1) {
        if !block.contains("source = \"registry+") {
            continue; // path/git dependencies aren't vendored this way
        }
        let name = block
            .lines()
            .find_map(|l| l.trim().strip_prefix("name = \""))
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or_else(|| panic!("package block with no name:\n{block}"));
        let version = block
            .lines()
            .find_map(|l| l.trim().strip_prefix("version = \""))
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or_else(|| panic!("package block with no version:\n{block}"));
        let dest = format!("cargo/vendor/{name}-{version}\"");
        assert!(
            sources.contains(&dest),
            "Cargo.lock has {name} {version} from a registry, but \
             cargo-sources.json has no {dest} entry -- it is stale; \
             regenerate it with flatpak-cargo-generator.py"
        );
    }
}

#[test]
fn contributor_release_notes_do_not_teach_past_gatekeeper() {
    let workflow = read(".github/workflows/release-contributor.yml");
    for stale in [
        "not code-signed or notarized",
        "Signing needs an Apple Developer identity and is not set up yet",
    ] {
        assert!(
            !workflow.contains(stale),
            "the release notes still say {stale:?}, which trains \
             contributors past the warning that should stop a tampered build"
        );
    }
    assert!(
        workflow.contains("notarytool"),
        "the macOS CLI binaries must be notarized"
    );
    // notarytool accepts a disk image, a package, or a zip -- never a bare
    // Mach-O. `ditto -c -k` is what actually produces that zip; checking for
    // the bare substring "zip" would also match "$OUT.zip", "pkgZip", and
    // assorted comments, so it can never fail.
    assert!(
        workflow.contains("ditto -c -k"),
        "a bare binary cannot be submitted for notarization; zip it first"
    );
    assert!(
        workflow.contains("x86_64-pc-windows-msvc"),
        "Windows must be in the release matrix"
    );
    // notarytool's --wait exit status is not documented to be non-zero for a
    // rejected submission, so the workflow must parse the verdict itself
    // rather than trusting the exit code.
    assert!(
        workflow.contains("notary.json") && workflow.contains("Accepted"),
        "notarization must parse the submitted verdict and refuse to publish \
         anything other than 'Accepted'"
    );
}

/// make-app-bundle.sh must build the FFI dylib for both Apple silicon and
/// Intel, lipo them into one dylib, and tell `swift build` to produce a
/// universal executable -- otherwise the app bundle silently only runs on
/// whichever architecture built it, which would still sign, notarize and
/// pass Gatekeeper before failing to launch for the other half of users.
/// Since the DMG this produces is now universal, its filename (read by the
/// cask-bump step's checksum lookup) must not claim a single architecture.
#[test]
fn macos_app_bundle_builds_and_lipos_both_architectures() {
    let script = read("macos/scripts/make-app-bundle.sh");
    assert!(
        script.contains("aarch64-apple-darwin") && script.contains("x86_64-apple-darwin"),
        "make-app-bundle.sh must build the FFI dylib for both \
         aarch64-apple-darwin and x86_64-apple-darwin"
    );
    assert!(
        script.contains("lipo -create"),
        "the two architecture-specific dylibs must be lipo'd into one \
         universal dylib before swift build links against them"
    );
    assert!(
        script.contains("--arch arm64") && script.contains("--arch x86_64"),
        "swift build must be passed --arch arm64 --arch x86_64 so the app \
         executable is universal, not just the dylib it links"
    );

    // cargo stamps each per-target dylib with its own target/<triple>/...
    // install name. Setting @rpath on the staged universal dylib before
    // `swift build` links it ensures both slices record @rpath rather than
    // leaving x86_64 pointing at the CI runner's build directory.
    let set_staged_id = script
        .find("install_name_tool -id \"@rpath/$DYLIB_NAME\" \"$STAGING_DIR/$DYLIB_NAME\"")
        .expect("make-app-bundle.sh must set @rpath install name on the staged universal dylib");
    let swift_build = script
        .find("swift build --configuration")
        .expect("make-app-bundle.sh must invoke swift build");
    assert!(
        set_staged_id < swift_build,
        "staged universal dylib install name must be set to @rpath BEFORE swift build links it"
    );
    assert!(
        !script.contains("DYLIB_PATHS[0]"),
        "make-app-bundle.sh must never inspect only DYLIB_PATHS[0] when rewriting install names"
    );
    assert!(
        script.contains("otool -arch \"$arch\" -L"),
        "make-app-bundle.sh must verify dynamic library paths on every architecture slice"
    );

    let workflow = read(".github/workflows/release-apps.yml");
    assert!(
        workflow.contains("Gateway-${SHORT_VERSION}.dmg") && !workflow.contains("-arm64.dmg"),
        "the DMG is universal now, so its filename must not carry an \
         architecture suffix"
    );
}

/// The release DMG is named Gateway, file and volume (owner, 2026-11-11);
/// the app inside keeps its bundle name. The appcast, `latest.json` and
/// the release asset must all name the same file, or an update points at a
/// download that does not exist.
#[test]
fn the_release_dmg_is_named_gateway() {
    let workflow = executable_text(&read(".github/workflows/release-apps.yml"));
    assert!(
        !workflow.contains("Near.ai-"),
        "release-apps.yml still names a Near.ai- DMG somewhere"
    );
    for needed in [
        "OUT=\"Gateway-${SHORT_VERSION}.dmg\"",
        "F=\"dist/macos-dmg/Gateway-$V.dmg\"",
        "$BASE/Gateway-$V.dmg=",
        "app-v$V/Gateway-$V.dmg\"",
        "--dmg-path \"dist/macos-dmg/Gateway-$V.dmg\"",
    ] {
        assert!(
            workflow.contains(needed),
            "release-apps.yml must contain `{needed}`"
        );
    }
    let production = read("macos/channels/production.env");
    assert!(
        production
            .lines()
            .any(|line| line == "TC_DMG_VOLUME_NAME=Gateway"),
        "the production DMG's volume is named Gateway"
    );
    let dmg = read("macos/scripts/make-release-dmg.sh");
    // package_app names each DMG's volume from its third argument; the
    // Gateway's call passes TC_DMG_VOLUME_NAME.
    assert!(
        dmg.contains("-volname \"$VOLUME\"")
            && dmg.contains("package_app \"$APP\" \"$DMG\" \"$TC_DMG_VOLUME_NAME\""),
        "make-release-dmg.sh must name the volume from TC_DMG_VOLUME_NAME"
    );
}

#[test]
fn contributor_release_notes_do_not_promise_an_unpublished_flatpak() {
    let workflow = read(".github/workflows/release-contributor.yml");
    // The linux-flatpak job (in release-apps.yml) publishes the signed OSTree
    // repo, but only on a tag push of app-v* -- a wholly separate workflow
    // and trigger from this file's contributor-v* releases. Pointing this
    // workflow's release notes at that bucket would promise Linux
    // contributors a channel this workflow itself never fills.
    assert!(
        !workflow.contains("tracecommons-flatpak"),
        "the release-contributor notes must not point at the flatpak bucket; \
         that channel is published by release-apps.yml on a different tag"
    );
    assert!(
        workflow.contains("Verify it against the published"),
        "the Linux binary ships unsigned; the notes must point at the \
         checksum, not at a signed distribution channel that does not exist"
    );
}

#[test]
fn flatpak_repo_is_gpg_signed_before_publication() {
    let script = read("scripts/flatpak/build-and-sign.sh");
    assert!(
        script.contains("build-sign") && script.contains("build-update-repo"),
        "both the commit and the repo summary must be signed; a signed commit \
         under an unsigned summary still lets a repo be rolled back or \
         truncated by whoever serves it"
    );
    assert!(
        script.contains("--gpg-sign"),
        "the OSTree repo must be signed with our key"
    );
    let publish = read("scripts/flatpak/publish-repo.sh");
    assert!(
        publish.contains("GPGKey="),
        "the .flatpakref must embed the public key, or the contributor's \
         first install has nothing to verify against"
    );
}

/// GNOME Software shows the `.flatpakref`'s `Title=` when the app is
/// installed from it, so it is the app's name, the one its windows use.
#[test]
fn flatpakref_title_is_the_app_name() {
    let publish = read("scripts/flatpak/publish-repo.sh");
    let titles: Vec<&str> = publish
        .lines()
        .filter_map(|l| l.strip_prefix("Title="))
        .collect();
    assert_eq!(
        titles,
        [trace_commons_contributor::brand::APP_NAME],
        "the .flatpakref Title= must be the app's name"
    );
}

/// summary.sig is not a bare detached OpenPGP signature -- it is an OSTree
/// GVariant whose `ostree.gpgsigs` key holds the detached signatures. A
/// `gpg --verify summary.sig summary` call always fails with "no valid
/// OpenPGP data found" against a real signed repo (confirmed empirically),
/// so that check would abort every publish regardless of whether the repo
/// was actually signed. The real check has to go through OSTree's own
/// summary-verification path (a remote with gpg-verify-summary plus a
/// pull), not a raw gpg invocation against the file.
#[test]
fn publish_script_does_not_gpg_verify_the_raw_summary_file() {
    let publish = read("scripts/flatpak/publish-repo.sh");
    let executable_lines: Vec<&str> = publish
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    assert!(
        !executable_lines
            .iter()
            .any(|line| line.contains("gpg --verify")),
        "summary.sig is an OSTree GVariant, not a bare detached OpenPGP \
         signature -- `gpg --verify` against it always fails with \"no \
         valid OpenPGP data found\", even on a correctly signed repo, so \
         this check would abort every publication"
    );
    assert!(
        publish.contains("gpg-verify-summary"),
        "publish-repo.sh must verify the summary the way an OSTree/flatpak \
         client actually does: import the key into a remote with \
         gpg-verify-summary enabled and pull"
    );
}

/// `ostree show "$ref" | grep -qi signature` is a substring test, and
/// `ostree show`'s own no-signature and untrusted-key error paths BOTH
/// contain the word "signature" ("no signatures found", "Can't check
/// signature: public key not found") -- confirmed against a real unsigned
/// commit, which matches that grep despite carrying no signature at all.
#[test]
fn sign_script_checks_detached_metadata_not_a_signature_substring() {
    let script = read("scripts/flatpak/build-and-sign.sh");
    let executable_lines: Vec<&str> = script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    assert!(
        !executable_lines
            .iter()
            .any(|line| line.contains("show \"$ref\" | grep")),
        "a substring grep over `ostree show` output cannot distinguish \
         signed from unsigned: OSTree's own error messages for missing or \
         untrusted signatures both contain the word \"signature\""
    );
    assert!(
        script.contains("--print-detached-metadata-key=ostree.gpgsigs"),
        "the unsigned-repo guard must test for the detached ostree.gpgsigs \
         metadata key, which is absent (non-zero exit) on an unsigned \
         commit and present (zero exit) on a signed one"
    );
}

/// GitHub's workflow_dispatch ref selector accepts a tag ref, so
/// `startsWith(github.ref, 'refs/tags/')` alone is satisfied by dispatching
/// with ref `contributor-v0.1.0` -- a manual dispatch would then publish a
/// real release and open a tap PR, contradicting this file's own header
/// comment and docs/release-runbook.md, which both say a dispatch never
/// publishes. The gate must require the push event as well, exactly as
/// release-apps.yml's publish job does.
#[test]
fn contributor_publish_requires_a_tag_push_not_just_a_tag_ref() {
    let workflow = read(".github/workflows/release-contributor.yml");
    let publish_start = workflow
        .find("\n  publish:")
        .expect("publish job must exist");
    let publish_job = &workflow[publish_start..];
    let if_line_end = publish_job
        .find("runs-on:")
        .expect("publish job must have a runs-on");
    let gate = &publish_job[..if_line_end];
    assert!(
        gate.contains("github.event_name == 'push'"),
        "the publish job's `if:` must require github.event_name == 'push' \
         in addition to the tag-ref check, or a workflow_dispatch run with \
         a tag-shaped ref input can publish a real release"
    );
}

/// Return only the lines of a workflow that the runner actually executes,
/// so an assertion about what a step *does* cannot be satisfied (or
/// defeated) by a comment describing it.
fn executable_text(workflow: &str) -> String {
    workflow
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// No workflow publishes to a package manager. The Homebrew cask and formula
/// bumps spent HOMEBREW_TAP_TOKEN and the winget bump spent WINGET_PKGS_TOKEN,
/// cross-repository tokens that stopped authenticating and failed release
/// runs after their assets were out (the tap step also skipped the update
/// feed behind it). Both are now done by hand with the releaser's own login
/// (docs/release-runbook.md), so no workflow may read those secrets or push
/// to the tap or a winget-pkgs fork again.
#[test]
fn no_workflow_publishes_to_a_package_manager() {
    let dir = repo_root().join(".github/workflows");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).expect("read .github/workflows") {
        let path = entry.expect("workflow entry").path();
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if ext != "yml" && ext != "yaml" {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let exec = executable_text(&std::fs::read_to_string(&path).expect("read workflow"));
        assert!(
            !exec.contains("HOMEBREW_TAP_TOKEN"),
            "{name} reads HOMEBREW_TAP_TOKEN; tap bumps are made by hand"
        );
        assert!(
            !exec.contains("TraceCommons/homebrew-tap"),
            "{name} reaches TraceCommons/homebrew-tap; tap bumps are made by hand"
        );
        assert!(
            !exec.contains("WINGET_PKGS_TOKEN"),
            "{name} reads WINGET_PKGS_TOKEN; winget is submitted by hand"
        );
        assert!(
            !exec.contains("winget-pkgs"),
            "{name} reaches a winget-pkgs repository; winget is submitted by hand"
        );
        checked += 1;
    }
    assert!(checked > 0, "no workflows found under {}", dir.display());
    assert!(
        !dir.join("tap-bump-staleness.yml").exists(),
        "the tap-bump staleness check watched for bump pull requests no \
         workflow opens any more"
    );
}

/// No release workflow merges a pull request or passes `--admin`, which
/// exists to bypass branch protection and required checks.
#[test]
fn release_workflows_never_merge_or_bypass_checks() {
    for file in [
        ".github/workflows/release-apps.yml",
        ".github/workflows/release-contributor.yml",
    ] {
        let exec = executable_text(&read(file));
        assert!(
            !exec.contains("gh pr merge"),
            "{file} must not merge a pull request"
        );
        assert!(
            !exec.contains("--admin"),
            "{file} must never pass --admin to gh"
        );
    }
}

/// With no workflow touching the tap, the runbook is the only thing that
/// gets a release onto Homebrew. It must say which two files to bump, that
/// every hash is checked against the published `.sha256`, and to merge.
#[test]
fn runbook_tells_the_releaser_to_bump_the_tap_by_hand() {
    let runbook = read("docs/release-runbook.md");
    for needed in [
        "Casks/trace-commons.rb",
        "Formula/trace-commons-contributor.rb",
        ".sha256",
        "merge",
    ] {
        assert!(
            runbook.contains(needed),
            "the runbook's manual tap bump must mention `{needed}`"
        );
    }
    assert!(
        !runbook.contains("tap-bump-staleness"),
        "the runbook must not point at the removed staleness workflow"
    );
}

/// With no workflow submitting to winget, the runbook is the only route.
/// It must name the generator, which hashes the published zip itself, and
/// where the manifests go.
#[test]
fn runbook_tells_the_releaser_to_submit_winget_by_hand() {
    let runbook = read("docs/release-runbook.md");
    for needed in [
        "scripts/winget/generate-manifests.sh",
        "microsoft/winget-pkgs",
    ] {
        assert!(
            runbook.contains(needed),
            "the runbook's manual winget submission must mention `{needed}`"
        );
    }
}

#[test]
fn runbook_states_why_zap_spares_the_device_key() {
    let runbook = read("docs/release-runbook.md");
    assert!(
        runbook.contains("contributor.json"),
        "the runbook must name the file the cask's zap stanza spares"
    );
    assert!(
        runbook.contains("not idempotent"),
        "the runbook must say WHY: /v1/onboard is not idempotent, so deleting \
         the device key burns an invite code that cannot be reissued"
    );
}

/// Every macOS leg of a release builds on the image the app release already
/// uses, macos-26 (owner, 2026-10-16). An older image ships an older Xcode
/// and SDK than the one the signed app is built with.
#[test]
fn release_macos_legs_run_on_macos_26() {
    for path in [
        ".github/workflows/release-apps.yml",
        ".github/workflows/release-contributor.yml",
    ] {
        let workflow = read(path);
        for line in workflow
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
        {
            for old in ["macos-14", "macos-15", "macos-latest"] {
                assert!(
                    !line.contains(old),
                    "{path}: release macOS legs run on macos-26, found {old}: {line}"
                );
            }
        }
    }
}

/// `hdiutil create -srcfolder` without `-size` sizes the image from its own
/// estimate of the folder, and on 2026-10-16 that estimate came up short for
/// app-v0.18.2: "hdiutil: create failed - No space left on device" while
/// copying the app into the image. The DMG is sized explicitly from the
/// app's measured size plus headroom.
#[test]
fn the_release_dmg_is_sized_explicitly() {
    let script = read("macos/scripts/make-release-dmg.sh");
    let create = script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .find(|line| line.contains("hdiutil create"))
        .expect("make-release-dmg.sh creates the DMG with hdiutil");
    assert!(
        create.contains("-size"),
        "hdiutil create must be given an explicit -size: {create}"
    );
}

/// macos-13 is a retired GitHub-hosted runner image. A job targeting a
/// retired image label does not fail -- it queues forever, confirmed
/// empirically against this exact matrix entry. x86_64-apple-darwin must be
/// built as a cross build on macos-26 instead.
#[test]
fn no_workflow_references_the_retired_macos_13_runner() {
    for path in [
        ".github/workflows/release-apps.yml",
        ".github/workflows/release-contributor.yml",
    ] {
        let workflow = read(path);
        let executable_lines: Vec<&str> = workflow
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect();
        assert!(
            !executable_lines
                .iter()
                .any(|line| line.contains("macos-13")),
            "{path}: macos-13 is a retired runner image -- a job targeting \
             it queues forever instead of failing, silently starving that \
             matrix leg. Build x86_64-apple-darwin as a cross build on \
             macos-26 instead."
        );
    }
    let contributor = read(".github/workflows/release-contributor.yml");
    assert!(
        contributor.contains("x86_64-apple-darwin"),
        "the Intel macOS CLI target must still be built somewhere"
    );
}

/// release-apps.yml deliberately keeps contents: write off the
/// workflow-level permissions block and grants it only to the publish job.
/// release-contributor.yml's build job imports a .p12, holds the ASC notary
/// key and carries the Trusted Signing OIDC session -- the same signing
/// authority -- so it must make the same call, not the opposite one.
#[test]
fn contributor_workflow_scopes_contents_write_to_publish_only() {
    let workflow = read(".github/workflows/release-contributor.yml");
    let jobs_start = workflow.find("\njobs:").expect("jobs: block must exist");
    let (top_level, jobs) = workflow.split_at(jobs_start);
    assert!(
        top_level.contains("contents: read"),
        "workflow-level permissions must stay contents: read, matching \
         release-apps.yml -- the build job holds signing authority and \
         must not also inherit repo-write"
    );
    let publish_start = jobs.find("\n  publish:").expect("publish job must exist");
    let publish_job = &jobs[publish_start..];
    assert!(
        publish_job.contains("contents: write"),
        "the publish job must grant itself contents: write at the job \
         level, since the workflow level no longer does"
    );
}

/// The first real release (app-v0.1.0, run 31959830328) failed the flatpak
/// build because org.freedesktop.Sdk.Extension.rust-stable ships a rustc far
/// short of this crate's rust-version floor, and the build is
/// network-sandboxed so rustup cannot rescue it. The fix was to bundle a
/// pinned rust toolchain as a manifest source instead of depending on the
/// SDK extension's version at all.
#[test]
fn flatpak_manifest_bundles_a_pinned_rust_toolchain_per_arch() {
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    for (arch, url, sha256) in [
        (
            "x86_64",
            "https://static.rust-lang.org/dist/rust-1.96.0-x86_64-unknown-linux-gnu.tar.xz",
            "c295047583a56238ea06b43f849f4b877fa12bfd4c7103f8d9a74c94c9c4e108",
        ),
        (
            "aarch64",
            "https://static.rust-lang.org/dist/rust-1.96.0-aarch64-unknown-linux-gnu.tar.xz",
            "371eadcca97062219cbd8593628eb5d2802bc370515d085fedce1b56b2baed57",
        ),
    ] {
        assert!(
            manifest.contains(url),
            "manifest must pin a rust 1.96.0 tarball for {arch}: {url}"
        );
        assert!(
            manifest.contains(sha256),
            "manifest must pin the sha256 for the {arch} rust tarball"
        );
        // Each tarball source must be scoped to its own arch, or an x86_64
        // build would also fetch the aarch64 tarball (and vice versa).
        let url_pos = manifest
            .find(url)
            .unwrap_or_else(|| panic!("{arch} url must be present"));
        let source_start = manifest[..url_pos]
            .rfind("- type: archive")
            .unwrap_or_else(|| {
                panic!("{arch} tarball must be declared as a `type: archive` source")
            });
        let source = &manifest[source_start..url_pos];
        assert!(
            source.contains(&format!("only-arches: [{arch}]")),
            "the {arch} rust tarball source must be scoped with \
             only-arches: [{arch}], or the other arch's build would fetch \
             it too"
        );
    }
}

#[test]
fn flatpak_manifest_no_longer_references_the_rust_stable_sdk_extension() {
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    assert!(
        !manifest.contains("org.freedesktop.Sdk.Extension.rust-stable"),
        "the manifest must not reference the rust-stable SDK extension \
         anymore -- the build now uses its own bundled, pinned toolchain, \
         which was the whole point of bundling it"
    );
    assert!(
        !manifest.contains("/usr/lib/sdk/rust-stable/bin"),
        "the manifest must not append the SDK extension's rust bin dir to \
         PATH anymore; the bundled toolchain's own bin dir replaces it"
    );
}

#[test]
fn flatpak_manifest_pinned_toolchain_meets_the_crates_rust_version_floor() {
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    let cargo_toml = read("crates/trace-commons-contributor-gtk/Cargo.toml");
    let required = cargo_toml
        .lines()
        .find_map(|l| l.trim().strip_prefix("rust-version = \""))
        .and_then(|s| s.strip_suffix('"'))
        .expect("crates/trace-commons-contributor-gtk/Cargo.toml must declare rust-version");
    let pinned = manifest
        .lines()
        .find_map(|l| {
            let l = l.trim();
            l.strip_prefix("url: https://static.rust-lang.org/dist/rust-")
        })
        .and_then(|rest| rest.split('-').next())
        .expect("manifest must pin a rust toolchain url of the form rust-<version>-<arch>-...");
    let mut required_parts = required.split('.').map(|p| p.parse::<u32>().unwrap());
    let mut pinned_parts = pinned.split('.').map(|p| p.parse::<u32>().unwrap());
    let required_tuple = (
        required_parts.next().unwrap_or(0),
        required_parts.next().unwrap_or(0),
        required_parts.next().unwrap_or(0),
    );
    let pinned_tuple = (
        pinned_parts.next().unwrap_or(0),
        pinned_parts.next().unwrap_or(0),
        pinned_parts.next().unwrap_or(0),
    );
    assert!(
        pinned_tuple >= required_tuple,
        "the manifest pins rust {pinned} but crates/trace-commons-contributor-gtk/Cargo.toml \
         requires rust-version = \"{required}\"; bump the pinned tarball \
         (url + sha256, both arches) before releasing"
    );
}

/// Runs info-plist.sh with a given TC_SPARKLE_PUBLIC_ED_KEY (None = unset).
///
/// Unix-only for the same reason as its two callers below: it shells out to
/// bash. It carries its own `cfg` rather than relying on theirs, because an
/// ungated helper whose only callers are gated is dead code on Windows, and
/// this crate builds its tests under `-D warnings`.
#[cfg(unix)]
fn info_plist_with_key(key: Option<&str>) -> String {
    let script = repo_root().join("macos/scripts/info-plist.sh");
    let mut command = Command::new("bash");
    command.arg(&script).args(["0.4.2", "17"]);
    match key {
        Some(value) => {
            command.env("TC_SPARKLE_PUBLIC_ED_KEY", value);
        }
        None => {
            command.env_remove("TC_SPARKLE_PUBLIC_ED_KEY");
        }
    }
    let output = command.output().expect("failed to run info-plist.sh");
    assert!(
        output.status.success(),
        "info-plist.sh failed: {}",
        String::from_utf8_lossy(&output.stderr),
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Unix-only: runs `macos/scripts/info-plist.sh` through bash.
#[cfg(unix)]
#[test]
fn info_plist_carries_the_approved_sparkle_configuration() {
    let plist = info_plist_with_key(Some("dGVzdC1wdWJsaWMta2V5LWJhc2U2NC12YWx1ZQ=="));

    assert!(
        plist.contains(
            "<key>SUFeedURL</key><string>\
             https://storage.googleapis.com/tracecommons-flatpak/updates/appcast.xml</string>"
        ),
        "the appcast feed URL is wrong or missing:\n{plist}"
    );
    assert!(
        plist.contains(
            "<key>SUPublicEDKey</key><string>dGVzdC1wdWJsaWMta2V5LWJhc2U2NC12YWx1ZQ==</string>"
        ),
        "the EdDSA public key was not injected:\n{plist}"
    );
    // Checks on, install off. Sparkle checks in the background without ever
    // asking permission to check, and nothing is replaced until a person
    // says yes. Flipping SUAutomaticallyUpdate to true would make this app
    // swap its own bytes silently, which the design forbids.
    assert!(
        plist.contains("<key>SUEnableAutomaticChecks</key><true/>"),
        "automatic checks are not enabled:\n{plist}"
    );
    assert!(
        plist.contains("<key>SUAutomaticallyUpdate</key><false/>"),
        "automatic install must stay off:\n{plist}"
    );
    assert!(
        plist.contains("<key>SUScheduledCheckInterval</key><integer>86400</integer>"),
        "the daily check interval is wrong or missing:\n{plist}"
    );
}

/// Unix-only: runs `macos/scripts/info-plist.sh` through bash.
#[cfg(unix)]
#[test]
fn info_plist_ships_no_feed_at_all_without_a_public_key() {
    // Fail closed. A bundle with a feed but no key would ask Sparkle to
    // fetch an appcast it cannot authenticate; a bundle with neither simply
    // has no update path, which is the correct state for a dev build.
    let plist = info_plist_with_key(None);
    assert!(
        !plist.contains("SUFeedURL"),
        "a keyless bundle must not carry a feed URL:\n{plist}"
    );
    assert!(
        !plist.contains("SUPublicEDKey"),
        "a keyless bundle must not carry an empty key:\n{plist}"
    );
    assert!(
        plist.contains("<key>SUEnableAutomaticChecks</key><false/>"),
        "a keyless bundle must not enable automatic checks:\n{plist}"
    );
}

#[test]
fn the_release_script_refuses_without_the_sparkle_public_key() {
    let script = read("macos/scripts/make-release-dmg.sh");
    assert!(
        script.contains("TC_SPARKLE_PUBLIC_ED_KEY"),
        "make-release-dmg.sh must require TC_SPARKLE_PUBLIC_ED_KEY. A release \
         built without it ships an app that can never receive an update, and \
         nothing about the DMG would look wrong."
    );
}

#[test]
fn the_release_workflow_passes_the_sparkle_public_key() {
    let workflow = read(".github/workflows/release-apps.yml");
    assert!(
        workflow.contains("TC_SPARKLE_PUBLIC_ED_KEY: ${{ secrets.SPARKLE_PUBLIC_ED_KEY }}"),
        "the macOS release job must pass the Sparkle public key through"
    );
}

#[test]
fn the_bundle_script_embeds_sparkle_with_ditto() {
    let script = read("macos/scripts/make-app-bundle.sh");
    assert!(
        script.contains("Sparkle.xcframework"),
        "make-app-bundle.sh must locate the Sparkle XCFramework. SwiftPM \
         links it but never embeds it; without a copy step the signed, \
         notarized app crashes on launch with 'Library not loaded'."
    );
    assert!(
        script.contains("macos-arm64_x86_64"),
        "the universal XCFramework slice must be named explicitly"
    );
    assert!(
        script.contains("ditto"),
        "a framework must be copied with ditto: Versions/Current, Resources \
         and the top-level binary are symlinks, and a copy that dereferences \
         them produces a bundle codesign rejects"
    );
}

#[test]
fn no_script_signs_sparkle_with_deep() {
    for path in [
        "macos/scripts/make-app-bundle.sh",
        "macos/scripts/make-release-dmg.sh",
    ] {
        let script = read(path);
        for line in script.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with('#') {
                continue;
            }
            if trimmed.contains("codesign") && trimmed.contains("--sign") {
                assert!(
                    !line.contains("--deep"),
                    "{path}: codesign --sign --deep re-signs Sparkle's Downloader \
                     XPC service without its entitlements. Sign inside-out \
                     instead. Offending line: {line}"
                );
            }
        }
    }
}

#[test]
fn the_bundle_script_signs_sparkle_inside_out() {
    let script = read("macos/scripts/make-app-bundle.sh");
    let order = [
        "XPCServices/Installer.xpc",
        "XPCServices/Downloader.xpc",
        "Versions/B/Autoupdate",
        "Versions/B/Updater.app",
    ];
    let mut previous = 0usize;
    for needle in order {
        let at = script
            .find(needle)
            .unwrap_or_else(|| panic!("make-app-bundle.sh never mentions {needle}"));
        assert!(
            at > previous,
            "{needle} is signed out of order; nested code must be signed \
             before the framework that seals it"
        );
        previous = at;
    }
    assert!(
        script.contains("--preserve-metadata=entitlements"),
        "Downloader.xpc must be signed with --preserve-metadata=entitlements \
         (Sparkle >= 2.6), or it loses the entitlement it needs"
    );
}

#[test]
fn the_release_script_signs_every_sparkle_component_for_notarization() {
    let script = read("macos/scripts/make-release-dmg.sh");
    for needle in [
        "XPCServices/Installer.xpc",
        "XPCServices/Downloader.xpc",
        "Versions/B/Autoupdate",
        "Versions/B/Updater.app",
        "--preserve-metadata=entitlements",
    ] {
        assert!(
            script.contains(needle),
            "make-release-dmg.sh must sign {needle}. Notarization rejects the \
             whole submission when any nested Mach-O lacks a Developer ID \
             signature, a secure timestamp, or the hardened runtime."
        );
    }
    // Everything nested must be signed before the app bundle that seals it.
    let last_sparkle = script
        .rfind("Sparkle.framework")
        .expect("make-release-dmg.sh never mentions Sparkle.framework");
    let outer_sign = script
        .find("--sign \"$MACOS_SIGNING_IDENTITY\" \"$APP\"")
        .expect("the outer app signing call changed shape");
    assert!(
        last_sparkle < outer_sign,
        "Sparkle is signed after the app bundle; signing the outer bundle \
         first is invalidated the moment anything inside it is touched"
    );
}

#[test]
fn the_release_workflow_publishes_the_appcast() {
    let wf = read(".github/workflows/release-apps.yml");
    assert!(
        wf.contains("generate-appcast.sh"),
        "release-apps.yml must run generate-appcast.sh. Without it SUFeedURL \
         404s and every Sparkle check fails closed and silently -- the app \
         reports no update forever and nothing logs an error."
    );
    assert!(
        wf.contains("sparkle-signing-key"),
        "the appcast must be signed with the Sparkle EdDSA key from Secret Manager"
    );
    assert!(
        wf.contains("appcast.xml"),
        "the generated appcast must be uploaded to the bucket"
    );
}

/// Splits a job body into its steps: each starts at a `      - ` line. Text
/// before the first step (the job header) belongs to no step. A comment
/// written above a step is attached to the PREVIOUS step, since it precedes
/// the step's `- ` line.
fn job_steps(job: &str) -> Vec<String> {
    let mut steps: Vec<String> = Vec::new();
    for line in job.lines() {
        if line.starts_with("      - ") {
            steps.push(String::new());
        }
        if let Some(step) = steps.last_mut() {
            step.push_str(line);
            step.push('\n');
        }
    }
    steps
}

/// Extracts the text of one top-level job block from a workflow file: from
/// `\n  <name>:` up to (but not including) the next line matching `\n  <ident>:`
/// at the same two-space indent, or end of file.
fn extract_job<'a>(workflow: &'a str, name: &str) -> &'a str {
    let marker = format!("\n  {name}:");
    let start = workflow
        .find(&marker)
        .unwrap_or_else(|| panic!("expected to find job {name}"));
    let body_start = start + marker.len();
    let rest = &workflow[body_start..];
    // `split_inclusive` keeps the terminator in each item, so `line.len()` is
    // the true byte width whether the file ends its lines with LF or CRLF.
    // `str::lines()` strips a trailing `\r` but the cursor here only added one
    // byte back, so under CRLF every line under-counted by one, the drift
    // accumulated down the file, and the job body was returned truncated --
    // which surfaced as an assertion claiming a step near the end of the job
    // did not exist. See `workflow_parsing_survives_a_crlf_checkout`.
    let end = rest
        .split_inclusive('\n')
        .scan(0usize, |pos, line| {
            let this_pos = *pos;
            *pos += line.len();
            Some((this_pos, line))
        })
        .find(|(_, line)| {
            let line = line.trim_end_matches(['\r', '\n']);
            !line.is_empty()
                && line.starts_with("  ")
                && !line.starts_with("    ")
                && line.trim_end().ends_with(':')
        })
        .map(|(pos, _)| pos)
        .unwrap_or(rest.len());
    &workflow[start..body_start + end]
}

/// The MSIX build's own layout puts the package one directory deeper and
/// under the MSBuild project's name, not the packaging identity -- so the
/// filename discovered on disk is NOT assumed to be
/// `Iqlusion.TraceCommons_<quad>_x64.msix`. If the job published under
/// a name it invented (or a hardcoded one) while the feed's MainPackage@Uri
/// named something else, every client would resolve the feed successfully
/// and then 404 fetching the package -- a silent no-op with no error surface
/// anywhere. The fix is architectural: exactly one source of truth for the
/// filename (`steps.pkg.outputs.name`, itself discovered via a glob rather
/// than assumed), threaded unchanged into the feed generator's
/// `-PackageFileName` and the `gcloud storage cp` destination object name.
/// This test pins that architecture in text so a future edit that
/// reintroduces a second, divergent name is caught here instead of first
/// being noticed by a contributor's update silently doing nothing.
#[test]
fn windows_msix_publish_name_matches_appinstaller_feed_name() {
    let workflow = read(".github/workflows/release-apps.yml");
    let job = extract_job(&workflow, "windows-app");

    // The package name is discovered from disk, never spelled out as a
    // literal `Iqlusion.TraceCommons_...msix` anywhere in the job.
    assert!(
        job.contains("Get-ChildItem -Recurse -Filter *.msix -Path windows\\dist\\msix"),
        "the job must discover the built package's name by globbing the \
         real output directory rather than assuming a filename"
    );
    assert!(
        !job.contains("Iqlusion.TraceCommons_"),
        "the job must never hardcode a package filename derived from the \
         packaging identity -- MSBuild's Test-layout output is named after \
         the project, not the identity, and the two can diverge"
    );

    // steps.pkg.outputs.name is the single source of truth: it must appear
    // in a `PKG_NAME` env binding at least twice -- once for the step that
    // builds the feed (which sets -PackageFileName from it) and once for the
    // step that uploads the package to the bucket (which uses it as the
    // destination object name). If either step invented its own name, this
    // count would drop to a value that no longer entails they're the same
    // string.
    let pkg_name_bindings = job
        .matches("PKG_NAME: ${{ steps.pkg.outputs.name }}")
        .count();
    assert!(
        pkg_name_bindings >= 2,
        "expected at least 2 steps to bind PKG_NAME from steps.pkg.outputs.name \
         (found {pkg_name_bindings}) -- the feed-generation step and the \
         publish step must both derive the object name from the same \
         discovered value, or the feed's Uri and the uploaded object name \
         can silently diverge"
    );

    // The feed generator must be invoked with -PackageFileName bound to
    // that same env var, not a literal or a differently-derived value.
    let feed_step_start = job
        .find("Generate the appinstaller feed")
        .expect("the feed-generation step must exist");
    let feed_step = &job[feed_step_start..];
    let make_appinstaller_end = feed_step
        .find("make-appinstaller.ps1")
        .expect("the feed step must call make-appinstaller.ps1")
        + "make-appinstaller.ps1".len();
    let call_block_end = feed_step[make_appinstaller_end..]
        .find("-OutputPath")
        .expect("the make-appinstaller.ps1 call must set -OutputPath")
        + make_appinstaller_end
        + "-OutputPath".len();
    let call_block = &feed_step[..call_block_end];
    assert!(
        call_block.contains("-PackageFileName $env:PKG_NAME"),
        "make-appinstaller.ps1 must be called with -PackageFileName bound to \
         $env:PKG_NAME (steps.pkg.outputs.name), not a literal filename"
    );

    // The publish step must upload under that same PKG_NAME, to
    // windows/$PKG_NAME in the bucket -- exactly what the feed just named.
    let publish_step_start = job
        .rfind("name: Publish")
        .expect("the publish step must exist");
    let publish_step = &job[publish_step_start..];
    assert!(
        publish_step.contains("gs://$env:BUCKET/windows/$env:PKG_NAME"),
        "the publish step must upload the package to windows/$PKG_NAME in \
         the bucket -- the exact filename the feed's MainPackage@Uri names. \
         Uploading under any other name leaves the feed pointing at an \
         object that does not exist."
    );

    // And the package must go up before the feed: a feed naming an object
    // not yet present is a window where every update check 404s.
    let pkg_upload_pos = publish_step
        .find("gs://$env:BUCKET/windows/$env:PKG_NAME")
        .unwrap();
    let feed_upload_pos = publish_step
        .find("gs://$env:BUCKET/windows/NearAIGateway.appinstaller")
        .expect("the publish step must also upload the feed");
    assert!(
        pkg_upload_pos < feed_upload_pos,
        "the package must be uploaded before the feed, so there is never a \
         window in which the feed names an object that is not there yet"
    );
}

#[test]
fn windows_msix_job_installs_and_verifies_before_publishing() {
    let workflow = read(".github/workflows/release-apps.yml");
    let job = extract_job(&workflow, "windows-app");

    assert!(job.contains("environment: release"));
    for needle in [
        "Add-AppxPackage -Path $env:PKG",
        "the package did not register",
        "does not match the stamped",
        "Confirm the state directory is not virtualized",
        "Invoke-CommandInDesktopPackage",
        "Write virtualization is on",
        // The probe must be able to name its cause. A missing file at the
        // real path is equally consistent with virtualization being on and
        // with the container process never having started, so the step also
        // watches the redirected location and reads back a transcript the
        // container process writes outside the redirected tree.
        "LocalCache\\Local\\trace-commons",
        "container process transcript",
        // Get-AppxPackage returning nothing or more than one entry leaves
        // PackageFamilyName empty or an array, and
        // Invoke-CommandInDesktopPackage then silently does nothing.
        "expected exactly 1 registered",
    ] {
        assert!(
            job.contains(needle),
            "windows-app job is missing expected content: {needle}"
        );
    }

    // Publication happens on a push (tag release), or on a dispatch that
    // explicitly sets publish_windows_app and passes its ref and version
    // checks. The build/sign/install/verify steps above run unconditionally so the whole
    // path is provable without ever moving what an installed client pulls.
    for step in ["Authenticate to GCP", "setup-gcloud", "name: Publish"] {
        let at = job
            .find(step)
            .unwrap_or_else(|| panic!("the publish path must have {step}"));
        let if_line = job[at..]
            .lines()
            .find(|l| l.trim_start().starts_with("if:"))
            .unwrap_or_else(|| panic!("{step} must be gated"));
        assert_eq!(
            if_line.trim(),
            "if: github.event_name == 'push' || inputs.publish_windows_app",
            "{step} must publish only on a tag push or an explicit publishing dispatch"
        );
    }
}

#[test]
fn windows_msix_job_is_wired_into_the_release_job_gate_and_artifacts() {
    let workflow = read(".github/workflows/release-apps.yml");
    assert!(
        workflow.contains("\n  windows-app:"),
        "release-apps.yml must define the windows-app job"
    );

    let publish_job = extract_job(&workflow, "publish");

    assert!(
        publish_job
            .lines()
            .find(|line| line.trim_start().starts_with("needs:"))
            .is_some_and(|line| line.contains("windows-app,")),
        "the publish job must depend on windows-app"
    );
    assert!(
        publish_job.contains("needs.windows-app.result == 'success'"),
        "the publish job's gate must treat windows-app as a platform whose \
         success alone justifies running publish"
    );
    assert!(
        publish_job.contains("windows-msix"),
        "the publish job must download the windows-msix artifact"
    );
    assert!(
        publish_job.contains("WINDOWS_APP_RESULT"),
        "the publish job's release-notes step must branch on WINDOWS_APP_RESULT"
    );
    assert!(
        publish_job.contains("NearAIGateway.appinstaller"),
        "the release notes must point contributors at the .appinstaller feed"
    );
}

#[test]
fn live_attestation_is_required_before_app_publication() {
    let workflow = executable_text(&read(".github/workflows/release-apps.yml"));
    let gate = extract_job(&workflow, "release-attestation");
    assert!(gate.contains("open(\"Cargo.lock\", \"rb\")"));
    assert!(gate.contains("ref: ${{ steps.rts.outputs.revision }}"));
    assert!(gate.contains(r#"cp -R release-red-sandbox "$RUNNER_TEMP/release-red-sandbox""#));
    assert!(gate.contains("working-directory: ${{ runner.temp }}/release-red-sandbox"));
    // Gateway shows a trust prompt for a production build the policy does not
    // list, so the blocking pass runs production and staging with every check
    // but the pin. A broken verifier still fails the release here.
    assert!(gate.contains(
        "RTS_LIVE_NEAR_ENVIRONMENT=production RTS_LIVE_COMPOSE_POLICY=mr-config-only \\"
    ));
    assert!(
        gate.contains(
            "RTS_LIVE_NEAR_ENVIRONMENT=staging RTS_LIVE_COMPOSE_POLICY=mr-config-only \\"
        )
    );
    assert!(!gate.contains("for environment in production staging"));
    assert_eq!(
        gate.matches("cargo test --locked --test live_attest -- --ignored --test-threads=1")
            .count(),
        3
    );
    // The pinned pass reports drift and never blocks, and it alone carries
    // the feed keys.
    let steps = job_steps(gate);
    let pinned: Vec<&String> = steps
        .iter()
        .filter(|step| step.contains("RTS_LIVE_COMPOSE_POLICY=pinned"))
        .collect();
    assert_eq!(pinned.len(), 1, "exactly one step runs the pinned policy");
    assert!(pinned[0].contains("continue-on-error: true"));
    assert!(pinned[0].contains("RTS_ATTESTATION_POLICY_PUBLIC_KEYS_HEX:"));
    assert!(pinned[0].contains(
        "7b528575c138cd711ed863eb59a7a95d78d79d222a8a962ddb25196ccc14db5c,\
         39982511b3d64da04fbb22cbec7e6040ae5c844ec750a428e6528f221ffd4d17"
    ));
    for step in &steps {
        if step.contains("RTS_LIVE_COMPOSE_POLICY=pinned") {
            assert!(step.contains("continue-on-error: true"));
        }
        if step.contains("RTS_ATTESTATION_POLICY_PUBLIC_KEYS_HEX") {
            assert!(step.contains("RTS_LIVE_COMPOSE_POLICY=pinned"));
        }
    }
    assert!(pinned[0].contains("id: production-pin"));
    assert!(
        pinned[0].contains("timeout-minutes:"),
        "continue-on-error does not cover the job timeout, so the step needs its own"
    );
    // The drift step loads the signed feed; no other step does.
    let feed_on: Vec<&String> = steps
        .iter()
        .filter(|step| step.contains("RTS_LIVE_POLICY_FEED"))
        .collect();
    assert_eq!(
        feed_on.len(),
        1,
        "only the production-pin step loads the feed"
    );
    assert!(feed_on[0].contains("id: production-pin"));
    assert!(feed_on[0].contains(r#"RTS_LIVE_POLICY_FEED: "on""#));
    // The blocking path is never continue-on-error, nor is the job.
    let blocking: Vec<&String> = steps
        .iter()
        .filter(|step| step.contains("RTS_LIVE_COMPOSE_POLICY=mr-config-only"))
        .collect();
    assert_eq!(blocking.len(), 1, "one step runs the blocking pass");
    assert!(!blocking[0].contains("continue-on-error"));
    let header = gate.split("\n      - ").next().unwrap();
    assert!(!header.contains("continue-on-error"));
    let warning = steps
        .iter()
        .find(|step| step.contains("::warning::"))
        .expect("a step warns about production pin drift");
    assert!(warning.contains("if: steps.production-pin.outcome == 'failure'"));

    // The GitHub Release supports partial platform success, so all platform
    // results together still cannot stand in for successful attestation.
    let publish = extract_job(&workflow, "publish");
    assert!(publish.contains("needs.release-attestation.result == 'success' &&"));
    // The MSIX and Flatpak jobs both contain a direct bucket publish step.
    for platform in ["windows-app", "linux-flatpak"] {
        let job = extract_job(&workflow, platform);
        assert!(job.contains("needs: [version, release-config, release-attestation]"));
    }

    // The appcast and manifest require the gated GitHub Release to exist.
    let updates = extract_job(&workflow, "publish-updates");
    assert!(updates.contains("needs.publish.result == 'success' &&"));
}

#[test]
fn ci_packages_and_validates_the_windows_app_feed_identity() {
    // The windows-app job moved from ci.yml to clients.yml on 2026-09-22
    // (client shells run on push to main and on client-path PRs, and are
    // not required checks); the packaging flags it pins are the same.
    let ci = read(".github/workflows/clients.yml");
    assert!(
        ci.contains("-p:TcPackaged=true"),
        "CI must opt into the packaged WinUI flavour; setting only \
         GenerateAppxPackageOnBuild cannot override WindowsPackageType=None"
    );
    assert!(
        ci.contains("-p:GenerateAppxPackageOnBuild=true"),
        "CI must build a real package (not just compile) so \
         Package.appxmanifest, MakePri and the visual assets are exercised \
         on every pull request"
    );
    assert!(
        ci.contains("Confirm exactly one package was produced"),
        "CI must assert exactly one .msix was produced, the same shape as \
         the release job's own check"
    );
    assert!(
        ci.contains("make-appinstaller.ps1"),
        "CI must exercise the feed generator against the real manifest \
         identity so a rename on either side fails on every PR, not just \
         at release time"
    );
    assert!(
        ci.contains("feed package name $($main.Name) does not match manifest identity"),
        "CI must assert the feed's MainPackage name matches \
         Package.appxmanifest's Identity/@Name"
    );

    let project = read("windows/src/TraceCommons.App/TraceCommons.App.csproj");
    assert_eq!(
        project.matches("<AppxManifest Include=").count(),
        1,
        "the WinUI project must register exactly one package manifest"
    );
    assert!(
        project.contains("../../packaging/Package.appxmanifest"),
        "the WinUI project must use the canonical packaging manifest"
    );
    // Owner decision 2026-11-19 (parity spec, "Windows floor"): support
    // Windows 10 22H2 and Windows 11, and raise the app's floor from
    // 10.0.17763.0 to 10.0.19041.0, the version its target framework names.
    // The zip and the MSIX now share one floor.
    assert!(
        project.contains("<TargetFramework>net8.0-windows10.0.19041.0</TargetFramework>"),
        "the WinUI project's target framework must stay on the 19041 SDK"
    );
    assert!(
        project.contains("<TargetPlatformMinVersion>10.0.19041.0</TargetPlatformMinVersion>"),
        "the app's floor must be 10.0.19041.0, matching its target framework"
    );
    assert!(
        !project.contains("10.0.17763.0"),
        "no part of the WinUI project may keep the old 10.0.17763.0 floor"
    );

    let manifest = read("windows/packaging/Package.appxmanifest");
    assert!(
        manifest
            .contains("<TargetDeviceFamily Name=\"Windows.Desktop\" MinVersion=\"10.0.19041.0\""),
        "the MSIX floor must equal the app project's TargetPlatformMinVersion"
    );
    assert!(
        manifest.contains("Name=\"Iqlusion.TraceCommons\""),
        "the canonical manifest must retain the established package identity"
    );
    assert!(
        manifest.contains("<rescap:Capability Name=\"packageManagement\" />"),
        "the packaged app needs packageManagement to apply updates on demand"
    );

    let release = read(".github/workflows/release-apps.yml");
    let job = extract_job(&release, "windows-app");
    for expected in [
        "-ManifestPath windows\\packaging\\Package.appxmanifest",
        "-p:TcPackaged=true",
        "Get-AppxPackage -Name Iqlusion.TraceCommons",
        "-AppId App",
        "-PackageName Iqlusion.TraceCommons",
    ] {
        assert!(
            job.contains(expected),
            "the Windows release job must consistently use the canonical MSIX identity: {expected}"
        );
    }
}

/// The release notes are on the public Release page. They open with the
/// app's name from core copy, and never with the commons' name or a former
/// app name (owner rule: neither is user-visible). They opened with
/// "Trace Commons contributor apps." until 2026-11-19.
#[test]
fn release_notes_open_with_the_app_name() {
    let workflow = read(".github/workflows/release-apps.yml");
    let publish_job = extract_job(&workflow, "publish");
    let expected = format!("NOTES=\"{}.\"", trace_commons_contributor::brand::APP_NAME);
    assert!(
        publish_job.contains(&expected),
        "the release notes must open with `{expected}`"
    );
    // Comments, URLs and backticked commands carry identifiers (bucket
    // names, the cask, file names), not words a reader is meant to read.
    let notes: String = publish_job
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter(|line| !line.contains("http") && !line.contains('`'))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in ["Trace Commons", "TraceCommons contributor", "Near.ai"]
        .into_iter()
        .chain(
            trace_commons_contributor::brand::FORMER_APP_NAMES
                .iter()
                .copied(),
        )
    {
        assert!(
            !notes.contains(forbidden),
            "the publish job's user-visible text must not say {forbidden}"
        );
    }
}

/// The `.appinstaller` feed writes `AutomaticBackgroundTask` in the 2017/2
/// namespace. From #281 until 2026-11-20 it wrote it in the 2021 namespace,
/// and Windows refused the whole feed: `Add-AppxPackage -AppInstallerFile`
/// failed with 0x8008020C, "Element '{.../2021}AutomaticBackgroundTask' is
/// unexpected ... Expecting: {.../2017/2}AutomaticBackgroundTask". The CI
/// check pinned the same mistake, so both are held here.
#[test]
fn appinstaller_feed_writes_the_background_task_in_the_2017_namespace() {
    let script = read("windows/scripts/make-appinstaller.ps1");
    let code = executable_text(&script);
    assert!(
        code.contains("$writer.WriteStartElement('AutomaticBackgroundTask', $ns2017)"),
        "make-appinstaller.ps1 must write AutomaticBackgroundTask in the 2017/2 namespace"
    );
    assert!(
        !code.contains("appinstaller/2021"),
        "make-appinstaller.ps1 writes nothing in the 2021 namespace; Windows \
         rejects AutomaticBackgroundTask there"
    );

    let ci = read(".github/workflows/clients.yml");
    assert!(
        ci.contains("/a:AppInstaller/a:UpdateSettings/a:AutomaticBackgroundTask"),
        "clients.yml must look for AutomaticBackgroundTask in the 2017/2 namespace"
    );
    assert!(
        !ci.contains("a:UpdateSettings/s4:AutomaticBackgroundTask"),
        "clients.yml must not require the 2021 namespace Windows rejects"
    );
}

/// `make-msix.ps1` must run under Windows PowerShell 5.1 as well as 7. It
/// used a three-argument `Join-Path`, which 5.1 rejects before building
/// anything, and the only thing that ran it was the release job, under pwsh.
/// clients.yml now runs it under both hosts; this keeps that step from
/// losing either one.
#[test]
fn make_msix_runs_under_both_powershell_hosts_in_ci() {
    let ci = read(".github/workflows/clients.yml");
    let step_at = ci
        .find("name: Build the MSIX with make-msix.ps1 under PowerShell 5.1 and 7")
        .expect("clients.yml must run make-msix.ps1 under both PowerShell hosts");
    let step = &ci[step_at..];
    let step = &step[..step.find("\n      - ").unwrap_or(step.len())];
    assert!(
        step.contains("@('powershell', 'pwsh')"),
        "the make-msix step must loop over Windows PowerShell 5.1 and PowerShell 7"
    );
    assert!(step.contains("windows/scripts/make-msix.ps1"));

    let script = read("windows/scripts/make-msix.ps1");
    assert!(
        !script.contains("Join-Path $PSScriptRoot '..' '..'"),
        "make-msix.ps1 must not use a three-argument Join-Path; 5.1 rejects it"
    );
}

/// A Windows checkout has CRLF line endings -- `core.autocrlf` defaults to
/// true there, and the box this was found on reported 1367 CRLF pairs in
/// `release-apps.yml` alone. That must not change what these tests read.
///
/// The bug this pins was silent and total. `extract_job` walked lines with
/// `str::lines()`, which strips a trailing `\r`, while advancing its byte
/// cursor by `line.len() + 1`. Under CRLF every line under-counted by one
/// byte, the drift accumulated down the file, and the job body was sliced
/// short -- so an assertion about a step near the END of a job failed
/// claiming the step was absent, which is indistinguishable from the step
/// genuinely having been deleted. It cost a Windows debugging session to
/// tell those two apart.
#[test]
fn workflow_parsing_survives_a_crlf_checkout() {
    let lf = read(".github/workflows/release-apps.yml");
    let crlf = lf.replace('\n', "\r\n");

    for job in ["windows-app", "macos", "version"] {
        let from_lf = extract_job(&lf, job);
        let from_crlf = extract_job(&crlf, job).replace("\r\n", "\n");
        assert_eq!(
            from_lf, from_crlf,
            "extract_job({job}) disagreed between an LF and a CRLF checkout"
        );
    }
}

/// The flatpak's vendored source set must name exactly the crates the GTK
/// lockfile does.
///
/// The flatpak build runs `cargo --offline build` against `cargo-sources.json`,
/// so a crate in the lockfile with no vendor entry fails there and only there.
/// That is a bad place to find out: the GTK crate is a separate workspace
/// excluded from the root one, nothing in normal CI builds it, and the failure
/// surfaces on an `app-v*` tag after the release has already started.
///
/// It has now happened twice for the same reason. A dependency lands in a crate
/// the shell depends on -- `near-ai-privacy-filter` picking up `futures`, then
/// `tiktoken-rs` -- the lockfile is regenerated, and the vendor set is not.
/// Regenerating one without the other is invisible until the tag.
///
/// Checked in both directions. A missing entry breaks the build; a stale one is
/// harmless but means the set was hand-edited against a lockfile that has since
/// moved, which is the state this test exists to catch early.
#[test]
fn the_flatpak_vendor_set_matches_the_gtk_lockfile() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lock =
        std::fs::read_to_string(root.join("crates/trace-commons-contributor-gtk/Cargo.lock"))
            .expect("GTK Cargo.lock is readable");
    let sources = std::fs::read_to_string(
        root.join("crates/trace-commons-contributor-gtk/flatpak/cargo-sources.json"),
    )
    .expect("cargo-sources.json is readable");

    // Only packages carrying a checksum come from a registry; path and git
    // dependencies (the workspace crates themselves) are not vendored.
    let mut wanted: Vec<String> = Vec::new();
    for block in lock.split("[[package]]") {
        let field = |key: &str| -> Option<String> {
            block.lines().find_map(|line| {
                line.strip_prefix(&format!("{key} = \""))
                    .and_then(|rest| rest.strip_suffix('"'))
                    .map(str::to_string)
            })
        };
        if field("checksum").is_some() {
            if let (Some(name), Some(version)) = (field("name"), field("version")) {
                wanted.push(format!("cargo/vendor/{name}-{version}"));
            }
        }
    }
    assert!(
        wanted.len() > 100,
        "parsed only {} locked packages; the lockfile format probably changed",
        wanted.len()
    );

    let parsed: serde_json::Value =
        serde_json::from_str(&sources).expect("cargo-sources.json is valid JSON");
    let have: Vec<String> = parsed
        .as_array()
        .expect("cargo-sources.json is an array")
        .iter()
        .filter(|entry| entry.get("type").and_then(|t| t.as_str()) == Some("archive"))
        .filter_map(|entry| {
            entry
                .get("dest")
                .and_then(|d| d.as_str())
                .map(str::to_string)
        })
        .collect();

    let missing: Vec<&String> = wanted.iter().filter(|w| !have.contains(w)).collect();
    let stale: Vec<&String> = have.iter().filter(|h| !wanted.contains(h)).collect();

    assert!(
        missing.is_empty(),
        "locked crates with no vendor entry -- the flatpak build will fail on these:\n  {}\n\
         Regenerate: see the comment above `cargo-sources.json` in \
         crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml",
        missing
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    assert!(
        stale.is_empty(),
        "vendor entries for crates no longer in the lockfile:\n  {}",
        stale
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n  ")
    );
}

/// Both deny jobs must check the union graph against the committed lockfile.
/// A named feature list drifts (it already did -- gcs-client, gcp-kms and
/// near-attestation-collateral ship in production and went unchecked).
/// `--locked` prevents metadata resolution from silently changing the
/// dependency versions being audited; it must accompany `--all-features`.
///
/// Every assertion runs against `executable_text`, so a comment describing
/// a step can neither satisfy nor defeat it, and each pinned value is
/// matched as a whole line rather than a substring.
#[test]
fn cargo_deny_jobs_pin_their_graphs_and_enforce_bans_and_audit() {
    let workflow = executable_text(&read(".github/workflows/cargo-deny.yml"));

    let has_line = |job: &str, want: &str| job.lines().any(|line| line.trim() == want);

    let all_features = extract_job(&workflow, "cargo-deny-all-features");
    assert!(
        all_features.contains("uses: EmbarkStudios/cargo-deny-action"),
        "cargo-deny-all-features must actually run cargo-deny-action -- \
         without this the job can be replaced by anything and every other \
         assertion here still passes"
    );
    assert!(
        has_line(all_features, "arguments: --all-features --locked"),
        "cargo-deny-all-features must check the locked union graph: a named \
         feature list has to track every deployable feature and did not"
    );
    assert!(
        has_line(all_features, "command-arguments: licenses bans sources"),
        "cargo-deny-all-features must run licences, bans and sources together, \
         loading the dependency graph once"
    );

    let advisories = extract_job(&workflow, "cargo-deny-advisories");
    assert!(
        advisories.contains("uses: EmbarkStudios/cargo-deny-action"),
        "cargo-deny-advisories must actually run cargo-deny-action"
    );
    assert!(
        has_line(advisories, "arguments: --all-features --locked"),
        "cargo-deny-advisories must check the locked union graph. On the default \
         graph it said nothing about the features production ships -- \
         cloudbuild.yaml builds ingest with gcs-client, gcp-kms and \
         near-ai-scorer -- and that gap hid an unsound use-after-free in a \
         direct dependency of trace-commons-gate-enclave"
    );
    assert!(
        has_line(advisories, "command-arguments: advisories"),
        "cargo-deny-advisories must run the advisories check"
    );

    let clients = extract_job(&workflow, "cargo-deny-clients");
    assert!(
        clients.contains("uses: EmbarkStudios/cargo-deny-action"),
        "cargo-deny-clients must run cargo-deny-action"
    );
    assert!(
        has_line(
            clients,
            "workspace: [crates/trace-commons-contributor-gtk, tauri-desktop]"
        ),
        "cargo-deny-clients must check both standalone client workspaces"
    );
    assert!(
        has_line(
            clients,
            r#"checks: ["licenses bans sources", "advisories"]"#
        ),
        "cargo-deny-clients must run licenses, bans, sources, and advisories"
    );

    let audit = extract_job(&workflow, "cargo-audit");
    for lockfile in [
        "- Cargo.lock",
        "- crates/trace-commons-contributor-gtk/Cargo.lock",
        "- tauri-desktop/Cargo.lock",
    ] {
        assert!(
            has_line(audit, lockfile),
            "cargo-audit matrix must cover {lockfile}"
        );
    }
    assert!(
        has_line(
            audit,
            r#"run: python3 scripts/ci/cargo-audit.py --file "$AUDIT_LOCKFILE""#
        ),
        "cargo-audit must run scripts/ci/cargo-audit.py via env binding"
    );

    let audit_script = read("scripts/ci/cargo-audit.py");
    assert!(
        audit_script.contains(r#"["cargo", "audit", "--deny", "warnings"]"#),
        "scripts/ci/cargo-audit.py must deny all cargo-audit warnings (unmaintained, unsound, yanked)"
    );
}

/// The Flatpak is built on the newest GNOME runtime Flathub supports, 51
/// (owner, 2026-11-18: "Newest supported"; 48 is end-of-life on Flathub
/// since 2026-03-24), and the release job installs exactly the runtime and
/// SDK branch the manifest names: a job that installs another branch fails
/// at `flatpak-builder` after the tag exists.
#[test]
fn flatpak_manifest_and_release_job_agree_on_gnome_51() {
    let manifest =
        read("crates/trace-commons-contributor-gtk/flatpak/ai.tracecommons.Contributor.yml");
    assert!(
        manifest
            .contains("\nruntime: org.gnome.Platform\nruntime-version: '51'\nsdk: org.gnome.Sdk\n"),
        "the manifest must build on org.gnome.Platform and org.gnome.Sdk 51"
    );
    let workflow = read(".github/workflows/release-apps.yml");
    assert!(
        workflow.contains("org.gnome.Platform//51 org.gnome.Sdk//51"),
        "the linux-flatpak job must install the runtime and SDK the manifest names"
    );
    for stale in [
        "org.gnome.Platform//46",
        "org.gnome.Sdk//46",
        "org.gnome.Platform//48",
        "org.gnome.Sdk//48",
    ] {
        assert!(
            !workflow.contains(stale),
            "release-apps.yml still names {stale}"
        );
    }
}

/// The Windows feed is `NearAIGateway.appinstaller`. It replaced
/// `TraceCommons.appinstaller` while no Windows installs existed, so the old
/// name is no longer generated or uploaded (the object last written at 1.0.13
/// stays in the bucket until someone removes it). The feed's AppInstaller@Uri
/// must be its own address: App Installer re-reads the feed from that Uri.
#[test]
fn windows_feed_is_published_as_near_ai_gateway_only() {
    const NEW_FEED: &str = "NearAIGateway.appinstaller";
    const OLD_FEED: &str = "TraceCommons.appinstaller";
    const FEED_BASE: &str = "https://storage.googleapis.com/tracecommons-flatpak/windows/";

    // The generator takes the feed's file name and derives its own Uri from
    // it, rather than carrying a literal name.
    let script = executable_text(&read("windows/scripts/make-appinstaller.ps1"));
    assert!(
        script.contains("[string]$FeedName"),
        "make-appinstaller.ps1 must take the feed's file name as -FeedName"
    );
    assert!(
        script.contains("$selfUri = \"$base/$FeedName\""),
        "make-appinstaller.ps1 must write AppInstaller@Uri from -FeedName, so \
         the generated feed names itself"
    );
    assert!(
        !script.contains(OLD_FEED) && !script.contains(NEW_FEED),
        "make-appinstaller.ps1 must not hard-code a feed name"
    );

    let workflow = read(".github/workflows/release-apps.yml");
    let job = extract_job(&workflow, "windows-app");
    let job_code = executable_text(job);

    // The feed is generated once, under the new name.
    let feed_step_start = job
        .find("Generate the appinstaller feed")
        .expect("the feed-generation step must exist");
    let feed_step_end = job[feed_step_start..]
        .find("- uses:")
        .map(|end| feed_step_start + end)
        .unwrap_or(job.len());
    let feed_step = executable_text(&job[feed_step_start..feed_step_end]);
    assert_eq!(
        feed_step.matches("make-appinstaller.ps1").count(),
        1,
        "the feed step must generate exactly one feed"
    );
    assert!(
        feed_step.contains(&format!("-FeedName {NEW_FEED}"))
            && feed_step.contains(&format!("-OutputPath dist\\{NEW_FEED}")),
        "the feed step must generate {NEW_FEED} to dist\\{NEW_FEED}"
    );

    // It is uploaded after the package, uncacheable, at its own name.
    let publish_step_start = job
        .rfind("name: Publish")
        .expect("the publish step must exist");
    let publish_step = &job[publish_step_start..];
    let pkg_upload_pos = publish_step
        .find("gs://$env:BUCKET/windows/$env:PKG_NAME")
        .expect("the publish step must upload the package");
    let upload =
        format!("gcloud storage cp \"dist\\{NEW_FEED}\" \"gs://$env:BUCKET/windows/{NEW_FEED}\"");
    let at = publish_step
        .find(&upload)
        .unwrap_or_else(|| panic!("the publish step must upload {NEW_FEED} to windows/{NEW_FEED}"));
    assert!(
        pkg_upload_pos < at,
        "{NEW_FEED} must be uploaded after the package it names"
    );
    let flags = publish_step[at + upload.len()..]
        .lines()
        .nth(1)
        .unwrap_or_default();
    assert!(
        flags.contains("--content-type=application/appinstaller")
            && flags.contains("--cache-control=\"no-cache, max-age=0\""),
        "{NEW_FEED} must be uploaded as application/appinstaller with \
         no-cache, max-age=0; got {flags:?}"
    );
    assert_eq!(
        publish_step.matches("gcloud storage cp").count(),
        4,
        "the publish step uploads the Gateway's package and feed and NEAR AI \
         Chat's package and feed, nothing else"
    );

    // The old name is neither generated nor uploaded, anywhere it runs.
    assert!(
        !job_code.contains(OLD_FEED),
        "the windows-app job must no longer generate or upload {OLD_FEED}"
    );

    // Everything a new install is pointed at names the new feed.
    let publish_job = extract_job(&workflow, "publish");
    assert!(
        publish_job.contains(&format!("{FEED_BASE}{NEW_FEED}")) && !publish_job.contains(OLD_FEED),
        "the release notes must point contributors at {NEW_FEED}"
    );
    // The installed app's feed addresses have one definition, AppRoles,
    // chosen by role. The Gateway's is NEW_FEED, and nothing else there
    // names it: Chat has a feed of its own.
    let roles = read("windows/src/TraceCommons.Interop/Shell/AppRole.cs");
    assert!(
        roles.contains(&format!(
            "GatewayFeed =\n        new(\"{FEED_BASE}{NEW_FEED}\")"
        )) && roles.matches(NEW_FEED).count() == 1
            && !roles.contains(OLD_FEED),
        "AppRoles.GatewayFeed must be the {NEW_FEED} address, and the only one"
    );
    let updater = read("windows/src/TraceCommons.App/AppUpdater.cs");
    assert!(
        updater.contains("AppRoles.FeedUriFor(")
            && !updater.contains(FEED_BASE)
            && !updater.contains(OLD_FEED),
        "AppUpdater must take its feed from AppRoles, not a literal of its own"
    );
    let site = read("community/public/app.js");
    assert!(
        site.contains(&format!("{FEED_BASE}{NEW_FEED}")) && !site.contains(OLD_FEED),
        "the community site's Windows install link must be {NEW_FEED}"
    );

    // CI generates the new feed and checks that its Uri is its own address.
    let ci = executable_text(&read(".github/workflows/clients.yml"));
    assert!(
        ci.contains(&format!("$name = '{NEW_FEED}'")) && ci.contains("-FeedName $name"),
        "clients.yml must generate {NEW_FEED} with make-appinstaller.ps1"
    );
    assert!(
        !ci.contains(OLD_FEED),
        "clients.yml must no longer generate {OLD_FEED}"
    );
    assert!(
        ci.contains("does not name itself"),
        "clients.yml must check that the feed's AppInstaller@Uri is its own address"
    );
}

/// NEAR AI Chat ships as its own MSIX in the same `windows-app` job as the
/// Gateway (spec 2026-12-17-windows-chat-app section 6): one compile, the
/// manifest derived from the Gateway's, the same stamp, pack, sign, install
/// and virtualization checks, its own feed, and the same upload settings.
/// Any Chat step failing fails the job, so nothing in it may be marked
/// `continue-on-error`.
#[test]
fn windows_release_ships_chat_msix() {
    const CHAT_FEED: &str = "NearAIChat.appinstaller";
    const FEED_BASE: &str = "https://storage.googleapis.com/tracecommons-flatpak/windows/";

    let workflow = read(".github/workflows/release-apps.yml");
    let job = executable_text(extract_job(&workflow, "windows-app"));

    for needle in [
        // Derived from the stamped Gateway manifest, then stamped itself.
        "windows\\scripts\\derive-chat-manifest.ps1",
        "-GatewayManifest windows\\packaging\\Package.appxmanifest",
        "-ManifestPath $chatManifest",
        // The same msbuild pack, pointed at Chat's manifest and its own
        // output directory, so the Gateway's exactly-one check still holds.
        "-p:TcAppxManifest=$chatManifest",
        "-p:AppxPackageDir=$chatDir",
        "NEAR-AI-Chat_$($env:QUAD)_x64.msix",
        // Signed by the same script in the same step as the Gateway.
        "-Metadata $env:TS_METADATA -Path @($env:PKG, $env:CHAT_PKG)",
        // Installed beside the Gateway and checked the same way.
        "Add-AppxPackage -Path $env:CHAT_PKG",
        "Get-AppxPackage -Name Iqlusion.NearAIChat",
        "foreach ($name in @('Iqlusion.TraceCommons', 'Iqlusion.NearAIChat'))",
        // Both packages are launched, one after the other, and must still be
        // running about 15 s later.
        "- name: Launch both packages",
        "Start-Process \"shell:AppsFolder\\$($pkg.PackageFamilyName)!App\"",
        "Start-Sleep -Seconds 15",
        "Stop-ProcessTree",
        // Chat's resource index is Chat's, not the Gateway's.
        "-Include *.pri, priconfig*",
        "& $makepri dump /if $pri /of $dump /o",
        "ResourceMap name=\"Iqlusion.NearAIChat\"",
        // Its own feed.
        "-PackageName Iqlusion.NearAIChat",
        "-FeedName NearAIChat.appinstaller",
        "-OutputPath dist\\NearAIChat.appinstaller",
        "-PackageFileName $env:CHAT_PKG_NAME",
    ] {
        assert!(
            job.contains(needle),
            "the windows-app job must ship the Chat MSIX: missing {needle}"
        );
    }
    let step_at = |name: &str| {
        job.find(&format!("- name: {name}"))
            .unwrap_or_else(|| panic!("the windows-app job must have the step {name}"))
    };
    assert!(
        step_at("Install it on the runner") < step_at("Launch both packages")
            && step_at("Launch both packages")
                < step_at("Confirm the state directory is not virtualized"),
        "both packages must be launched after they are installed and before the probes"
    );
    assert!(
        job.matches("stamp-package-identity.ps1").count() >= 2,
        "the Chat manifest must be stamped by stamp-package-identity.ps1 too"
    );
    assert!(
        !job.contains("continue-on-error"),
        "a Chat step failing must fail the job"
    );

    // Uploaded with the Gateway's cache settings: the version-named
    // package first and cached hard, then the feed, uncacheable.
    let pkg_upload = "gcloud storage cp \"dist\\$env:CHAT_PKG_NAME\" \"gs://$env:BUCKET/windows/$env:CHAT_PKG_NAME\"";
    let feed_upload =
        format!("gcloud storage cp \"dist\\{CHAT_FEED}\" \"gs://$env:BUCKET/windows/{CHAT_FEED}\"");
    let pkg_at = job
        .find(pkg_upload)
        .expect("the Chat MSIX must be uploaded under its own name");
    let feed_at = job
        .find(&feed_upload)
        .expect("Chat's feed must be uploaded under its own name");
    // One order: both packages, then both feeds, Chat before the Gateway.
    let gateway_pkg_at = job
        .find("gs://$env:BUCKET/windows/$env:PKG_NAME")
        .expect("the Gateway package must be uploaded");
    let gateway_feed_at = job
        .find("gs://$env:BUCKET/windows/NearAIGateway.appinstaller")
        .expect("the Gateway feed must be uploaded");
    assert!(
        pkg_at < gateway_pkg_at && gateway_pkg_at < feed_at && feed_at < gateway_feed_at,
        "uploads must run Chat package, Gateway package, Chat feed, Gateway feed"
    );
    let flags_after = |at: usize, len: usize| {
        job[at + len..]
            .lines()
            .nth(1)
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        flags_after(pkg_at, pkg_upload.len()).contains(
            "--content-type=application/msix --cache-control=\"public, max-age=31536000, immutable\""
        ),
        "the Chat MSIX must be uploaded with the Gateway package's settings"
    );
    assert!(
        flags_after(feed_at, feed_upload.len()).contains(
            "--content-type=application/appinstaller --cache-control=\"no-cache, max-age=0\""
        ),
        "Chat's feed must be uploaded with the Gateway feed's settings"
    );

    // The project takes the manifest as a property, so the Chat pack is the
    // same msbuild invocation with a different input.
    let project = read("windows/src/TraceCommons.App/TraceCommons.App.csproj");
    assert!(
        project.contains("<AppxManifest Include=\"$(TcAppxManifest)\">"),
        "the WinUI project must take its package manifest from TcAppxManifest"
    );

    // The release notes link Chat's feed beside the Gateway's.
    let publish_job = extract_job(&workflow, "publish");
    let gateway = publish_job
        .find(&format!("{FEED_BASE}NearAIGateway.appinstaller"))
        .expect("the notes must link the Gateway's feed");
    let chat = publish_job
        .find(&format!("{FEED_BASE}{CHAT_FEED}"))
        .expect("the notes must link Chat's feed");
    assert!(
        chat > gateway,
        "Chat's feed must be linked in the Windows app paragraph, after the Gateway's"
    );
}

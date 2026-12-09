use super::*;
use chrono::{Duration, TimeZone};

#[test]
fn skills_is_live_default_off_and_remotely_supported_in_nonproduction() {
    let registry = registry().unwrap();
    let definition = &registry.flags["insights_skills"];
    assert!(!definition.default);
    assert_eq!(definition.class, FlagClass::Product);
    assert_eq!(definition.timing, Timing::Live);
    for env in [Environment::Staging, Environment::Testing] {
        // The shipped profile validates, which needs a pinned signing key.
        let shipped = profile_for_environment(env).unwrap();
        registry.validate(&shipped).unwrap();
        assert!(shipped.remote_enable.contains("insights_skills"));
        // Run it with the test key, which signs the fixture manifests.
        let profile = super::test_signing::pin(shipped);
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::open(registry.clone(), profile.clone(), dir.path(), now()).unwrap();
        assert!(!runtime.snapshot().is_enabled("insights_skills"));
        assert!(!runtime.is_enabled("insights_skills"));
        assert!(!runtime.is_enabled("unknown-flag"));
        let manifest = |revision, enabled| {
            sign(
                &serde_json::to_vec(&serde_json::json!({
                    "schema_version":1,"environment":env,"revision":revision,
                    "issued_at":now(),"expires_at":now()+Duration::hours(1),
                    "flags":{"insights_skills":enabled}
                }))
                .unwrap(),
            )
        };
        runtime.accept(&manifest(1, true), now()).unwrap();
        assert!(runtime.snapshot().is_enabled("insights_skills"));
        assert!(runtime.is_enabled("insights_skills"));
        runtime.accept(&manifest(2, false), now()).unwrap();
        assert!(!runtime.snapshot().is_enabled("insights_skills"));
        assert!(!runtime.is_enabled("insights_skills"));
        assert!(!runtime.is_enabled("unknown-flag"));
        let mut unsupported = profile;
        unsupported.capabilities.clear();
        // Its own state directory: the rollback watermark is per environment,
        // so revision 1 here would be refused after revision 2 above.
        let blocked_dir = tempfile::tempdir().unwrap();
        let blocked =
            Runtime::open(registry.clone(), unsupported, blocked_dir.path(), now()).unwrap();
        blocked.accept(&manifest(1, true), now()).unwrap();
        assert!(!blocked.snapshot().is_enabled("insights_skills"));
        assert!(blocked.snapshot().flags["insights_skills"].capability_blocked);
    }
}
#[test]
fn production_blocks_skills_overrides() {
    let flags = ["insights_skills"];
    let registry = registry().unwrap();
    let profile =
        super::test_signing::pin(profile_for_environment(Environment::Production).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let enables: BTreeMap<_, _> = flags.into_iter().map(|id| (id.to_owned(), true)).collect();
    let local =
        local::LocalOverrides::new(dir.path(), &profile.digest().unwrap(), profile.environment);
    local.save(&enables).unwrap();
    let environment = serde_json::to_string(&enables).unwrap();
    let runtime = Runtime::open_with_environment(
        registry,
        profile,
        dir.path(),
        now(),
        Some(&environment),
        true,
    )
    .unwrap();
    let initial = runtime.snapshot();
    assert!(runtime.local_overrides_unreadable());
    assert_eq!(
        initial.environment_variable_error.as_deref(),
        Some("feature-environment-override-unavailable")
    );
    let manifest = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "environment": "production",
        "revision": 1,
        "issued_at": now(),
        "expires_at": now() + Duration::hours(1),
        "flags": enables,
    }))
    .unwrap();
    runtime.accept(&sign(&manifest), now()).unwrap();
    let remote = runtime.snapshot();
    assert_eq!(remote.source, "remote");
    for id in flags {
        assert!(!initial.is_enabled(id), "{id}");
        assert!(!initial.local_override_allowed[id], "{id}");
        assert!(
            runtime.set_local_override(id, Some(true), now()).is_err(),
            "{id}"
        );
        assert!(!remote.is_enabled(id), "{id}");
        assert!(remote.flags[id].capability_blocked, "{id}");
    }
}

pub(super) fn now() -> DateTime<Utc> {
    Utc.timestamp_opt(1_800_000_000, 0).unwrap()
}
pub(super) fn fixtures() -> (Registry, Profile) {
    let registry=serde_json::from_value(serde_json::json!({"schema_version":1,"registry_version":1,"flags":{"live":{"description":"Test","owner":"tests","class":"product","default":false,"required_capabilities":["v1"],"timing":"live"},"restart":{"description":"Test","owner":"tests","class":"product","default":false,"required_capabilities":[],"timing":"next_start"},"blocked":{"description":"Test","owner":"tests","class":"product","default":false,"required_capabilities":["v2"],"timing":"live"}}})).unwrap();
    let profile=serde_json::from_value(serde_json::json!({"schema_version":1,"registry_version":1,"environment":"staging","capabilities":["v1"],"remote_enable":["live","restart","blocked"],"signing_keys":[]})).unwrap();
    (registry, super::test_signing::pin(profile))
}
pub(super) fn sign(payload: &[u8]) -> Vec<u8> {
    super::test_signing::sign(payload)
}
pub(super) fn doc_until(revision: u64, on: bool, expires_at: DateTime<Utc>) -> Vec<u8> {
    sign(&serde_json::to_vec(&serde_json::json!({"schema_version":1,"environment":"staging","revision":revision,"issued_at":now(),"expires_at":expires_at,"flags":{"live":on,"restart":on,"blocked":on}})).unwrap())
}
pub(super) fn doc(revision: u64, on: bool) -> Vec<u8> {
    doc_until(revision, on, now() + Duration::hours(1))
}
#[test]
fn cache_preserves_revision_across_expiry_and_restart() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(10, true), now()).unwrap();
    assert!(rt.accept(&doc(9, false), now()).is_err());
    assert!(rt.accept(&doc(10, false), now()).is_err());
    assert!(rt.accept(&doc(10, true), now()).is_ok());
    let rt = Runtime::open(r, p, temp.path(), now() + Duration::hours(2)).unwrap();
    assert!(!rt.snapshot().flags["live"].enabled);
    assert!(rt.accept(&doc(9, false), now()).is_err());
    assert!(rt.accept(&doc(11, false), now()).is_ok());
}
#[test]
fn live_expiry_and_restart_latching() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(1, true), now()).unwrap();
    let s = rt.snapshot();
    assert!(s.flags["live"].enabled);
    assert!(!s.flags["restart"].enabled);
    assert!(s.flags["restart"].pending);
    assert!(!s.flags["blocked"].enabled);
    let rt = Runtime::open(r, p, temp.path(), now() + Duration::seconds(1)).unwrap();
    assert!(rt.snapshot().flags["restart"].enabled);
    rt.tick(now() + Duration::hours(2));
    assert!(!rt.snapshot().flags["live"].enabled);
    assert!(rt.snapshot().flags["restart"].enabled);
    assert!(!rt.snapshot().flags["restart"].pending);
    rt.tick(now());
    assert!(
        !rt.snapshot().flags["live"].enabled,
        "backwards clock must not resurrect expired enable"
    );
}
#[test]
fn invalid_response_preserves_cache_and_failed_write_preserves_state() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(1, true), now()).unwrap();
    assert!(rt.accept(b"{}", now()).is_err());
    assert!(rt.snapshot().flags["live"].enabled);
    let cached = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    assert!(cached.snapshot().flags["live"].enabled);
    let file = temp.path().join("file");
    std::fs::write(&file, b"x").unwrap();
    let rt = Runtime::open(r, p, &file, now()).unwrap();
    assert!(rt.accept(&doc(1, true), now()).is_err());
    assert!(!rt.snapshot().flags["live"].enabled);
}
#[test]
fn cache_is_profile_scoped_and_profile_selection_is_channel_bound() {
    assert!(select_environment(Some("testing"), "production").is_err());
    assert!(select_environment(Some("bogus"), "staging").is_err());
    assert_eq!(
        select_environment(Some("testing"), "staging").unwrap(),
        Environment::Testing
    );
    assert_eq!(
        select_environment(None, "production").unwrap(),
        Environment::Production
    );
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(1, true), now()).unwrap();
    let mut other = p;
    other.capabilities.insert("different-build".into());
    let rt = Runtime::open(r, other, temp.path(), now()).unwrap();
    assert!(!rt.snapshot().flags["live"].enabled);
}

#[test]
fn desktop_ships_disabled_in_each_capable_environment() {
    let registry = registry().unwrap();
    let definition = &registry.flags["claude_desktop_private_ai"];
    assert!(!definition.default);
    assert_eq!(definition.class, FlagClass::Product);
    assert_eq!(definition.timing, Timing::Live);
    assert!(
        definition
            .required_capabilities
            .contains("claude_desktop_private_ai_v1")
    );
    for environment in [
        Environment::Production,
        Environment::Staging,
        Environment::Testing,
    ] {
        let profile = profile_for_environment(environment).unwrap();
        registry.validate(&profile).unwrap();
        assert!(
            profile
                .capabilities
                .contains("claude_desktop_private_ai_v1")
        );
        assert!(profile.remote_enable.contains("claude_desktop_private_ai"));
        let decisions = evaluate(&registry, &profile, None, Utc::now());
        assert!(!decisions["claude_desktop_private_ai"].enabled);
        let pinned = super::test_signing::pin(profile);
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::open(registry.clone(), pinned, dir.path(), now()).unwrap();
        assert!(!runtime.snapshot().is_enabled("claude_desktop_private_ai"));
        let manifest = sign(
            &serde_json::to_vec(&serde_json::json!({
                "schema_version": 1,
                "environment": environment,
                "revision": 1,
                "issued_at": now(),
                "expires_at": now() + Duration::hours(1),
                "flags": {"claude_desktop_private_ai": true}
            }))
            .unwrap(),
        );
        runtime.accept(&manifest, now()).unwrap();
        assert!(runtime.snapshot().is_enabled("claude_desktop_private_ai"));
    }
}

/// The rollback watermark is environment-scoped: a release that changes the
/// build profile drops cached enables, but never the highest revision seen.
#[test]
fn rollback_watermark_survives_a_profile_change() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(10, true), now()).unwrap();
    let mut other = p;
    other.capabilities.insert("different-build".into());
    let rt = Runtime::open(r, other, temp.path(), now()).unwrap();
    assert!(
        !rt.snapshot().flags["live"].enabled,
        "enables stay profile-scoped"
    );
    assert!(
        rt.accept(&doc(9, true), now()).is_err(),
        "an older revision is refused"
    );
    assert!(
        rt.accept(&doc(10, false), now()).is_err(),
        "the same revision with other content is refused"
    );
    rt.accept(&doc(10, true), now()).unwrap();
    assert!(rt.snapshot().flags["live"].enabled);
    rt.accept(&doc(11, false), now()).unwrap();
}
#[test]
fn caches_for_other_profiles_are_removed() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r.clone(), p.clone(), temp.path(), now()).unwrap();
    rt.accept(&doc(1, true), now()).unwrap();
    let stale = temp
        .path()
        .join(format!("feature-flags-{}.json", p.digest().unwrap()));
    assert!(stale.exists());
    let unrelated = temp.path().join("feature-flags-notes.json");
    std::fs::write(&unrelated, b"keep").unwrap();
    let mut other = p;
    other.capabilities.insert("different-build".into());
    let _rt = Runtime::open(r, other, temp.path(), now()).unwrap();
    assert!(!stale.exists(), "the old profile's cache was left behind");
    assert!(unrelated.exists(), "only profile caches are removed");
}
#[test]
fn unsigned_or_foreign_signed_manifests_are_refused() {
    let temp = tempfile::tempdir().unwrap();
    let (r, p) = fixtures();
    let rt = Runtime::open(r, p, temp.path(), now()).unwrap();
    let payload = serde_json::to_vec(&serde_json::json!({"schema_version":1,"environment":"staging","revision":1,"issued_at":now(),"expires_at":now()+Duration::hours(1),"flags":{"live":true}})).unwrap();
    assert!(rt.accept(&payload, now()).is_err());
    let foreign = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    let forged = assemble_signed_manifest(
        String::from_utf8(payload.clone()).unwrap(),
        vec![ManifestSignature {
            key_id: {
                use ring::signature::KeyPair as _;
                key_id_for(&foreign.public_key().as_ref().try_into().unwrap())
            },
            signature: hex::encode(foreign.sign(&signing_input(&payload)).as_ref()),
        }],
    );
    assert!(rt.accept(&forged, now()).is_err());
    assert!(!rt.snapshot().flags["live"].enabled);
    rt.accept(&sign(&payload), now()).unwrap();
    assert!(rt.snapshot().flags["live"].enabled);
}

/// Chat, the NEAR AI launcher and the proof seal ship on in every build
/// from registry 10 (owner, 2026-12-09): default true, every profile carries
/// the capability, and none is a remote switch (the validator refuses a
/// default-true flag in `remote_enable`, since a failed fetch must fail
/// closed).
#[test]
fn chat_suite_and_proof_seal_are_on_by_default_everywhere() {
    let reg = registry().expect("registry parses");
    for (id, timing, cap) in [
        (
            "chat_main_experience",
            Timing::NextStart,
            "chat_main_experience_v1",
        ),
        (
            "near_ai_apps_suite",
            Timing::NextStart,
            "near_ai_apps_suite_v1",
        ),
        ("chat_proof_seal", Timing::Live, "chat_proof_seal_v1"),
    ] {
        let def = reg.flags.get(id).unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(def.class, FlagClass::Product);
        assert!(def.default, "{id} must default true");
        assert_eq!(def.timing, timing);
        assert_eq!(
            def.required_capabilities,
            std::collections::BTreeSet::from([cap.to_string()])
        );
        for env in [
            Environment::Production,
            Environment::Staging,
            Environment::Testing,
        ] {
            let profile = profile_for_environment(env).expect("profile");
            assert!(profile.capabilities.contains(cap), "{cap} in {env:?}");
            assert!(
                !profile.remote_enable.contains(id),
                "{id} remote in {env:?}"
            );
        }
        assert!(build_profile_has_capability(cap), "{cap} in this build");
    }
    assert!(!build_profile_has_capability("nonexistent_capability_v1"));
}

/// What a fresh 1.0.36 install actually gets: the runtime over the embedded
/// profile, with no manifest, no cache and no local choice, decides Chat, the
/// NEAR AI launcher and the proof seal on (2026-12-09 review: profile data
/// alone said so while `evaluate` still blocked all three).
#[test]
fn a_fresh_install_has_chat_the_launcher_and_the_proof_seal_on() {
    let (_dir, store) = crate::config::tests_support::temp_store();
    let snapshot = Runtime::for_store(&store).unwrap().snapshot();
    for id in [
        "chat_main_experience",
        "near_ai_apps_suite",
        "chat_proof_seal",
    ] {
        assert!(snapshot.flags[id].enabled, "{id} on with no manifest");
    }
}

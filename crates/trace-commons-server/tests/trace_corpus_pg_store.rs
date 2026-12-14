// Copyright (C) 2026 K&Z Partners LLC
// SPDX-License-Identifier: AGPL-3.0-or-later

#[path = "support/role_ddl_lock.rs"]
mod role_ddl_lock;

use std::collections::BTreeMap;

use chrono::{SubsecRound, Utc};
use role_ddl_lock::with_role_ddl_lock;
use secrecy::SecretString;
use trace_commons_server::config::{DatabaseConfig, SslMode};
use trace_commons_server::db::{
    Database, InstanceEnrollmentOutcome, InstanceUserProvision, PUBLIC_RUN_PROVENANCE_CYCLE,
    PUBLIC_RUN_VERSION_CONFLICT, PublicRunWrite, postgres::PgBackend,
};
use trace_commons_server::error::DatabaseError;
use trace_commons_server::trace_corpus_storage::{
    TraceAuditAction, TraceAuditEventWrite, TraceAuditSafeMetadata,
    TraceBenchmarkRegistryOutboxItemWrite, TraceBenchmarkRegistryOutboxOperation,
    TraceBenchmarkRegistryOutboxStatus, TraceCorpusStatus, TraceCorpusStore,
    TraceCreditAccountSettlementLineItem, TraceCreditEventType, TraceCreditEventWrite,
    TraceCreditHoldReason, TraceCreditHoldWrite, TraceCreditSettlementBatchStatus,
    TraceCreditSettlementBatchWrite, TraceCreditSettlementNearStatus, TraceCreditSettlementState,
    TraceDerivedRecordWrite, TraceDerivedStatus, TraceExportAccessGrantStatus,
    TraceExportAccessGrantWrite, TraceExportJobStatus, TraceExportJobStatusUpdate,
    TraceExportJobWrite, TraceExportManifestItemWrite, TraceExportManifestMirrorWrite,
    TraceExportManifestWrite, TraceGateChunkVectorEntryRow, TraceGateDecisionRow,
    TraceNearCreditOutboxItemWrite, TraceObjectArtifactKind, TraceObjectRefWrite,
    TraceRankingCalibrationDatasetStatus, TraceRankingCalibrationDatasetStatusUpdate,
    TraceRankingCalibrationDatasetWrite, TraceRankingCalibrationRunWrite, TraceRankingFeatureWrite,
    TraceRankingLabelOutcome, TraceRankingLabelSource, TraceRankingLabelWrite,
    TraceRankingModelStatus, TraceRankingModelVersionWrite, TraceRankingPredictionWrite,
    TraceRankingPreferenceLabelWrite, TraceRankingUtilityCategory, TraceRankingWorkerRunKind,
    TraceRankingWorkerRunStatus, TraceRankingWorkerRunWrite, TraceRetentionJobItemAction,
    TraceRetentionJobItemStatus, TraceRetentionJobItemWrite, TraceRetentionJobStatus,
    TraceRetentionJobWrite, TraceRevocationPropagationAction, TraceRevocationPropagationItemStatus,
    TraceRevocationPropagationItemWrite, TraceRevocationPropagationTarget,
    TraceRevocationPropagationTargetKind, TraceSubmissionWrite, TraceTenantAccessGrantRole,
    TraceTenantAccessGrantStatus, TraceTenantAccessGrantWrite, TraceTenantPolicyWrite,
    TraceTombstoneWrite, TraceUtilityAttestationWrite, TraceVectorEntrySourceProjection,
    TraceVectorEntryStatus, TraceVectorEntryWrite, TraceWorkerKind,
};
use uuid::Uuid;

use trace_commons_protocol::public_run::{PublicRunEvidenceDraft, PublicRunReusePermission};

#[path = "trace_corpus_pg_store/public_run_tests.rs"]
mod public_run_tests;

const TEST_NEAR_TX_HASH: &str = "11111111111111111111111111111111111111111111";

fn postgres_test_config() -> Option<DatabaseConfig> {
    let url = std::env::var("TRACE_COMMONS_PG_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .ok()?;

    Some(DatabaseConfig {
        url: SecretString::from(url),
        pool_size: 4,
        ssl_mode: SslMode::Prefer,
        login_resolver_url:
            trace_commons_server::config::DatabaseConfig::login_resolver_url_from_env(),
        gate_driver_url: trace_commons_server::config::DatabaseConfig::gate_driver_url_from_env(),
        pii_backstop_driver_url:
            trace_commons_server::config::DatabaseConfig::pii_backstop_driver_url_from_env(),
        invite_registry_url: None,
    })
}

async fn postgres_backend() -> Option<PgBackend> {
    let Some(config) = postgres_test_config() else {
        eprintln!("skipping: TRACE_COMMONS_PG_TEST_DATABASE_URL or DATABASE_URL not configured");
        return None;
    };

    match PgBackend::new(&config).await {
        Ok(backend) => Some(backend),
        Err(e) => {
            eprintln!("skipping: database unavailable ({e})");
            None
        }
    }
}

/// The operator-provisioned role the gate-driver pool runs as.
const GATE_DRIVER_ROLE: &str = "trace_gate_driver";

/// A backend whose gate-driver pool is the REAL narrow `trace_gate_driver`
/// role, provisioned here rather than named by an environment variable.
///
/// Pointing `TRACE_COMMONS_GATE_DRIVER_DATABASE_URL` at the suite's own URL
/// does make these tests pass, which is what #751 could not decide between: it
/// is not a defect in how `list_dedup_signals` resolves its pool -- the pool
/// configures fine. It is worse than that. The suite's URL is the migration
/// owner, the container superuser in CI, and a superuser satisfies every
/// column privilege there is, so the tests would pass while the V45/V47/V48
/// column-level grants they exist to check went unexercised. Measured, with
/// `SELECT (dedup_signal_version)` revoked: as `trace_gate_driver` the
/// enumeration fails with `permission denied for table trace_gate_decisions`;
/// through a superuser gate-driver pool the same revoked grant passes in
/// 0.14s. One of the three callers says so in its own doc comment already --
/// "a superuser connection would authorize the read for the wrong reason and
/// hide a policy regression" -- and then skipped instead.
///
/// So this does not read that environment variable at all. It builds the
/// gate-driver URL from the suite's own, rewriting only the username, the way
/// `account_onboarding_pg` does for `trace_login_resolver`. V36 creates the
/// role NOLOGIN, so it needs LOGIN granted before anything can connect as it.
/// Every step panics; there is nothing here a run may quietly decline to do.
async fn gate_driver_backend() -> Option<PgBackend> {
    let config = postgres_test_config()?;

    let admin = match PgBackend::new(&config).await {
        Ok(backend) => backend,
        Err(e) => {
            eprintln!("skipping: database unavailable ({e})");
            return None;
        }
    };
    admin
        .run_migrations()
        .await
        .expect("run migrations before provisioning the gate-driver role");
    grant_gate_driver_login(&admin)
        .await
        .unwrap_or_else(|e| panic!("grant LOGIN to {GATE_DRIVER_ROLE}: {e}"));

    let mut gate_driver_url =
        reqwest::Url::parse(config.url()).expect("parse the test database URL");
    gate_driver_url
        .set_username(GATE_DRIVER_ROLE)
        .unwrap_or_else(|()| panic!("rewrite the test database URL username"));
    let gate_driver_url = gate_driver_url.to_string();

    assert_gate_driver_pool_is_the_narrow_role(&gate_driver_url).await;

    let backend = PgBackend::new(&DatabaseConfig {
        gate_driver_url: Some(SecretString::from(gate_driver_url)),
        ..config
    })
    .await
    .expect("build a backend with the gate-driver pool configured");
    Some(backend)
}

/// Grant LOGIN to the gate-driver role.
///
/// Every test that needs the narrow pool calls this, and libtest runs them in
/// parallel against one database. `ALTER ROLE` rewrites the role's
/// `pg_authid` row even when LOGIN is already set, so two in flight update the
/// same catalog tuple and PostgreSQL raises `XX000 tuple concurrently
/// updated` -- surfacing as a bare `db error` in whichever test lost, on PRs
/// that touch nothing here.
///
/// The fix is the one the PostgreSQL suites share for role DDL,
/// `with_role_ddl_lock` (`support/role_ddl_lock.rs`): a transaction-scoped
/// advisory lock taken as the first statement of the same `batch_execute`,
/// released when the batch commits.
async fn grant_gate_driver_login(admin: &PgBackend) -> Result<(), String> {
    admin
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .map_err(|e| format!("get a connection: {e}"))?
        .batch_execute(&with_role_ddl_lock(&format!(
            "ALTER ROLE {GATE_DRIVER_ROLE} LOGIN;"
        )))
        .await
        .map_err(|e| format!("{e:?}"))
}

/// Concurrent callers of `grant_gate_driver_login` must all succeed.
///
/// Reproduces the race directly rather than waiting for the suite's natural
/// parallelism to hit it: sixteen grants against the same role at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gate_driver_login_grant_survives_concurrent_callers() {
    let Some(config) = postgres_test_config() else {
        return;
    };
    let admin = PgBackend::new(&config)
        .await
        .expect("connect to the test database");
    admin
        .run_migrations()
        .await
        .expect("run migrations before provisioning the gate-driver role");
    let admin = std::sync::Arc::new(admin);
    for round in 0..8 {
        let calls: Vec<_> = (0..16)
            .map(|_| {
                let admin = std::sync::Arc::clone(&admin);
                tokio::spawn(async move { grant_gate_driver_login(&admin).await })
            })
            .collect();
        for (i, call) in calls.into_iter().enumerate() {
            call.await
                .expect("grant task panicked")
                .unwrap_or_else(|e| panic!("round {round}, caller {i}: {e}"));
        }
    }
}

/// Refuse a gate-driver pool that is not the narrow role.
///
/// The failure this guards is not a skip, it is a vacuous pass: a superuser or
/// a table-wide grant satisfies these queries without consulting one
/// column-level privilege or one policy, so the tests stay green while the
/// grants rot. The third assertion is the sharp one -- `trace_gate_driver`
/// deliberately holds NO table-wide SELECT on `trace_gate_decisions`, only the
/// per-column grants V45/V47/V48 issue, and it is exactly that narrowness
/// which makes a missing `GRANT SELECT (dedup_signal_version)` a permission
/// error rather than nothing at all.
async fn assert_gate_driver_pool_is_the_narrow_role(gate_driver_url: &str) {
    let (client, connection) = tokio_postgres::connect(gate_driver_url, tokio_postgres::NoTls)
        .await
        .unwrap_or_else(|e| panic!("connect to the gate-driver pool as {GATE_DRIVER_ROLE}: {e}"));
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let row = client
        .query_one(
            "SELECT
                current_user::text AS role_name,
                COALESCE((
                    SELECT rolsuper OR rolbypassrls
                    FROM pg_roles WHERE rolname = current_user
                ), false) AS privileged,
                has_table_privilege('trace_gate_decisions', 'SELECT') AS whole_table_select,
                has_column_privilege(
                    'trace_gate_decisions', 'dedup_signal_version', 'SELECT'
                ) AS dedup_column_select",
            &[],
        )
        .await
        .expect("inspect the gate-driver role");

    assert_eq!(
        row.get::<_, String>("role_name"),
        GATE_DRIVER_ROLE,
        "the gate-driver pool must connect as {GATE_DRIVER_ROLE}"
    );
    assert!(
        !row.get::<_, bool>("privileged"),
        "the gate-driver pool is a superuser or BYPASSRLS role; it would satisfy every \
         column privilege and every policy, and these tests would pass against no grants \
         at all. See #751."
    );
    assert!(
        !row.get::<_, bool>("whole_table_select"),
        "{GATE_DRIVER_ROLE} holds table-wide SELECT on trace_gate_decisions; the \
         column-level grants V45/V47/V48 issue would then gate nothing. See #751."
    );
    assert!(
        row.get::<_, bool>("dedup_column_select"),
        "{GATE_DRIVER_ROLE} is missing GRANT SELECT (dedup_signal_version) on \
         trace_gate_decisions, which V57 issues"
    );
}

fn sample_submission(tenant_id: &str, submission_id: Uuid) -> TraceSubmissionWrite {
    let mut redaction_counts = BTreeMap::new();
    redaction_counts.insert("secret".to_string(), 2);
    redaction_counts.insert("private_email".to_string(), 1);

    TraceSubmissionWrite {
        tenant_id: tenant_id.to_string(),
        submission_id,
        trace_id: Uuid::new_v4(),
        auth_principal_ref: "principal:test-user".to_string(),
        contributor_pseudonym: Some("contributor:test".to_string()),
        submitted_tenant_scope_ref: Some(tenant_id.to_string()),
        schema_version: "ironclaw.trace_contribution.v1".to_string(),
        consent_policy_version: "2026-04-24".to_string(),
        consent_scopes: vec!["training_allowed".to_string()],
        allowed_uses: vec!["debugging".to_string(), "training".to_string()],
        retention_policy_id: "standard".to_string(),
        status: TraceCorpusStatus::Accepted,
        privacy_risk: "low".to_string(),
        redaction_pipeline_version: "deterministic-v1".to_string(),
        redaction_counts,
        redaction_hash: "sha256:redaction".to_string(),
        canonical_summary_hash: Some("sha256:canonical".to_string()),
        submission_score: Some(0.82),
        credit_points_pending: Some(1.0),
        credit_points_final: None,
        expires_at: None,
        residual_risk_basis: None,
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ExportMirrorCounts {
    manifests: i64,
    object_refs: i64,
    items: i64,
}

async fn export_mirror_counts(
    backend: &PgBackend,
    tenant_id: &str,
    export_manifest_id: Uuid,
) -> ExportMirrorCounts {
    let row = tenant_query_one(
        backend,
        tenant_id,
        "SELECT
                (SELECT COUNT(*) FROM trace_export_manifests
                 WHERE tenant_id = $1 AND export_manifest_id = $2) AS manifests,
                (SELECT COUNT(*) FROM trace_object_refs
                 WHERE tenant_id = $1 AND created_by_job_id = $2) AS object_refs,
                (SELECT COUNT(*) FROM trace_export_manifest_items
                 WHERE tenant_id = $1 AND export_manifest_id = $2) AS items",
        &[&tenant_id, &export_manifest_id],
    )
    .await;

    ExportMirrorCounts {
        manifests: row.get("manifests"),
        object_refs: row.get("object_refs"),
        items: row.get("items"),
    }
}

async fn cleanup_tenant(backend: &PgBackend, tenant_id: &str) {
    let mut client = backend
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .expect("get cleanup connection");
    let tx = client
        .transaction()
        .await
        .expect("start cleanup transaction");
    tx.execute(
        "SELECT set_config('trace_commons.trace_tenant_id', $1, true)",
        &[&tenant_id],
    )
    .await
    .expect("set cleanup tenant context");
    // `trace_audit_events` has no FK to `trace_tenants`, so deleting the tenant
    // does NOT cascade-clear its mirrored audit chain. Left behind, the surviving
    // chain head makes the next test's first append look like a stale-predecessor
    // write and the store correctly refuses it. Clear the chain first.
    let _ = tx
        .execute(
            "DELETE FROM trace_audit_events WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await;
    let _ = tx
        .execute(
            "DELETE FROM trace_tenants WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await;
    tx.commit().await.expect("commit cleanup transaction");
}

fn derived_record_fixture() -> TraceDerivedRecordWrite {
    TraceDerivedRecordWrite {
        tenant_id: Default::default(),
        derived_id: Default::default(),
        submission_id: Default::default(),
        trace_id: Default::default(),
        status: TraceDerivedStatus::Current,
        worker_kind: TraceWorkerKind::Summary,
        worker_version: "summary-worker-v1".to_string(),
        input_object_ref: None,
        input_hash: "sha256:input".to_string(),
        output_object_ref: None,
        canonical_summary: Some("Tenant alpha summary.".to_string()),
        canonical_summary_hash: Some("sha256:alpha-summary".to_string()),
        summary_model: "summary-model-v1".to_string(),
        task_success: Some("success".to_string()),
        privacy_risk: Some("low".to_string()),
        event_count: Some(2),
        tool_sequence: vec!["memory_search".to_string()],
        tool_categories: vec!["memory".to_string()],
        coverage_tags: vec!["tool:memory_search".to_string()],
        duplicate_score: Some(0.1),
        novelty_score: Some(0.4),
        cluster_id: Some("cluster:alpha".to_string()),
    }
}

async fn tenant_query_one(
    backend: &PgBackend,
    tenant_id: &str,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> tokio_postgres::Row {
    let mut client = backend
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .expect("readback connection");
    let tx = client.transaction().await.expect("readback transaction");
    tx.execute(
        "SELECT set_config('trace_commons.trace_tenant_id', $1, true)",
        &[&tenant_id],
    )
    .await
    .expect("set readback tenant context");
    let row = tx
        .query_one(sql, params)
        .await
        .expect("read back tenant row");
    tx.commit().await.expect("commit readback transaction");
    row
}

/// The hourly-ceiling window read: scoped to the tenant or to a principal
/// set, limited to rows after `since`, counted no further than `limit`, and
/// reporting whether the uploaded id already has a row.
#[tokio::test]
async fn pg_store_recent_submission_window_is_scoped_bounded_and_windowed() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-hourly-window-{}", Uuid::new_v4());
    let now = Utc::now().trunc_subsecs(0);
    // Two of principal a's, one of b's inside the hour; one of a's outside.
    let rows = [
        ("principal:a", now - chrono::Duration::minutes(50)),
        ("principal:a", now - chrono::Duration::minutes(10)),
        ("principal:b", now - chrono::Duration::minutes(5)),
        ("principal:a", now - chrono::Duration::minutes(90)),
    ];
    let mut ids = Vec::new();
    for (principal, received_at) in rows {
        let submission_id = Uuid::new_v4();
        let mut submission = sample_submission(&tenant_id, submission_id);
        submission.auth_principal_ref = principal.to_string();
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert submission");
        tenant_query_one(
            &backend,
            &tenant_id,
            "UPDATE trace_submissions SET received_at = $3
              WHERE tenant_id = $1 AND submission_id = $2 RETURNING submission_id",
            &[&tenant_id, &submission_id, &received_at],
        )
        .await;
        ids.push(submission_id);
    }
    let since = now - chrono::Duration::hours(1);
    let fresh = Uuid::new_v4();
    let a = vec!["principal:a".to_string()];

    let whole = backend
        .recent_trace_submission_window(&tenant_id, None, fresh, since, 10)
        .await
        .expect("whole-tenant window");
    assert_eq!(whole.counted, 3, "the row outside the hour is not counted");
    assert_eq!(
        whole.oldest_counted_at,
        Some(now - chrono::Duration::minutes(50))
    );
    assert!(!whole.submission_known);

    let only_a = backend
        .recent_trace_submission_window(&tenant_id, Some(&a), fresh, since, 10)
        .await
        .expect("principal window");
    assert_eq!(only_a.counted, 2, "only principal a's rows in the hour");

    let bounded = backend
        .recent_trace_submission_window(&tenant_id, None, fresh, since, 1)
        .await
        .expect("bounded window");
    assert_eq!(bounded.counted, 1, "counting stops at the limit");
    assert_eq!(
        bounded.oldest_counted_at,
        Some(now - chrono::Duration::minutes(5)),
        "the limit keeps the newest rows"
    );

    let known = backend
        .recent_trace_submission_window(&tenant_id, Some(&a), ids[3], since, 10)
        .await
        .expect("known-id window");
    assert!(
        known.submission_known,
        "an id with a row is known whatever its age"
    );
    let others_id = backend
        .recent_trace_submission_window(&tenant_id, Some(&a), ids[2], since, 10)
        .await
        .expect("another principal's id");
    assert!(
        !others_id.submission_known,
        "another principal's id is not known to a principal-scoped window"
    );
    let others_id_whole = backend
        .recent_trace_submission_window(&tenant_id, None, ids[2], since, 10)
        .await
        .expect("a whole-tenant window");
    assert!(
        others_id_whole.submission_known,
        "a whole-tenant window knows every principal's id"
    );

    let other = backend
        .recent_trace_submission_window(
            &format!("pg-hourly-window-other-{}", Uuid::new_v4()),
            None,
            ids[0],
            since,
            10,
        )
        .await
        .expect("another tenant's window");
    assert_eq!(other.counted, 0, "another tenant sees none of these rows");
    assert!(!other.submission_known);

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_rolls_back_export_manifest_mirror_when_item_ref_is_invalid() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-export-mirror-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    let mut submission = sample_submission(&tenant_id, submission_id);
    submission.trace_id = trace_id;
    backend
        .upsert_trace_submission(submission)
        .await
        .expect("insert submission");

    let export_id = Uuid::new_v4();
    let object_ref_id = Uuid::new_v4();
    let derived_id = Uuid::new_v4();
    let missing_derived_id = Uuid::new_v4();
    backend
        .append_trace_derived_record(TraceDerivedRecordWrite {
            tenant_id: tenant_id.clone(),
            derived_id,
            submission_id,
            trace_id,
            ..derived_record_fixture()
        })
        .await
        .expect("insert valid derived record");

    let error = backend
        .upsert_trace_export_manifest_mirror(TraceExportManifestMirrorWrite {
            manifest: TraceExportManifestWrite {
                tenant_id: tenant_id.clone(),
                export_manifest_id: export_id,
                artifact_kind: TraceObjectArtifactKind::BenchmarkArtifact,
                purpose_code: Some("atomic_mirror_failure".to_string()),
                audit_event_id: Some(Uuid::new_v4()),
                source_submission_ids: vec![submission_id],
                source_submission_ids_hash: "sha256:atomic-sources".to_string(),
                item_count: 2,
                generated_at: Utc::now(),
            },
            object_refs: vec![TraceObjectRefWrite {
                tenant_id: tenant_id.clone(),
                object_ref_id,
                submission_id,
                artifact_kind: TraceObjectArtifactKind::BenchmarkArtifact,
                object_store: "trace_commons_file_store".to_string(),
                object_key: format!("{tenant_id}/benchmarks/export/artifact.json"),
                content_sha256: "sha256:artifact".to_string(),
                encryption_key_ref: format!("tenant:{tenant_id}"),
                size_bytes: 128,
                compression: None,
                created_by_job_id: Some(export_id),
            }],
            items: vec![
                TraceExportManifestItemWrite {
                    tenant_id: tenant_id.clone(),
                    export_manifest_id: export_id,
                    submission_id,
                    trace_id,
                    derived_id: Some(derived_id),
                    object_ref_id: Some(object_ref_id),
                    vector_entry_id: None,
                    source_status_at_export: TraceCorpusStatus::Accepted,
                    source_hash_at_export: "sha256:valid-source".to_string(),
                },
                TraceExportManifestItemWrite {
                    tenant_id: tenant_id.clone(),
                    export_manifest_id: export_id,
                    submission_id,
                    trace_id,
                    derived_id: Some(missing_derived_id),
                    object_ref_id: Some(object_ref_id),
                    vector_entry_id: None,
                    source_status_at_export: TraceCorpusStatus::Accepted,
                    source_hash_at_export: "sha256:invalid-source".to_string(),
                },
            ],
        })
        .await
        .expect_err("invalid item ref rolls back whole export mirror");
    assert!(
        matches!(error, DatabaseError::Constraint(_)),
        "unexpected mirror error: {error}"
    );

    let manifests = backend
        .list_trace_export_manifests(&tenant_id)
        .await
        .expect("list manifests after failed mirror");
    assert!(
        manifests
            .iter()
            .all(|manifest| manifest.export_manifest_id != export_id),
        "failed mirror must roll back staged export manifest"
    );
    let items = backend
        .list_trace_export_manifest_items(&tenant_id, export_id)
        .await
        .expect("list manifest items after failed mirror");
    assert!(items.is_empty());
    let object_refs = backend
        .list_trace_object_refs(&tenant_id, submission_id)
        .await
        .expect("list object refs after failed mirror");
    assert!(
        object_refs
            .iter()
            .all(|object_ref| object_ref.created_by_job_id != Some(export_id)),
        "failed mirror must roll back staged export object refs"
    );
    assert_eq!(
        export_mirror_counts(&backend, &tenant_id, export_id).await,
        ExportMirrorCounts {
            manifests: 0,
            object_refs: 0,
            items: 0,
        }
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_export_manifest_mirror_is_tenant_scoped_with_overlapping_ids() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-export-mirror-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-export-mirror-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    let export_manifest_id = Uuid::new_v4();
    let object_ref_id = Uuid::new_v4();
    let derived_id = Uuid::new_v4();

    for (tenant_id, label, source_hash) in [
        (&tenant_alpha, "alpha", "sha256:export-alpha-source"),
        (&tenant_beta, "beta", "sha256:export-beta-source"),
    ] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        submission.canonical_summary_hash = Some(format!("sha256:{label}-canonical"));
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert tenant export source submission");

        backend
            .append_trace_derived_record(TraceDerivedRecordWrite {
                tenant_id: tenant_id.clone(),
                derived_id,
                submission_id,
                trace_id,
                input_hash: format!("sha256:{label}-input"),
                canonical_summary: Some(format!("{label} export summary")),
                canonical_summary_hash: Some(format!("sha256:{label}-summary")),
                event_count: Some(3),
                tool_sequence: vec!["terminal".to_string()],
                tool_categories: vec!["shell".to_string()],
                coverage_tags: vec![format!("tenant:{label}")],
                duplicate_score: Some(0.01),
                novelty_score: Some(0.9),
                cluster_id: Some(format!("cluster:{label}")),
                ..derived_record_fixture()
            })
            .await
            .expect("insert tenant export derived record");

        let manifest = backend
            .upsert_trace_export_manifest_mirror(TraceExportManifestMirrorWrite {
                manifest: TraceExportManifestWrite {
                    tenant_id: tenant_id.clone(),
                    export_manifest_id,
                    artifact_kind: TraceObjectArtifactKind::ExportArtifact,
                    purpose_code: Some(format!("tenant_scoped_export_{label}")),
                    audit_event_id: Some(Uuid::new_v4()),
                    source_submission_ids: vec![submission_id],
                    source_submission_ids_hash: format!("sha256:{label}-source-list"),
                    item_count: 1,
                    generated_at: Utc::now(),
                },
                object_refs: vec![TraceObjectRefWrite {
                    tenant_id: tenant_id.clone(),
                    object_ref_id,
                    submission_id,
                    artifact_kind: TraceObjectArtifactKind::ExportArtifact,
                    object_store: "trace_commons_file_store".to_string(),
                    object_key: format!("{tenant_id}/ranker/export/provenance.json"),
                    content_sha256: format!("sha256:{label}-artifact"),
                    encryption_key_ref: format!("tenant:{tenant_id}"),
                    size_bytes: 256,
                    compression: None,
                    created_by_job_id: Some(export_manifest_id),
                }],
                items: vec![TraceExportManifestItemWrite {
                    tenant_id: tenant_id.clone(),
                    export_manifest_id,
                    submission_id,
                    trace_id,
                    derived_id: Some(derived_id),
                    object_ref_id: Some(object_ref_id),
                    vector_entry_id: None,
                    source_status_at_export: TraceCorpusStatus::Accepted,
                    source_hash_at_export: source_hash.to_string(),
                }],
            })
            .await
            .expect("upsert tenant export mirror");
        assert_eq!(manifest.tenant_id, *tenant_id);
        assert_eq!(manifest.export_manifest_id, export_manifest_id);
        assert_eq!(
            manifest.source_submission_ids_hash,
            format!("sha256:{label}-source-list")
        );
    }

    let alpha_manifests = backend
        .list_trace_export_manifests(&tenant_alpha)
        .await
        .expect("list alpha export manifests");
    assert_eq!(alpha_manifests.len(), 1);
    assert_eq!(alpha_manifests[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_manifests[0].export_manifest_id, export_manifest_id);
    assert_eq!(
        alpha_manifests[0].source_submission_ids_hash,
        "sha256:alpha-source-list"
    );

    let beta_manifests = backend
        .list_trace_export_manifests(&tenant_beta)
        .await
        .expect("list beta export manifests");
    assert_eq!(beta_manifests.len(), 1);
    assert_eq!(beta_manifests[0].tenant_id, tenant_beta);
    assert_eq!(beta_manifests[0].export_manifest_id, export_manifest_id);
    assert_eq!(
        beta_manifests[0].source_submission_ids_hash,
        "sha256:beta-source-list"
    );

    let alpha_items = backend
        .list_trace_export_manifest_items(&tenant_alpha, export_manifest_id)
        .await
        .expect("list alpha export items");
    assert_eq!(alpha_items.len(), 1);
    assert_eq!(alpha_items[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_items[0].export_manifest_id, export_manifest_id);
    assert_eq!(
        alpha_items[0].source_hash_at_export,
        "sha256:export-alpha-source"
    );

    let beta_items = backend
        .list_trace_export_manifest_items(&tenant_beta, export_manifest_id)
        .await
        .expect("list beta export items");
    assert_eq!(beta_items.len(), 1);
    assert_eq!(beta_items[0].tenant_id, tenant_beta);
    assert_eq!(beta_items[0].export_manifest_id, export_manifest_id);
    assert_eq!(
        beta_items[0].source_hash_at_export,
        "sha256:export-beta-source"
    );

    let alpha_object_refs = backend
        .list_trace_object_refs(&tenant_alpha, submission_id)
        .await
        .expect("list alpha object refs");
    assert_eq!(alpha_object_refs.len(), 1);
    assert_eq!(alpha_object_refs[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_object_refs[0].object_ref_id, object_ref_id);
    assert_eq!(alpha_object_refs[0].content_sha256, "sha256:alpha-artifact");

    let beta_object_refs = backend
        .list_trace_object_refs(&tenant_beta, submission_id)
        .await
        .expect("list beta object refs");
    assert_eq!(beta_object_refs.len(), 1);
    assert_eq!(beta_object_refs[0].tenant_id, tenant_beta);
    assert_eq!(beta_object_refs[0].object_ref_id, object_ref_id);
    assert_eq!(beta_object_refs[0].content_sha256, "sha256:beta-artifact");

    backend
        .delete_trace_export_manifest_mirror(&tenant_alpha, export_manifest_id)
        .await
        .expect("delete alpha export mirror");

    assert!(
        backend
            .list_trace_export_manifest_items(&tenant_alpha, export_manifest_id)
            .await
            .expect("list alpha export items after delete")
            .is_empty(),
        "tenant-scoped export mirror delete removes alpha items"
    );
    assert!(
        backend
            .list_trace_object_refs(&tenant_alpha, submission_id)
            .await
            .expect("list alpha object refs after delete")
            .is_empty(),
        "tenant-scoped export mirror delete removes alpha staged refs"
    );
    assert_eq!(
        backend
            .list_trace_export_manifest_items(&tenant_beta, export_manifest_id)
            .await
            .expect("list beta export items after alpha delete")
            .len(),
        1,
        "tenant-scoped export mirror delete must not remove beta items with the same ids"
    );
    assert_eq!(
        backend
            .list_trace_object_refs(&tenant_beta, submission_id)
            .await
            .expect("list beta object refs after alpha delete")
            .len(),
        1,
        "tenant-scoped export mirror delete must not remove beta refs with the same ids"
    );

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_governance_and_retention_rows_are_tenant_scoped_with_overlapping_ids() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-governance-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-governance-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    let grant_id = Uuid::new_v4();
    let audit_event_id = Uuid::new_v4();
    let tombstone_id = Uuid::new_v4();
    let retention_job_id = Uuid::new_v4();
    let issued_at = Utc::now();
    let active_at = issued_at + chrono::Duration::seconds(1);

    for (tenant_id, label, item_status) in [
        (&tenant_alpha, "alpha", TraceRetentionJobItemStatus::Done),
        (&tenant_beta, "beta", TraceRetentionJobItemStatus::Pending),
    ] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        submission.redaction_hash = format!("sha256:{label}-redaction");
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert governance source submission");

        let policy = backend
            .upsert_trace_tenant_policy(TraceTenantPolicyWrite {
                tenant_id: tenant_id.clone(),
                policy_version: format!("policy-{label}-v1"),
                allowed_consent_scopes: vec![format!("{label}_scope")],
                allowed_uses: vec![format!("{label}_use")],
                updated_by_principal_ref: format!("principal:{label}-admin"),
            })
            .await
            .expect("upsert tenant policy");
        assert_eq!(policy.tenant_id, *tenant_id);
        assert_eq!(policy.allowed_uses, vec![format!("{label}_use")]);

        let mut metadata = BTreeMap::new();
        metadata.insert("tenant_marker".to_string(), label.to_string());
        let grant = backend
            .upsert_trace_tenant_access_grant(TraceTenantAccessGrantWrite {
                tenant_id: tenant_id.clone(),
                grant_id,
                principal_ref: "principal:shared-worker".to_string(),
                role: TraceTenantAccessGrantRole::RetentionWorker,
                status: TraceTenantAccessGrantStatus::Active,
                allowed_consent_scopes: vec![format!("{label}_scope")],
                allowed_uses: vec![format!("{label}_use")],
                issuer: Some(format!("issuer:{label}")),
                audience: Some("trace-commons".to_string()),
                subject: Some("shared-worker".to_string()),
                issued_at,
                expires_at: None,
                revoked_at: None,
                created_by_principal_ref: Some(format!("principal:{label}-admin")),
                revoked_by_principal_ref: None,
                reason: Some(format!("tenant {label} retention worker grant")),
                metadata,
            })
            .await
            .expect("upsert tenant access grant");
        assert_eq!(grant.tenant_id, *tenant_id);
        assert_eq!(grant.grant_id, grant_id);
        assert_eq!(
            grant.metadata.get("tenant_marker"),
            Some(&label.to_string())
        );

        let mut audit_action_counts = BTreeMap::new();
        audit_action_counts.insert(format!("{label}_retention"), 1);
        backend
            .append_trace_audit_event(TraceAuditEventWrite {
                audit_event_id,
                tenant_id: tenant_id.clone(),
                actor_principal_ref: format!("principal:{label}-retention-worker"),
                actor_role: "retention_worker".to_string(),
                action: TraceAuditAction::Retain,
                reason: Some(format!("retention audit {label}")),
                request_id: Some(format!("request-{label}")),
                submission_id: Some(submission_id),
                object_ref_id: None,
                export_manifest_id: None,
                decision_inputs_hash: Some(format!("sha256:{label}-decision-inputs")),
                previous_event_hash: None,
                event_hash: Some(format!("sha256:{label}-audit-event")),
                canonical_event_json: Some(format!("{{\"tenant\":\"{label}\"}}")),
                metadata: TraceAuditSafeMetadata::Maintenance {
                    surface: Some("maintenance".to_string()),
                    purpose_hash: None,
                    dry_run: true,
                    action_counts: audit_action_counts,
                },
            })
            .await
            .expect("append tenant audit event");

        backend
            .write_trace_tombstone(TraceTombstoneWrite {
                tombstone_id,
                tenant_id: tenant_id.clone(),
                submission_id,
                trace_id: Some(trace_id),
                redaction_hash: Some(format!("sha256:{label}-redaction")),
                canonical_summary_hash: Some(format!("sha256:{label}-summary")),
                reason: format!("tenant {label} revocation"),
                effective_at: Utc::now(),
                retain_until: None,
                created_by_principal_ref: format!("principal:{label}-admin"),
            })
            .await
            .expect("write tenant tombstone");

        let mut job_action_counts = BTreeMap::new();
        job_action_counts.insert(format!("{label}_purge"), 1);
        let job = backend
            .upsert_trace_retention_job(TraceRetentionJobWrite {
                tenant_id: tenant_id.clone(),
                retention_job_id,
                purpose: format!("tenant {label} retention dry run"),
                dry_run: true,
                status: TraceRetentionJobStatus::DryRun,
                requested_by_principal_ref: format!("principal:{label}-admin"),
                requested_by_role: "admin".to_string(),
                purge_expired_before: Some(Utc::now()),
                prune_export_cache: true,
                max_export_age_hours: Some(24),
                audit_event_id: Some(audit_event_id),
                action_counts: job_action_counts,
                selected_revoked_count: 1,
                selected_expired_count: 0,
                started_at: Some(Utc::now()),
                completed_at: None,
            })
            .await
            .expect("upsert tenant retention job");
        assert_eq!(job.tenant_id, *tenant_id);
        assert_eq!(job.retention_job_id, retention_job_id);

        let mut item_action_counts = BTreeMap::new();
        item_action_counts.insert(format!("{label}_item"), 1);
        let item = backend
            .upsert_trace_retention_job_item(TraceRetentionJobItemWrite {
                tenant_id: tenant_id.clone(),
                retention_job_id,
                submission_id,
                action: TraceRetentionJobItemAction::Purge,
                status: item_status,
                reason: format!("tenant {label} purge candidate"),
                action_counts: item_action_counts,
                verified_at: if item_status == TraceRetentionJobItemStatus::Done {
                    Some(Utc::now())
                } else {
                    None
                },
            })
            .await
            .expect("upsert tenant retention item");
        assert_eq!(item.tenant_id, *tenant_id);
        assert_eq!(item.retention_job_id, retention_job_id);
        assert_eq!(item.status, item_status);
    }

    let alpha_policy = backend
        .get_trace_tenant_policy(&tenant_alpha)
        .await
        .expect("get alpha tenant policy")
        .expect("alpha tenant policy exists");
    assert_eq!(alpha_policy.allowed_uses, vec!["alpha_use"]);
    let beta_policy = backend
        .get_trace_tenant_policy(&tenant_beta)
        .await
        .expect("get beta tenant policy")
        .expect("beta tenant policy exists");
    assert_eq!(beta_policy.allowed_uses, vec!["beta_use"]);

    let alpha_active_grants = backend
        .list_active_trace_tenant_access_grants_for_principal(
            &tenant_alpha,
            "principal:shared-worker",
            active_at,
        )
        .await
        .expect("list alpha active grants");
    assert_eq!(alpha_active_grants.len(), 1);
    assert_eq!(alpha_active_grants[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_active_grants[0].grant_id, grant_id);
    assert_eq!(
        alpha_active_grants[0].metadata.get("tenant_marker"),
        Some(&"alpha".to_string())
    );
    let beta_active_grants = backend
        .list_active_trace_tenant_access_grants_for_principal(
            &tenant_beta,
            "principal:shared-worker",
            active_at,
        )
        .await
        .expect("list beta active grants");
    assert_eq!(beta_active_grants.len(), 1);
    assert_eq!(beta_active_grants[0].tenant_id, tenant_beta);
    assert_eq!(beta_active_grants[0].grant_id, grant_id);
    assert_eq!(
        beta_active_grants[0].metadata.get("tenant_marker"),
        Some(&"beta".to_string())
    );

    let alpha_audit = backend
        .list_trace_audit_events(&tenant_alpha)
        .await
        .expect("list alpha audit events");
    assert_eq!(alpha_audit.len(), 1);
    assert_eq!(alpha_audit[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_audit[0].audit_event_id, audit_event_id);
    assert_eq!(
        alpha_audit[0].event_hash.as_deref(),
        Some("sha256:alpha-audit-event")
    );
    let beta_recent_audit = backend
        .list_recent_trace_audit_events(&tenant_beta, 1)
        .await
        .expect("list recent beta audit events");
    assert_eq!(beta_recent_audit.len(), 1);
    assert_eq!(beta_recent_audit[0].tenant_id, tenant_beta);
    assert_eq!(beta_recent_audit[0].audit_event_id, audit_event_id);
    assert_eq!(
        beta_recent_audit[0].event_hash.as_deref(),
        Some("sha256:beta-audit-event")
    );

    let alpha_tombstones = backend
        .list_trace_tombstones(&tenant_alpha)
        .await
        .expect("list alpha tombstones");
    assert_eq!(alpha_tombstones.len(), 1);
    assert_eq!(alpha_tombstones[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_tombstones[0].tombstone_id, tombstone_id);
    assert_eq!(
        alpha_tombstones[0].redaction_hash.as_deref(),
        Some("sha256:alpha-redaction")
    );
    let beta_tombstones = backend
        .list_trace_tombstones(&tenant_beta)
        .await
        .expect("list beta tombstones");
    assert_eq!(beta_tombstones.len(), 1);
    assert_eq!(beta_tombstones[0].tenant_id, tenant_beta);
    assert_eq!(beta_tombstones[0].tombstone_id, tombstone_id);
    assert_eq!(
        beta_tombstones[0].redaction_hash.as_deref(),
        Some("sha256:beta-redaction")
    );

    let alpha_jobs = backend
        .list_trace_retention_jobs(&tenant_alpha)
        .await
        .expect("list alpha retention jobs");
    assert_eq!(alpha_jobs.len(), 1);
    assert_eq!(alpha_jobs[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_jobs[0].retention_job_id, retention_job_id);
    assert_eq!(alpha_jobs[0].action_counts.get("alpha_purge"), Some(&1));
    let beta_jobs = backend
        .list_trace_retention_jobs(&tenant_beta)
        .await
        .expect("list beta retention jobs");
    assert_eq!(beta_jobs.len(), 1);
    assert_eq!(beta_jobs[0].tenant_id, tenant_beta);
    assert_eq!(beta_jobs[0].retention_job_id, retention_job_id);
    assert_eq!(beta_jobs[0].action_counts.get("beta_purge"), Some(&1));

    let alpha_items = backend
        .list_trace_retention_job_items(&tenant_alpha, retention_job_id)
        .await
        .expect("list alpha retention items");
    assert_eq!(alpha_items.len(), 1);
    assert_eq!(alpha_items[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_items[0].submission_id, submission_id);
    assert_eq!(alpha_items[0].status, TraceRetentionJobItemStatus::Done);
    let beta_items = backend
        .list_trace_retention_job_items(&tenant_beta, retention_job_id)
        .await
        .expect("list beta retention items");
    assert_eq!(beta_items.len(), 1);
    assert_eq!(beta_items[0].tenant_id, tenant_beta);
    assert_eq!(beta_items[0].submission_id, submission_id);
    assert_eq!(beta_items[0].status, TraceRetentionJobItemStatus::Pending);

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_invalidates_exact_vector_entry_with_tenant_submission_scope() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-vector-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-vector-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    let target_derived_id = Uuid::new_v4();
    let sibling_derived_id = Uuid::new_v4();
    let target_vector_entry_id = Uuid::new_v4();
    let sibling_vector_entry_id = Uuid::new_v4();

    for tenant_id in [&tenant_alpha, &tenant_beta] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert scoped submission");
        for (derived_id, summary_hash) in [
            (target_derived_id, "sha256:target-summary"),
            (sibling_derived_id, "sha256:sibling-summary"),
        ] {
            backend
                .append_trace_derived_record(TraceDerivedRecordWrite {
                    tenant_id: tenant_id.clone(),
                    derived_id,
                    submission_id,
                    trace_id,
                    worker_kind: TraceWorkerKind::DuplicatePrecheck,
                    worker_version: "duplicate-precheck-v1".to_string(),
                    input_hash: summary_hash.to_string(),
                    canonical_summary: Some(format!("{tenant_id} {summary_hash}")),
                    canonical_summary_hash: Some(summary_hash.to_string()),
                    ..derived_record_fixture()
                })
                .await
                .expect("insert scoped derived record");
        }
        for (derived_id, vector_entry_id, source_hash) in [
            (
                target_derived_id,
                target_vector_entry_id,
                "sha256:target-summary",
            ),
            (
                sibling_derived_id,
                sibling_vector_entry_id,
                "sha256:sibling-summary",
            ),
        ] {
            backend
                .upsert_trace_vector_entry(TraceVectorEntryWrite {
                    tenant_id: tenant_id.clone(),
                    submission_id,
                    derived_id,
                    vector_entry_id,
                    vector_store: "trace-commons-main".to_string(),
                    embedding_model: "redacted-summary-feature-hash-v1".to_string(),
                    embedding_dimension: 64,
                    embedding_version: "embedding-v1".to_string(),
                    source_projection: TraceVectorEntrySourceProjection::CanonicalSummary,
                    source_hash: source_hash.to_string(),
                    status: TraceVectorEntryStatus::Active,
                    nearest_trace_ids: Vec::new(),
                    cluster_id: Some("cluster:alpha".to_string()),
                    duplicate_score: Some(0.1),
                    novelty_score: Some(0.4),
                    indexed_at: Some(Utc::now()),
                    invalidated_at: None,
                    deleted_at: None,
                })
                .await
                .expect("insert scoped vector entry");
        }
    }

    let invalidated = backend
        .invalidate_trace_vector_entry_for_submission(
            &tenant_alpha,
            submission_id,
            target_vector_entry_id,
        )
        .await
        .expect("invalidate exact vector entry");
    assert_eq!(invalidated, 1);

    let alpha_entries = backend
        .list_trace_vector_entries(&tenant_alpha)
        .await
        .expect("list alpha vectors");
    assert_eq!(alpha_entries.len(), 2);
    assert!(alpha_entries.iter().any(|entry| {
        entry.vector_entry_id == target_vector_entry_id
            && entry.status == TraceVectorEntryStatus::Invalidated
            && entry.invalidated_at.is_some()
    }));
    assert!(alpha_entries.iter().any(|entry| {
        entry.vector_entry_id == sibling_vector_entry_id
            && entry.status == TraceVectorEntryStatus::Active
            && entry.invalidated_at.is_none()
    }));

    let beta_entries = backend
        .list_trace_vector_entries(&tenant_beta)
        .await
        .expect("list beta vectors");
    assert!(
        beta_entries
            .iter()
            .all(|entry| entry.status == TraceVectorEntryStatus::Active)
    );

    let idempotent = backend
        .invalidate_trace_vector_entry_for_submission(
            &tenant_alpha,
            submission_id,
            target_vector_entry_id,
        )
        .await
        .expect("repeat exact vector invalidation");
    assert_eq!(idempotent, 0);

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_round_trips_tenant_scoped_benchmark_registry_outbox() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-benchmark-outbox-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-benchmark-outbox-beta-{}", Uuid::new_v4());
    let benchmark_outbox_id = Uuid::new_v4();
    let conversion_id = Uuid::new_v4();

    let inserted = backend
        .upsert_trace_benchmark_registry_outbox_item(TraceBenchmarkRegistryOutboxItemWrite {
            tenant_id: tenant_alpha.clone(),
            benchmark_outbox_id,
            conversion_id,
            operation: TraceBenchmarkRegistryOutboxOperation::Publish,
            registry_ref: "benchmark-registry:tenant-alpha:conversion".to_string(),
            artifact_payload_hash: "sha256:benchmark-artifact-payload".to_string(),
            source_submission_ids_hash: "sha256:benchmark-sources".to_string(),
            evaluator_ref: Some("deterministic-benchmark-evaluator:v1".to_string()),
            evaluation_score: Some(1.0),
            status: TraceBenchmarkRegistryOutboxStatus::Pending,
        })
        .await
        .expect("upsert benchmark registry outbox item");
    assert_eq!(inserted.benchmark_outbox_id, benchmark_outbox_id);
    assert_eq!(inserted.status, TraceBenchmarkRegistryOutboxStatus::Pending);

    backend
        .upsert_trace_benchmark_registry_outbox_item(TraceBenchmarkRegistryOutboxItemWrite {
            tenant_id: tenant_beta.clone(),
            benchmark_outbox_id,
            conversion_id,
            operation: TraceBenchmarkRegistryOutboxOperation::Publish,
            registry_ref: "benchmark-registry:tenant-beta:conversion".to_string(),
            artifact_payload_hash: "sha256:benchmark-artifact-payload-beta".to_string(),
            source_submission_ids_hash: "sha256:benchmark-sources-beta".to_string(),
            evaluator_ref: Some("deterministic-benchmark-evaluator:v1".to_string()),
            evaluation_score: Some(0.9),
            status: TraceBenchmarkRegistryOutboxStatus::Pending,
        })
        .await
        .expect("upsert beta benchmark registry outbox item with same ids");

    let submitted = backend
        .update_trace_benchmark_registry_outbox_status(
            &tenant_alpha,
            benchmark_outbox_id,
            TraceBenchmarkRegistryOutboxStatus::Submitted,
            Some("external-registry:submission:alpha".to_string()),
            None,
        )
        .await
        .expect("update benchmark registry outbox")
        .expect("updated item exists");
    assert_eq!(
        submitted.status,
        TraceBenchmarkRegistryOutboxStatus::Submitted
    );
    assert_eq!(
        submitted.external_receipt_ref.as_deref(),
        Some("external-registry:submission:alpha")
    );
    assert!(submitted.submitted_at.is_some());

    let alpha_items = backend
        .list_trace_benchmark_registry_outbox_items(&tenant_alpha)
        .await
        .expect("list alpha benchmark registry outbox");
    assert_eq!(alpha_items.len(), 1);
    assert_eq!(alpha_items[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_items[0].benchmark_outbox_id, benchmark_outbox_id);
    assert_eq!(alpha_items[0].conversion_id, conversion_id);
    assert_eq!(
        alpha_items[0].status,
        TraceBenchmarkRegistryOutboxStatus::Submitted
    );
    assert_eq!(
        alpha_items[0].artifact_payload_hash.as_str(),
        "sha256:benchmark-artifact-payload"
    );
    assert_eq!(
        alpha_items[0].external_receipt_ref.as_deref(),
        Some("external-registry:submission:alpha")
    );

    let beta_items = backend
        .list_trace_benchmark_registry_outbox_items(&tenant_beta)
        .await
        .expect("list beta benchmark registry outbox");
    assert_eq!(beta_items.len(), 1);
    assert_eq!(beta_items[0].tenant_id, tenant_beta);
    assert_eq!(beta_items[0].benchmark_outbox_id, benchmark_outbox_id);
    assert_eq!(beta_items[0].conversion_id, conversion_id);
    assert_eq!(
        beta_items[0].status,
        TraceBenchmarkRegistryOutboxStatus::Pending
    );
    assert_eq!(
        beta_items[0].artifact_payload_hash.as_str(),
        "sha256:benchmark-artifact-payload-beta"
    );
    assert!(
        beta_items[0].external_receipt_ref.is_none(),
        "benchmark registry outbox status updates must stay tenant scoped even when ids overlap"
    );

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_preserves_ranking_calibration_dataset_manifest_on_status_update() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-ranking-calibration-{}", Uuid::new_v4());
    let initial = TraceRankingCalibrationDatasetWrite {
        tenant_id: tenant_id.clone(),
        calibration_dataset_hash: "sha256:pg-calibration-dataset".to_string(),
        target_use: "model_training".to_string(),
        policy_version: "trace-credit-policy-v2".to_string(),
        source_manifest_hash: "sha256:pg-calibration-source-manifest-v1".to_string(),
        source_count: 32,
        label_source_count: 2,
        label_actor_count: 2,
        status: TraceRankingCalibrationDatasetStatus::Candidate,
        actor_principal_ref: "principal:ranker-admin".to_string(),
    };

    backend
        .upsert_trace_ranking_calibration_dataset(initial.clone())
        .await
        .expect("insert ranking calibration dataset");

    let mut status_update = initial.clone();
    status_update.status = TraceRankingCalibrationDatasetStatus::Active;
    let active = backend
        .upsert_trace_ranking_calibration_dataset(status_update.clone())
        .await
        .expect("status-only update keeps immutable manifest metadata");
    assert_eq!(active.status, TraceRankingCalibrationDatasetStatus::Active);
    assert_eq!(active.source_manifest_hash, initial.source_manifest_hash);

    let mut rewrite = status_update;
    rewrite.source_manifest_hash = "sha256:pg-calibration-source-manifest-v2".to_string();
    let error = backend
        .upsert_trace_ranking_calibration_dataset(rewrite)
        .await
        .expect_err("manifest rewrite is rejected by the database store");
    assert!(matches!(
        error,
        DatabaseError::Constraint(message) if message.contains("immutable")
    ));

    let records = backend
        .list_trace_ranking_calibration_datasets(&tenant_id)
        .await
        .expect("list ranking calibration datasets");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].source_manifest_hash,
        initial.source_manifest_hash
    );
    assert_eq!(
        records[0].status,
        TraceRankingCalibrationDatasetStatus::Active
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_archives_ranking_calibration_dataset_without_manifest_update() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-ranking-calibration-archive-{}", Uuid::new_v4());
    let initial = TraceRankingCalibrationDatasetWrite {
        tenant_id: tenant_id.clone(),
        calibration_dataset_hash: "sha256:pg-calibration-dataset-archive".to_string(),
        target_use: "model_training".to_string(),
        policy_version: "trace-credit-policy-v2".to_string(),
        source_manifest_hash: "sha256:pg-calibration-source-manifest-original".to_string(),
        source_count: 32,
        label_source_count: 2,
        label_actor_count: 2,
        status: TraceRankingCalibrationDatasetStatus::Candidate,
        actor_principal_ref: "principal:ranker-admin".to_string(),
    };

    backend
        .upsert_trace_ranking_calibration_dataset(initial.clone())
        .await
        .expect("insert ranking calibration dataset");

    let archived = backend
        .update_trace_ranking_calibration_dataset_status(
            TraceRankingCalibrationDatasetStatusUpdate {
                tenant_id: tenant_id.clone(),
                calibration_dataset_hash: initial.calibration_dataset_hash.clone(),
                target_use: initial.target_use.clone(),
                policy_version: initial.policy_version.clone(),
                status: TraceRankingCalibrationDatasetStatus::Archived,
                actor_principal_ref: "principal:ranker-admin-quarantine".to_string(),
            },
        )
        .await
        .expect("archive status update preserves immutable manifest metadata");

    assert_eq!(
        archived.source_manifest_hash,
        "sha256:pg-calibration-source-manifest-original"
    );
    assert_eq!(archived.source_count, 32);
    assert_eq!(
        archived.status,
        TraceRankingCalibrationDatasetStatus::Archived
    );
    assert_eq!(
        archived.actor_principal_ref,
        "principal:ranker-admin-quarantine"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_round_trips_tenant_scoped_ranking_evidence() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-ranking-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-ranking-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    for tenant_id in [&tenant_alpha, &tenant_beta] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        submission.allowed_uses = vec!["model_training".to_string()];
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert accepted ranking source");
    }

    let model = backend
        .upsert_trace_ranking_model_version(TraceRankingModelVersionWrite {
            tenant_id: tenant_alpha.clone(),
            model_version: "trace-ranker-v2".to_string(),
            feature_schema_version: "ranking-features-v2".to_string(),
            policy_version: "trace-credit-policy-v2".to_string(),
            status: TraceRankingModelStatus::Candidate,
            training_dataset_hash: "sha256:training-dataset".to_string(),
            calibration_dataset_hash: "sha256:calibration-dataset".to_string(),
            model_artifact_hash: "sha256:model-artifact".to_string(),
            actor_principal_ref: "principal:ranker-admin".to_string(),
        })
        .await
        .expect("upsert ranking model version");
    assert_eq!(model.model_version, "trace-ranker-v2");

    backend
        .upsert_trace_ranking_model_version(TraceRankingModelVersionWrite {
            tenant_id: tenant_beta.clone(),
            model_version: model.model_version.clone(),
            feature_schema_version: model.feature_schema_version.clone(),
            policy_version: model.policy_version.clone(),
            status: TraceRankingModelStatus::Candidate,
            training_dataset_hash: "sha256:training-dataset-beta".to_string(),
            calibration_dataset_hash: model.calibration_dataset_hash.clone(),
            model_artifact_hash: "sha256:model-artifact-beta".to_string(),
            actor_principal_ref: "principal:ranker-admin-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking model version with same model id");

    let calibration_dataset = backend
        .upsert_trace_ranking_calibration_dataset(TraceRankingCalibrationDatasetWrite {
            tenant_id: tenant_alpha.clone(),
            calibration_dataset_hash: model.calibration_dataset_hash.clone(),
            target_use: "model_training".to_string(),
            policy_version: model.policy_version.clone(),
            source_manifest_hash: "sha256:calibration-source-manifest".to_string(),
            source_count: 32,
            label_source_count: 2,
            label_actor_count: 2,
            status: TraceRankingCalibrationDatasetStatus::Candidate,
            actor_principal_ref: "principal:ranker-admin".to_string(),
        })
        .await
        .expect("upsert ranking calibration dataset");
    assert_eq!(
        calibration_dataset.calibration_dataset_hash,
        "sha256:calibration-dataset"
    );
    assert_eq!(
        calibration_dataset.status,
        TraceRankingCalibrationDatasetStatus::Candidate
    );

    backend
        .upsert_trace_ranking_calibration_dataset(TraceRankingCalibrationDatasetWrite {
            tenant_id: tenant_beta.clone(),
            calibration_dataset_hash: model.calibration_dataset_hash.clone(),
            target_use: "model_training".to_string(),
            policy_version: model.policy_version.clone(),
            source_manifest_hash: "sha256:calibration-source-manifest-beta".to_string(),
            source_count: 24,
            label_source_count: 1,
            label_actor_count: 1,
            status: TraceRankingCalibrationDatasetStatus::Candidate,
            actor_principal_ref: "principal:ranker-admin-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking calibration dataset with same dataset key");

    let feature_id = Uuid::new_v4();
    let feature = backend
        .upsert_trace_ranking_feature(TraceRankingFeatureWrite {
            tenant_id: tenant_alpha.clone(),
            ranking_feature_id: feature_id,
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            feature_schema_version: model.feature_schema_version.clone(),
            feature_vector_hash: "sha256:feature-vector".to_string(),
            feature_names_hash: "sha256:feature-names".to_string(),
            source_feature_hash: "sha256:redacted-summary-features".to_string(),
            duplicate_score: Some(0.02),
            novelty_score: Some(0.91),
            privacy_risk_score: Some(0.01),
            quality_score: Some(0.88),
            coverage_tags: vec!["tool:terminal".to_string(), "outcome:success".to_string()],
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("upsert ranking feature");
    assert_eq!(feature.ranking_feature_id, feature_id);
    assert_eq!(
        feature.coverage_tags,
        vec!["tool:terminal", "outcome:success"]
    );

    backend
        .upsert_trace_ranking_feature(TraceRankingFeatureWrite {
            tenant_id: tenant_beta.clone(),
            ranking_feature_id: feature_id,
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            feature_schema_version: model.feature_schema_version.clone(),
            feature_vector_hash: "sha256:feature-vector-beta".to_string(),
            feature_names_hash: "sha256:feature-names-beta".to_string(),
            source_feature_hash: "sha256:redacted-summary-features-beta".to_string(),
            duplicate_score: Some(0.12),
            novelty_score: Some(0.81),
            privacy_risk_score: Some(0.03),
            quality_score: Some(0.77),
            coverage_tags: vec!["tool:editor".to_string()],
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking feature with same id");

    let prediction_id = Uuid::new_v4();
    let prediction = backend
        .upsert_trace_ranking_prediction(TraceRankingPredictionWrite {
            tenant_id: tenant_alpha.clone(),
            ranking_prediction_id: prediction_id,
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            model_version: model.model_version.clone(),
            feature_schema_version: model.feature_schema_version.clone(),
            prediction_policy_version: "trace-credit-policy-v2".to_string(),
            feature_vector_hash: feature.feature_vector_hash.clone(),
            predicted_utility_micros: 2_100_000,
            uncertainty_micros: 300_000,
            confidence: 0.82,
            risk_penalty_micros: 50_000,
            novelty_bonus_micros: 125_000,
            settlement_score_micros: 2_175_000,
            explanation_codes: vec!["novel_tool_success".to_string()],
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("upsert ranking prediction");
    assert_eq!(prediction.ranking_prediction_id, prediction_id);
    assert_eq!(prediction.settlement_score_micros, 2_175_000);

    backend
        .upsert_trace_ranking_prediction(TraceRankingPredictionWrite {
            tenant_id: tenant_beta.clone(),
            ranking_prediction_id: prediction_id,
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            model_version: model.model_version.clone(),
            feature_schema_version: model.feature_schema_version.clone(),
            prediction_policy_version: "trace-credit-policy-v2".to_string(),
            feature_vector_hash: "sha256:feature-vector-beta".to_string(),
            predicted_utility_micros: 1_800_000,
            uncertainty_micros: 400_000,
            confidence: 0.72,
            risk_penalty_micros: 75_000,
            novelty_bonus_micros: 50_000,
            settlement_score_micros: 1_775_000,
            explanation_codes: vec!["beta_tool_success".to_string()],
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking prediction with same id");

    let label = backend
        .upsert_trace_ranking_label(TraceRankingLabelWrite {
            tenant_id: tenant_alpha.clone(),
            ranking_label_id: Uuid::new_v4(),
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::ModelTraining,
            label_outcome: TraceRankingLabelOutcome::Useful,
            utility_delta_micros: 2_500_000,
            evidence_hash: "sha256:frontier-evidence".to_string(),
            external_ref_hash: "sha256:frontier-private-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("upsert ranking label");
    let idempotent_label = backend
        .upsert_trace_ranking_label(TraceRankingLabelWrite {
            tenant_id: tenant_alpha.clone(),
            ranking_label_id: Uuid::new_v4(),
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::ModelTraining,
            label_outcome: TraceRankingLabelOutcome::Useful,
            utility_delta_micros: 2_500_000,
            evidence_hash: "sha256:frontier-evidence".to_string(),
            external_ref_hash: "sha256:frontier-private-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("repeat ranking label upsert is idempotent");
    assert_eq!(idempotent_label.ranking_label_id, label.ranking_label_id);

    backend
        .upsert_trace_ranking_label(TraceRankingLabelWrite {
            tenant_id: tenant_beta.clone(),
            ranking_label_id: label.ranking_label_id,
            submission_id,
            trace_id,
            target_use: "model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::ModelTraining,
            label_outcome: TraceRankingLabelOutcome::Useful,
            utility_delta_micros: 1_900_000,
            evidence_hash: "sha256:frontier-evidence-beta".to_string(),
            external_ref_hash: "sha256:frontier-private-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking label with same idempotency key");

    let second_submission_id = Uuid::new_v4();
    let second_trace_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(TraceSubmissionWrite {
            tenant_id: tenant_alpha.clone(),
            submission_id: second_submission_id,
            trace_id: second_trace_id,
            auth_principal_ref: "principal:contributor".to_string(),
            contributor_pseudonym: Some("contributor-2".to_string()),
            submitted_tenant_scope_ref: Some("tenant-scope".to_string()),
            schema_version: "ironclaw.trace_contribution.v1".to_string(),
            consent_policy_version: "trace-credit-policy-v2".to_string(),
            consent_scopes: vec!["ranking_training".to_string()],
            allowed_uses: vec!["ranking_model_training".to_string()],
            retention_policy_id: "private_corpus_revocable".to_string(),
            status: TraceCorpusStatus::Accepted,
            privacy_risk: "low".to_string(),
            redaction_pipeline_version: "server-rescrub-v1".to_string(),
            redaction_counts: BTreeMap::new(),
            redaction_hash: "sha256:second-redaction".to_string(),
            canonical_summary_hash: Some("sha256:second-summary".to_string()),
            submission_score: Some(0.5),
            credit_points_pending: Some(0.0),
            credit_points_final: None,
            expires_at: None,
            residual_risk_basis: None,
        })
        .await
        .expect("insert second accepted ranking source");
    backend
        .upsert_trace_submission(TraceSubmissionWrite {
            tenant_id: tenant_beta.clone(),
            submission_id: second_submission_id,
            trace_id: second_trace_id,
            auth_principal_ref: "principal:contributor-beta".to_string(),
            contributor_pseudonym: Some("contributor-2-beta".to_string()),
            submitted_tenant_scope_ref: Some("tenant-scope-beta".to_string()),
            schema_version: "ironclaw.trace_contribution.v1".to_string(),
            consent_policy_version: "trace-credit-policy-v2".to_string(),
            consent_scopes: vec!["ranking_training".to_string()],
            allowed_uses: vec!["ranking_model_training".to_string()],
            retention_policy_id: "private_corpus_revocable".to_string(),
            status: TraceCorpusStatus::Accepted,
            privacy_risk: "low".to_string(),
            redaction_pipeline_version: "server-rescrub-v1".to_string(),
            redaction_counts: BTreeMap::new(),
            redaction_hash: "sha256:second-redaction-beta".to_string(),
            canonical_summary_hash: Some("sha256:second-summary-beta".to_string()),
            submission_score: Some(0.4),
            credit_points_pending: Some(0.0),
            credit_points_final: None,
            expires_at: None,
            residual_risk_basis: None,
        })
        .await
        .expect("insert beta second accepted ranking source with same ids");
    let preference_label = backend
        .upsert_trace_ranking_preference_label(TraceRankingPreferenceLabelWrite {
            tenant_id: tenant_alpha.clone(),
            preference_label_id: Uuid::new_v4(),
            preferred_submission_id: submission_id,
            preferred_trace_id: trace_id,
            rejected_submission_id: second_submission_id,
            rejected_trace_id: second_trace_id,
            target_use: "ranking_model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::RankingTraining,
            preference_strength_micros: 850_000,
            evidence_hash: "sha256:pairwise-frontier-evidence".to_string(),
            external_ref_hash: "sha256:frontier-private-pair-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("upsert ranking preference label");
    let idempotent_preference = backend
        .upsert_trace_ranking_preference_label(TraceRankingPreferenceLabelWrite {
            tenant_id: tenant_alpha.clone(),
            preference_label_id: Uuid::new_v4(),
            preferred_submission_id: submission_id,
            preferred_trace_id: trace_id,
            rejected_submission_id: second_submission_id,
            rejected_trace_id: second_trace_id,
            target_use: "ranking_model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::RankingTraining,
            preference_strength_micros: 850_000,
            evidence_hash: "sha256:pairwise-frontier-evidence".to_string(),
            external_ref_hash: "sha256:frontier-private-pair-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("repeat ranking preference label upsert is idempotent");
    assert_eq!(
        idempotent_preference.preference_label_id,
        preference_label.preference_label_id
    );

    backend
        .upsert_trace_ranking_preference_label(TraceRankingPreferenceLabelWrite {
            tenant_id: tenant_beta.clone(),
            preference_label_id: preference_label.preference_label_id,
            preferred_submission_id: submission_id,
            preferred_trace_id: trace_id,
            rejected_submission_id: second_submission_id,
            rejected_trace_id: second_trace_id,
            target_use: "ranking_model_training".to_string(),
            label_source: TraceRankingLabelSource::FrontierLab,
            utility_category: TraceRankingUtilityCategory::RankingTraining,
            preference_strength_micros: 650_000,
            evidence_hash: "sha256:pairwise-frontier-evidence-beta".to_string(),
            external_ref_hash: "sha256:frontier-private-pair-ref".to_string(),
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking preference label with same idempotency key");

    let calibration_run_id = Uuid::new_v4();
    let calibration_run = backend
        .upsert_trace_ranking_calibration_run(TraceRankingCalibrationRunWrite {
            tenant_id: tenant_alpha.clone(),
            calibration_run_id,
            model_version: model.model_version.clone(),
            target_use: "model_training".to_string(),
            policy_version: "trace-credit-policy-v2".to_string(),
            evaluation_dataset_hash: "sha256:calibration-eval-dataset".to_string(),
            prediction_count: 1,
            label_count: 1,
            joined_label_prediction_count: 1,
            joined_label_source_count: 1,
            joined_label_actor_count: 1,
            joined_evidence_hash: "sha256:ranking-calibration-joined-evidence".to_string(),
            average_predicted_utility_micros: Some(2_100_000),
            average_label_utility_delta_micros: Some(2_500_000),
            average_absolute_error_micros: Some(400_000),
            max_label_source_average_absolute_error_micros: Some(400_000),
            max_error_label_source: Some("frontier_lab".to_string()),
            mean_signed_error_micros: Some(-400_000),
            low_confidence_prediction_count: 0,
            confidence_threshold: 0.5,
            min_label_count: 1,
            min_label_source_count: 1,
            max_average_absolute_error_micros: 500_000,
            promotable: true,
            reason_codes: Vec::new(),
            report_hash: "sha256:ranking-calibration-report".to_string(),
            actor_principal_ref: "principal:ranker-worker".to_string(),
        })
        .await
        .expect("upsert ranking calibration run");
    assert_eq!(calibration_run.calibration_run_id, calibration_run_id);
    assert_eq!(calibration_run.joined_label_source_count, 1);
    assert_eq!(calibration_run.joined_label_actor_count, 1);
    assert_eq!(calibration_run.min_label_source_count, 1);
    assert_eq!(
        calibration_run.joined_evidence_hash,
        "sha256:ranking-calibration-joined-evidence"
    );
    assert_eq!(
        calibration_run.max_label_source_average_absolute_error_micros,
        Some(400_000)
    );
    assert_eq!(
        calibration_run.max_error_label_source.as_deref(),
        Some("frontier_lab")
    );
    assert_eq!(calibration_run.mean_signed_error_micros, Some(-400_000));
    assert!(calibration_run.promotable);

    backend
        .upsert_trace_ranking_calibration_run(TraceRankingCalibrationRunWrite {
            tenant_id: tenant_beta.clone(),
            calibration_run_id,
            model_version: model.model_version.clone(),
            target_use: "model_training".to_string(),
            policy_version: "trace-credit-policy-v2".to_string(),
            evaluation_dataset_hash: "sha256:calibration-eval-dataset-beta".to_string(),
            prediction_count: 1,
            label_count: 1,
            joined_label_prediction_count: 1,
            joined_label_source_count: 1,
            joined_label_actor_count: 1,
            joined_evidence_hash: "sha256:ranking-calibration-joined-evidence-beta".to_string(),
            average_predicted_utility_micros: Some(1_800_000),
            average_label_utility_delta_micros: Some(1_900_000),
            average_absolute_error_micros: Some(100_000),
            max_label_source_average_absolute_error_micros: Some(100_000),
            max_error_label_source: Some("frontier_lab".to_string()),
            mean_signed_error_micros: Some(-100_000),
            low_confidence_prediction_count: 0,
            confidence_threshold: 0.5,
            min_label_count: 1,
            min_label_source_count: 1,
            max_average_absolute_error_micros: 500_000,
            promotable: true,
            reason_codes: Vec::new(),
            report_hash: "sha256:ranking-calibration-report-beta".to_string(),
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
        })
        .await
        .expect("upsert beta ranking calibration run with same id");

    let mut reason_counts = BTreeMap::new();
    reason_counts.insert("insufficient_labels".to_string(), 1);
    let worker_run_id = Uuid::new_v4();
    let worker_run = backend
        .upsert_trace_ranking_worker_run(TraceRankingWorkerRunWrite {
            tenant_id: tenant_alpha.clone(),
            ranking_worker_run_id: worker_run_id,
            run_kind: TraceRankingWorkerRunKind::ModelPromotion,
            status: TraceRankingWorkerRunStatus::Completed,
            dry_run: false,
            reason_hash: "sha256:ranking-worker-run-reason".to_string(),
            model_version: Some(model.model_version.clone()),
            target_use: Some("model_training".to_string()),
            policy_version: Some("trace-credit-policy-v2".to_string()),
            limit: 10,
            checked_count: 2,
            succeeded_count: 1,
            skipped_existing_count: 0,
            skipped_model_risk_count: 0,
            skipped_ineligible_count: 1,
            pending_after_count: 1,
            result_refs: vec![format!("ranking_model:{}", model.model_version)],
            reason_counts,
            actor_principal_ref: "principal:ranker-worker".to_string(),
            created_at: Utc::now(),
            completed_at: Some(Utc::now()),
            last_error_hash: None,
        })
        .await
        .expect("upsert ranking worker run");
    assert_eq!(worker_run.ranking_worker_run_id, worker_run_id);
    assert_eq!(
        worker_run.run_kind,
        TraceRankingWorkerRunKind::ModelPromotion
    );
    assert_eq!(worker_run.status, TraceRankingWorkerRunStatus::Completed);
    assert_eq!(worker_run.succeeded_count, 1);
    assert!(worker_run.completed_at.is_some());
    assert_eq!(
        worker_run.result_refs,
        vec![format!("ranking_model:{}", model.model_version)]
    );
    assert_eq!(
        worker_run.reason_counts.get("insufficient_labels"),
        Some(&1)
    );

    let mut beta_reason_counts = BTreeMap::new();
    beta_reason_counts.insert("beta_pending".to_string(), 1);
    backend
        .upsert_trace_ranking_worker_run(TraceRankingWorkerRunWrite {
            tenant_id: tenant_beta.clone(),
            ranking_worker_run_id: worker_run_id,
            run_kind: TraceRankingWorkerRunKind::ModelPromotion,
            status: TraceRankingWorkerRunStatus::Running,
            dry_run: false,
            reason_hash: "sha256:ranking-worker-run-reason-beta".to_string(),
            model_version: Some(model.model_version.clone()),
            target_use: Some("model_training".to_string()),
            policy_version: Some("trace-credit-policy-v2".to_string()),
            limit: 10,
            checked_count: 1,
            succeeded_count: 0,
            skipped_existing_count: 0,
            skipped_model_risk_count: 0,
            skipped_ineligible_count: 1,
            pending_after_count: 1,
            result_refs: vec![format!("ranking_model:{}", model.model_version)],
            reason_counts: beta_reason_counts,
            actor_principal_ref: "principal:ranker-worker-beta".to_string(),
            created_at: Utc::now(),
            completed_at: None,
            last_error_hash: None,
        })
        .await
        .expect("upsert beta ranking worker run with same id");

    let alpha_models = backend
        .list_trace_ranking_model_versions(&tenant_alpha)
        .await
        .expect("list alpha ranking models");
    let alpha_calibration_datasets = backend
        .list_trace_ranking_calibration_datasets(&tenant_alpha)
        .await
        .expect("list alpha ranking calibration datasets");
    let alpha_features = backend
        .list_trace_ranking_features(&tenant_alpha)
        .await
        .expect("list alpha ranking features");
    let alpha_predictions = backend
        .list_trace_ranking_predictions(&tenant_alpha)
        .await
        .expect("list alpha ranking predictions");
    let alpha_labels = backend
        .list_trace_ranking_labels(&tenant_alpha)
        .await
        .expect("list alpha ranking labels");
    let alpha_preference_labels = backend
        .list_trace_ranking_preference_labels(&tenant_alpha)
        .await
        .expect("list alpha ranking preference labels");
    let alpha_calibration_runs = backend
        .list_trace_ranking_calibration_runs(&tenant_alpha)
        .await
        .expect("list alpha ranking calibration runs");
    let alpha_worker_runs = backend
        .list_trace_ranking_worker_runs(&tenant_alpha)
        .await
        .expect("list alpha ranking worker runs");
    assert_eq!(alpha_models.len(), 1);
    assert_eq!(alpha_models[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_models[0].model_version, model.model_version);
    assert_eq!(
        alpha_models[0].model_artifact_hash.as_str(),
        "sha256:model-artifact"
    );
    assert_eq!(alpha_calibration_datasets.len(), 1);
    assert_eq!(alpha_calibration_datasets[0].tenant_id, tenant_alpha);
    assert_eq!(
        alpha_calibration_datasets[0].source_manifest_hash.as_str(),
        "sha256:calibration-source-manifest"
    );
    assert_eq!(alpha_features.len(), 1);
    assert_eq!(alpha_features[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_features[0].ranking_feature_id, feature_id);
    assert_eq!(
        alpha_features[0].feature_vector_hash.as_str(),
        "sha256:feature-vector"
    );
    assert_eq!(alpha_predictions.len(), 1);
    assert_eq!(alpha_predictions[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_predictions[0].ranking_prediction_id, prediction_id);
    assert_eq!(alpha_predictions[0].settlement_score_micros, 2_175_000);
    assert_eq!(alpha_labels.len(), 1);
    assert_eq!(alpha_labels[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_labels[0].ranking_label_id, label.ranking_label_id);
    assert_eq!(alpha_labels[0].utility_delta_micros, 2_500_000);
    assert_eq!(alpha_preference_labels.len(), 1);
    assert_eq!(alpha_preference_labels[0].tenant_id, tenant_alpha);
    assert_eq!(
        alpha_preference_labels[0].preference_label_id,
        preference_label.preference_label_id
    );
    assert_eq!(
        alpha_preference_labels[0].preference_strength_micros,
        850_000
    );
    assert_eq!(alpha_calibration_runs.len(), 1);
    assert_eq!(alpha_calibration_runs[0].tenant_id, tenant_alpha);
    assert_eq!(
        alpha_calibration_runs[0].calibration_run_id,
        calibration_run_id
    );
    assert_eq!(
        alpha_calibration_runs[0].report_hash.as_str(),
        "sha256:ranking-calibration-report"
    );
    assert_eq!(alpha_worker_runs.len(), 1);
    assert_eq!(alpha_worker_runs[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_worker_runs[0].ranking_worker_run_id, worker_run_id);
    assert_eq!(
        alpha_worker_runs[0].status,
        TraceRankingWorkerRunStatus::Completed
    );

    let beta_models = backend
        .list_trace_ranking_model_versions(&tenant_beta)
        .await
        .expect("list beta ranking models");
    let beta_calibration_datasets = backend
        .list_trace_ranking_calibration_datasets(&tenant_beta)
        .await
        .expect("list beta ranking calibration datasets");
    let beta_features = backend
        .list_trace_ranking_features(&tenant_beta)
        .await
        .expect("list beta ranking features");
    let beta_predictions = backend
        .list_trace_ranking_predictions(&tenant_beta)
        .await
        .expect("list beta ranking predictions");
    let beta_labels = backend
        .list_trace_ranking_labels(&tenant_beta)
        .await
        .expect("list beta ranking labels");
    let beta_preference_labels = backend
        .list_trace_ranking_preference_labels(&tenant_beta)
        .await
        .expect("list beta ranking preference labels");
    let beta_calibration_runs = backend
        .list_trace_ranking_calibration_runs(&tenant_beta)
        .await
        .expect("list beta ranking calibration runs");
    let beta_worker_runs = backend
        .list_trace_ranking_worker_runs(&tenant_beta)
        .await
        .expect("list beta ranking worker runs");
    assert_eq!(beta_models.len(), 1);
    assert_eq!(beta_models[0].tenant_id, tenant_beta);
    assert_eq!(beta_models[0].model_version, model.model_version);
    assert_eq!(
        beta_models[0].model_artifact_hash.as_str(),
        "sha256:model-artifact-beta"
    );
    assert_eq!(beta_calibration_datasets.len(), 1);
    assert_eq!(beta_calibration_datasets[0].tenant_id, tenant_beta);
    assert_eq!(
        beta_calibration_datasets[0].source_manifest_hash.as_str(),
        "sha256:calibration-source-manifest-beta"
    );
    assert_eq!(beta_features.len(), 1);
    assert_eq!(beta_features[0].tenant_id, tenant_beta);
    assert_eq!(beta_features[0].ranking_feature_id, feature_id);
    assert_eq!(
        beta_features[0].feature_vector_hash.as_str(),
        "sha256:feature-vector-beta"
    );
    assert_eq!(beta_predictions.len(), 1);
    assert_eq!(beta_predictions[0].tenant_id, tenant_beta);
    assert_eq!(beta_predictions[0].ranking_prediction_id, prediction_id);
    assert_eq!(beta_predictions[0].settlement_score_micros, 1_775_000);
    assert_eq!(beta_labels.len(), 1);
    assert_eq!(beta_labels[0].tenant_id, tenant_beta);
    assert_eq!(beta_labels[0].ranking_label_id, label.ranking_label_id);
    assert_eq!(beta_labels[0].utility_delta_micros, 1_900_000);
    assert_eq!(beta_preference_labels.len(), 1);
    assert_eq!(beta_preference_labels[0].tenant_id, tenant_beta);
    assert_eq!(
        beta_preference_labels[0].preference_label_id,
        preference_label.preference_label_id
    );
    assert_eq!(
        beta_preference_labels[0].preference_strength_micros,
        650_000
    );
    assert_eq!(beta_calibration_runs.len(), 1);
    assert_eq!(beta_calibration_runs[0].tenant_id, tenant_beta);
    assert_eq!(
        beta_calibration_runs[0].calibration_run_id,
        calibration_run_id
    );
    assert_eq!(
        beta_calibration_runs[0].report_hash.as_str(),
        "sha256:ranking-calibration-report-beta"
    );
    assert_eq!(beta_worker_runs.len(), 1);
    assert_eq!(beta_worker_runs[0].tenant_id, tenant_beta);
    assert_eq!(beta_worker_runs[0].ranking_worker_run_id, worker_run_id);
    assert_eq!(
        beta_worker_runs[0].status,
        TraceRankingWorkerRunStatus::Running,
        "ranking worker-run status must stay tenant scoped even when ids overlap"
    );

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_round_trips_tenant_scoped_credit_settlement_control_plane() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-settlement-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-settlement-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();
    for tenant_id in [&tenant_alpha, &tenant_beta] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        submission.allowed_uses = vec!["ranking_model_training".to_string()];
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert settlement source submission");
    }

    let credit_event_id = Uuid::new_v4();
    let attestation_id = Uuid::new_v4();
    let hold_id = Uuid::new_v4();
    let settlement_batch_id = Uuid::new_v4();
    let near_outbox_id = Uuid::new_v4();
    let account_near_outbox_id = Uuid::new_v4();
    let ranking_calibration_run_id = Uuid::new_v4();
    let tenant_cases = [
        (
            &tenant_alpha,
            "alpha",
            "principal:settlement-alpha-account",
            "sha256:settlement-alpha-account",
            "sha256:settlement-alpha-attestation-evidence",
            "sha256:settlement-alpha-attestation-ref",
            "sha256:settlement-alpha-hold-reason",
            "sha256:settlement-alpha-reason",
            "sha256:settlement-alpha-source-list",
            "sha256:settlement-alpha-near-call",
            1_250_000,
        ),
        (
            &tenant_beta,
            "beta",
            "principal:settlement-beta-account",
            "sha256:settlement-beta-account",
            "sha256:settlement-beta-attestation-evidence",
            "sha256:settlement-beta-attestation-ref",
            "sha256:settlement-beta-hold-reason",
            "sha256:settlement-beta-reason",
            "sha256:settlement-beta-source-list",
            "sha256:settlement-beta-near-call",
            2_500_000,
        ),
    ];

    for (
        tenant_id,
        label,
        account_ref,
        account_hash,
        evidence_hash,
        external_ref_hash,
        hold_reason_hash,
        settlement_reason_hash,
        source_list_hash,
        idempotency_key,
        settled_micros,
    ) in tenant_cases
    {
        backend
            .append_trace_credit_event(TraceCreditEventWrite {
                credit_event_id,
                tenant_id: tenant_id.clone(),
                submission_id,
                trace_id,
                credit_account_ref: account_ref.to_string(),
                event_type: TraceCreditEventType::RankingUtility,
                points_delta: "1.250000".to_string(),
                reason: format!("ranking settlement control-plane test {label}"),
                external_ref: Some(format!("ranker:settlement-control-plane:{label}")),
                actor_principal_ref: "principal:ranker-worker".to_string(),
                actor_role: "utility_worker".to_string(),
                settlement_state: TraceCreditSettlementState::Pending,
                witness_provenance_class: None,
            })
            .await
            .expect("insert tenant settlement source credit event");

        let attestation = backend
            .upsert_trace_utility_attestation(TraceUtilityAttestationWrite {
                tenant_id: tenant_id.clone(),
                attestation_id,
                event_type: TraceCreditEventType::RankingUtility,
                use_category: "ranking".to_string(),
                policy_version: "trace-credit-policy-v3".to_string(),
                evidence_hash: evidence_hash.to_string(),
                external_ref_hash: external_ref_hash.to_string(),
                source_submission_ids: vec![submission_id],
                actor_principal_ref: "principal:ranker-worker".to_string(),
            })
            .await
            .expect("upsert tenant utility attestation");
        assert_eq!(attestation.tenant_id, *tenant_id);
        assert_eq!(attestation.attestation_id, attestation_id);
        assert_eq!(attestation.evidence_hash, evidence_hash);

        let hold = backend
            .upsert_trace_credit_hold(TraceCreditHoldWrite {
                tenant_id: tenant_id.clone(),
                hold_id,
                credit_account_ref: account_ref.to_string(),
                credit_account_hash: account_hash.to_string(),
                reason: TraceCreditHoldReason::AttestationDispute,
                reason_hash: hold_reason_hash.to_string(),
                actor_principal_ref: "principal:admin".to_string(),
                released_at: None,
            })
            .await
            .expect("upsert tenant credit hold");
        assert_eq!(hold.tenant_id, *tenant_id);
        assert_eq!(hold.hold_id, hold_id);
        assert_eq!(hold.credit_account_hash, account_hash);

        let settlement = backend
            .upsert_trace_credit_settlement_batch(TraceCreditSettlementBatchWrite {
                tenant_id: tenant_id.clone(),
                settlement_batch_id,
                policy_version: "trace-credit-policy-v3".to_string(),
                status: TraceCreditSettlementBatchStatus::Finalized,
                reason_hash: settlement_reason_hash.to_string(),
                issuer_approval_evidence_hash: Some(format!(
                    "sha256:settlement-{label}-issuer-approval"
                )),
                source_credit_event_ids: vec![credit_event_id],
                source_submission_ids: vec![submission_id],
                source_list_hash: source_list_hash.to_string(),
                settled_credit_points: "1.250000".to_string(),
                settled_credit_micros: settled_micros,
                line_items: vec![TraceCreditAccountSettlementLineItem {
                    credit_account_ref: account_ref.to_string(),
                    credit_account_hash: account_hash.to_string(),
                    settled_credit_delta_micros: settled_micros,
                    source_credit_event_ids: vec![credit_event_id],
                    source_submission_ids: vec![submission_id],
                    source_list_hash: source_list_hash.to_string(),
                    near_status: TraceCreditSettlementNearStatus::Pending,
                    near_outbox_id: Some(near_outbox_id),
                    near_payout_hold_reason: None,
                }],
                near_contract_id: Some("trace-credits.testnet".to_string()),
                ranking_model_version: Some("trace-ranker-settlement-v3".to_string()),
                ranking_target_use: Some("ranking_model_training".to_string()),
                ranking_calibration_run_id: Some(ranking_calibration_run_id),
                ranking_calibration_report_hash: Some(format!(
                    "sha256:settlement-{label}-calibration-report"
                )),
                ranking_calibration_joined_evidence_hash: Some(format!(
                    "sha256:settlement-{label}-calibration-joined-evidence"
                )),
                ranking_credit_events_excluded_count: 0,
                ranking_credit_events_excluded_reason_counts: BTreeMap::from([(
                    format!("missing_prediction_ref_{label}"),
                    1,
                )]),
                actor_principal_ref: "principal:admin".to_string(),
            })
            .await
            .expect("upsert tenant settlement batch");
        assert_eq!(settlement.tenant_id, *tenant_id);
        assert_eq!(settlement.settlement_batch_id, settlement_batch_id);
        assert_eq!(settlement.source_list_hash, source_list_hash);
        assert_eq!(settlement.line_items.len(), 1);
        assert_eq!(settlement.line_items[0].credit_account_hash, account_hash);
        assert_eq!(
            settlement.ranking_model_version.as_deref(),
            Some("trace-ranker-settlement-v3")
        );
        assert_eq!(
            settlement.issuer_approval_evidence_hash.as_deref(),
            Some(format!("sha256:settlement-{label}-issuer-approval").as_str())
        );
        assert_eq!(
            settlement
                .ranking_calibration_joined_evidence_hash
                .as_deref(),
            Some(format!("sha256:settlement-{label}-calibration-joined-evidence").as_str())
        );
        assert_eq!(
            settlement
                .ranking_credit_events_excluded_reason_counts
                .get(format!("missing_prediction_ref_{label}").as_str()),
            Some(&1)
        );

        let near_item = backend
            .upsert_trace_near_credit_outbox_item(TraceNearCreditOutboxItemWrite {
                tenant_id: tenant_id.clone(),
                near_outbox_id,
                settlement_batch_id,
                credit_account_hash: account_hash.to_string(),
                near_call_json: serde_json::json!({
                    "contract_id": "trace-credits.testnet",
                    "method_name": "settle_credit_receipt",
                    "args": {
                        "settlement_batch_id": settlement_batch_id,
                        "credit_account_hash": account_hash
                    },
                    "idempotency_key": idempotency_key
                }),
                status: TraceCreditSettlementNearStatus::Pending,
                payout_near_account_id: Some(format!("{label}.near")),
            })
            .await
            .expect("upsert tenant NEAR outbox item");
        assert_eq!(near_item.tenant_id, *tenant_id);
        assert_eq!(near_item.near_outbox_id, near_outbox_id);
        assert_eq!(near_item.credit_account_hash, account_hash);
        assert_eq!(near_item.status, TraceCreditSettlementNearStatus::Pending);
        assert_eq!(
            near_item.payout_near_account_id,
            Some(format!("{label}.near")),
            "settlement outbox round-trips the designated payout near account id"
        );

        let account_near_item = backend
            .upsert_trace_near_credit_outbox_item(TraceNearCreditOutboxItemWrite {
                tenant_id: tenant_id.clone(),
                near_outbox_id: account_near_outbox_id,
                settlement_batch_id: hold_id,
                credit_account_hash: account_hash.to_string(),
                near_call_json: serde_json::json!({
                    "contract_id": "trace-credits.testnet",
                    "method_name": "freeze_credit_account",
                    "args": {
                        "credit_account_hash": account_hash,
                        "reason_hash": hold_reason_hash
                    },
                    "idempotency_key": format!("sha256:{label}-hold-freeze")
                }),
                status: TraceCreditSettlementNearStatus::Pending,
                payout_near_account_id: None,
            })
            .await
            .expect("upsert tenant NEAR account freeze outbox item");
        assert_eq!(account_near_item.tenant_id, *tenant_id);
        assert_eq!(account_near_item.near_outbox_id, account_near_outbox_id);
        assert_eq!(account_near_item.settlement_batch_id, hold_id);
        assert_eq!(account_near_item.credit_account_hash, account_hash);
        assert_eq!(
            account_near_item.status,
            TraceCreditSettlementNearStatus::Pending
        );
        assert_eq!(
            account_near_item.payout_near_account_id, None,
            "account freeze outbox carries no payout target"
        );
    }

    let updated = backend
        .update_trace_near_credit_outbox_status(
            &tenant_alpha,
            near_outbox_id,
            TraceCreditSettlementNearStatus::Submitted,
            Some(TEST_NEAR_TX_HASH.to_string()),
            None,
            None,
        )
        .await
        .expect("update NEAR outbox item")
        .expect("updated item exists");
    assert_eq!(updated.status, TraceCreditSettlementNearStatus::Submitted);
    assert_eq!(
        updated.near_transaction_hash.as_deref(),
        Some(TEST_NEAR_TX_HASH)
    );
    assert!(updated.submitted_at.is_some());
    assert!(updated.last_error_hash.is_none());

    let submitted_with_error = backend
        .update_trace_near_credit_outbox_status(
            &tenant_alpha,
            near_outbox_id,
            TraceCreditSettlementNearStatus::Submitted,
            Some(TEST_NEAR_TX_HASH.to_string()),
            Some("sha256:near-confirmation-mismatch".to_string()),
            None,
        )
        .await
        .expect("update submitted NEAR outbox item with confirmation error")
        .expect("submitted item exists");
    assert_eq!(
        submitted_with_error.status,
        TraceCreditSettlementNearStatus::Submitted
    );
    assert_eq!(
        submitted_with_error.near_transaction_hash.as_deref(),
        Some(TEST_NEAR_TX_HASH)
    );
    assert_eq!(
        submitted_with_error.last_error_hash.as_deref(),
        Some("sha256:near-confirmation-mismatch")
    );

    let account_updated = backend
        .update_trace_near_credit_outbox_status(
            &tenant_alpha,
            account_near_outbox_id,
            TraceCreditSettlementNearStatus::Submitted,
            Some(TEST_NEAR_TX_HASH.to_string()),
            None,
            None,
        )
        .await
        .expect("update NEAR account outbox item")
        .expect("updated account item exists");
    assert_eq!(
        account_updated.status,
        TraceCreditSettlementNearStatus::Submitted
    );
    assert_eq!(
        account_updated.near_transaction_hash.as_deref(),
        Some(TEST_NEAR_TX_HASH)
    );

    let alpha_events = backend
        .list_trace_credit_events(&tenant_alpha)
        .await
        .expect("list alpha credit events");
    assert_eq!(alpha_events.len(), 1);
    assert_eq!(alpha_events[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_events[0].credit_event_id, credit_event_id);
    assert_eq!(
        alpha_events[0].credit_account_ref,
        "principal:settlement-alpha-account"
    );

    let beta_events = backend
        .list_trace_credit_events(&tenant_beta)
        .await
        .expect("list beta credit events");
    assert_eq!(beta_events.len(), 1);
    assert_eq!(beta_events[0].tenant_id, tenant_beta);
    assert_eq!(beta_events[0].credit_event_id, credit_event_id);
    assert_eq!(
        beta_events[0].credit_account_ref,
        "principal:settlement-beta-account"
    );

    let alpha_attestations = backend
        .list_trace_utility_attestations(&tenant_alpha)
        .await
        .expect("list alpha attestations");
    assert_eq!(alpha_attestations.len(), 1);
    assert_eq!(alpha_attestations[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_attestations[0].attestation_id, attestation_id);
    assert_eq!(
        alpha_attestations[0].evidence_hash,
        "sha256:settlement-alpha-attestation-evidence"
    );

    let beta_attestations = backend
        .list_trace_utility_attestations(&tenant_beta)
        .await
        .expect("list beta attestations");
    assert_eq!(beta_attestations.len(), 1);
    assert_eq!(beta_attestations[0].tenant_id, tenant_beta);
    assert_eq!(beta_attestations[0].attestation_id, attestation_id);
    assert_eq!(
        beta_attestations[0].evidence_hash,
        "sha256:settlement-beta-attestation-evidence"
    );

    let alpha_holds = backend
        .list_trace_credit_holds(&tenant_alpha)
        .await
        .expect("list alpha holds");
    assert_eq!(alpha_holds.len(), 1);
    assert_eq!(alpha_holds[0].tenant_id, tenant_alpha);
    assert_eq!(alpha_holds[0].hold_id, hold_id);
    assert_eq!(
        alpha_holds[0].credit_account_hash,
        "sha256:settlement-alpha-account"
    );

    let beta_holds = backend
        .list_trace_credit_holds(&tenant_beta)
        .await
        .expect("list beta holds");
    assert_eq!(beta_holds.len(), 1);
    assert_eq!(beta_holds[0].tenant_id, tenant_beta);
    assert_eq!(beta_holds[0].hold_id, hold_id);
    assert_eq!(
        beta_holds[0].credit_account_hash,
        "sha256:settlement-beta-account"
    );

    let alpha_settlements = backend
        .list_trace_credit_settlement_batches(&tenant_alpha)
        .await
        .expect("list alpha settlement batches");
    assert_eq!(alpha_settlements.len(), 1);
    assert_eq!(alpha_settlements[0].tenant_id, tenant_alpha);
    assert_eq!(
        alpha_settlements[0].settlement_batch_id,
        settlement_batch_id
    );
    assert_eq!(
        alpha_settlements[0].source_list_hash,
        "sha256:settlement-alpha-source-list"
    );
    assert_eq!(
        alpha_settlements[0].line_items[0].credit_account_hash,
        "sha256:settlement-alpha-account"
    );

    let beta_settlements = backend
        .list_trace_credit_settlement_batches(&tenant_beta)
        .await
        .expect("list beta settlement batches");
    assert_eq!(beta_settlements.len(), 1);
    assert_eq!(beta_settlements[0].tenant_id, tenant_beta);
    assert_eq!(beta_settlements[0].settlement_batch_id, settlement_batch_id);
    assert_eq!(
        beta_settlements[0].source_list_hash,
        "sha256:settlement-beta-source-list"
    );
    assert_eq!(
        beta_settlements[0].line_items[0].credit_account_hash,
        "sha256:settlement-beta-account"
    );

    let alpha_near = backend
        .list_trace_near_credit_outbox_items(&tenant_alpha)
        .await
        .expect("list alpha NEAR outbox");
    assert_eq!(alpha_near.len(), 2);
    let alpha_settlement_near = alpha_near
        .iter()
        .find(|item| item.near_outbox_id == near_outbox_id)
        .expect("alpha settlement NEAR item exists");
    assert_eq!(alpha_settlement_near.tenant_id, tenant_alpha);
    assert_eq!(
        alpha_settlement_near.status,
        TraceCreditSettlementNearStatus::Submitted
    );
    assert_eq!(
        alpha_settlement_near.near_transaction_hash.as_deref(),
        Some(TEST_NEAR_TX_HASH)
    );
    assert_eq!(
        alpha_settlement_near.near_call_json["idempotency_key"].as_str(),
        Some("sha256:settlement-alpha-near-call")
    );
    let alpha_account_near = alpha_near
        .iter()
        .find(|item| item.near_outbox_id == account_near_outbox_id)
        .expect("alpha account NEAR item exists");
    assert_eq!(alpha_account_near.settlement_batch_id, hold_id);
    assert_eq!(
        alpha_account_near.near_call_json["method_name"].as_str(),
        Some("freeze_credit_account")
    );
    assert_eq!(
        alpha_account_near.status,
        TraceCreditSettlementNearStatus::Submitted
    );

    let beta_near = backend
        .list_trace_near_credit_outbox_items(&tenant_beta)
        .await
        .expect("list beta NEAR outbox");
    assert_eq!(beta_near.len(), 2);
    let beta_settlement_near = beta_near
        .iter()
        .find(|item| item.near_outbox_id == near_outbox_id)
        .expect("beta settlement NEAR item exists");
    assert_eq!(beta_settlement_near.tenant_id, tenant_beta);
    assert_eq!(
        beta_settlement_near.status,
        TraceCreditSettlementNearStatus::Pending
    );
    assert_eq!(beta_settlement_near.near_transaction_hash, None);
    assert_eq!(
        beta_settlement_near.near_call_json["idempotency_key"].as_str(),
        Some("sha256:settlement-beta-near-call")
    );
    let beta_account_near = beta_near
        .iter()
        .find(|item| item.near_outbox_id == account_near_outbox_id)
        .expect("beta account NEAR item exists");
    assert_eq!(beta_account_near.settlement_batch_id, hold_id);
    assert_eq!(
        beta_account_near.near_call_json["method_name"].as_str(),
        Some("freeze_credit_account")
    );
    assert_eq!(
        beta_account_near.status,
        TraceCreditSettlementNearStatus::Pending
    );

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

fn sample_tenant_access_grant(
    tenant_id: &str,
    grant_id: Uuid,
    principal_ref: &str,
    issued_at: chrono::DateTime<Utc>,
    expires_at: Option<chrono::DateTime<Utc>>,
    marker: &str,
) -> TraceTenantAccessGrantWrite {
    let mut metadata = BTreeMap::new();
    metadata.insert("marker".to_string(), marker.to_string());
    TraceTenantAccessGrantWrite {
        tenant_id: tenant_id.to_string(),
        grant_id,
        principal_ref: principal_ref.to_string(),
        role: TraceTenantAccessGrantRole::RetentionWorker,
        status: TraceTenantAccessGrantStatus::Active,
        allowed_consent_scopes: vec!["training_allowed".to_string()],
        allowed_uses: vec!["training".to_string()],
        issuer: Some(format!("issuer:{marker}")),
        audience: Some("trace-commons".to_string()),
        subject: Some(principal_ref.to_string()),
        issued_at,
        expires_at,
        revoked_at: None,
        created_by_principal_ref: Some(format!("principal:{marker}-admin")),
        revoked_by_principal_ref: None,
        reason: Some(format!("grant {marker}")),
        metadata,
    }
}

#[tokio::test]
async fn pg_store_list_active_grants_filters_expired_and_is_tenant_scoped() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-active-grants-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-active-grants-beta-{}", Uuid::new_v4());
    let principal = "principal:shared-worker";

    let now = Utc::now();
    let issued_at = now - chrono::Duration::hours(2);
    let expired_at = now - chrono::Duration::minutes(30);
    let still_valid = now + chrono::Duration::hours(1);

    let active_grant_id = Uuid::new_v4();
    let expired_grant_id = Uuid::new_v4();

    backend
        .upsert_trace_tenant_access_grant(sample_tenant_access_grant(
            &tenant_alpha,
            active_grant_id,
            principal,
            issued_at,
            Some(still_valid),
            "alpha-active",
        ))
        .await
        .expect("upsert alpha active grant");
    backend
        .upsert_trace_tenant_access_grant(sample_tenant_access_grant(
            &tenant_alpha,
            expired_grant_id,
            principal,
            issued_at,
            Some(expired_at),
            "alpha-expired",
        ))
        .await
        .expect("upsert alpha expired grant");

    let beta_grant_id = Uuid::new_v4();
    backend
        .upsert_trace_tenant_access_grant(sample_tenant_access_grant(
            &tenant_beta,
            beta_grant_id,
            principal,
            issued_at,
            Some(still_valid),
            "beta-active",
        ))
        .await
        .expect("upsert beta active grant");

    let alpha_active = backend
        .list_active_trace_tenant_access_grants_for_principal(&tenant_alpha, principal, now)
        .await
        .expect("list alpha active grants");
    assert_eq!(alpha_active.len(), 1, "only non-expired grant should match");
    assert_eq!(alpha_active[0].grant_id, active_grant_id);
    assert_eq!(
        alpha_active[0].metadata.get("marker"),
        Some(&"alpha-active".to_string())
    );

    let beta_active = backend
        .list_active_trace_tenant_access_grants_for_principal(&tenant_beta, principal, now)
        .await
        .expect("list beta active grants");
    assert_eq!(beta_active.len(), 1);
    assert_eq!(beta_active[0].grant_id, beta_grant_id);
    assert_eq!(beta_active[0].tenant_id, tenant_beta);

    let other = backend
        .list_active_trace_tenant_access_grants_for_principal(
            &tenant_alpha,
            "principal:unrelated",
            now,
        )
        .await
        .expect("list unrelated principal");
    assert!(other.is_empty());

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_update_trace_submission_status_drives_transitions_and_audit() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-submission-status-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    backend
        .update_trace_submission_status(
            &tenant_id,
            submission_id,
            TraceCorpusStatus::Quarantined,
            "principal:reviewer",
            Some("needs_review"),
        )
        .await
        .expect("transition to quarantined");

    let after_quarantine = backend
        .get_trace_submission(&tenant_id, submission_id)
        .await
        .expect("get submission after quarantine")
        .expect("submission exists");
    assert_eq!(after_quarantine.status, TraceCorpusStatus::Quarantined);

    backend
        .update_trace_submission_status(
            &tenant_id,
            submission_id,
            TraceCorpusStatus::Rejected,
            "principal:reviewer",
            Some("policy_violation"),
        )
        .await
        .expect("transition to rejected");

    let after_reject = backend
        .get_trace_submission(&tenant_id, submission_id)
        .await
        .expect("get submission after rejection")
        .expect("submission exists");
    assert_eq!(after_reject.status, TraceCorpusStatus::Rejected);

    // Each status update emits an audit row via the store; both transitions
    // map to `Review` per audit_action_for_status, so we expect at least two
    // such events in the recent audit feed.
    let recent_audit = backend
        .list_recent_trace_audit_events(&tenant_id, 10)
        .await
        .expect("list recent audit events");
    let review_events: Vec<_> = recent_audit
        .iter()
        .filter(|event| {
            event.submission_id == Some(submission_id) && event.action == TraceAuditAction::Review
        })
        .collect();
    assert!(
        review_events.len() >= 2,
        "expected at least two review audit events, got {recent_audit:?}"
    );

    // Tenant scoping: another tenant with the same submission_id is unaffected.
    let other_tenant = format!("pg-submission-status-other-{}", Uuid::new_v4());
    backend
        .upsert_trace_submission(sample_submission(&other_tenant, submission_id))
        .await
        .expect("insert other-tenant submission with overlapping id");
    let other = backend
        .get_trace_submission(&other_tenant, submission_id)
        .await
        .expect("get other-tenant submission")
        .expect("exists");
    assert_eq!(
        other.status,
        TraceCorpusStatus::Accepted,
        "status updates on tenant A must not leak to tenant B with the same submission id"
    );

    cleanup_tenant(&backend, &tenant_id).await;
    cleanup_tenant(&backend, &other_tenant).await;
}

#[tokio::test]
async fn pg_store_get_latest_active_trace_object_ref_skips_invalidated() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-latest-object-ref-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-latest-object-ref-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();

    for tenant_id in [&tenant_alpha, &tenant_beta] {
        backend
            .upsert_trace_submission(sample_submission(tenant_id, submission_id))
            .await
            .expect("insert submission for latest-object-ref test");
    }

    let first_ref_id = Uuid::new_v4();
    backend
        .append_trace_object_ref(TraceObjectRefWrite {
            tenant_id: tenant_alpha.clone(),
            object_ref_id: first_ref_id,
            submission_id,
            artifact_kind: TraceObjectArtifactKind::RescrubbedEnvelope,
            object_store: "trace_commons_file_store".to_string(),
            object_key: format!("{tenant_alpha}/canonical/first.json"),
            content_sha256: "sha256:first-canonical".to_string(),
            encryption_key_ref: format!("tenant:{tenant_alpha}"),
            size_bytes: 64,
            compression: None,
            created_by_job_id: None,
        })
        .await
        .expect("append first object ref");

    // Invalidate the first ref so it is no longer active. The test assumes
    // `get_latest_active_trace_object_ref` filters on `invalidated_at IS NULL`
    // (matches current implementation).
    backend
        .invalidate_trace_submission_artifacts(
            &tenant_alpha,
            submission_id,
            TraceDerivedStatus::Superseded,
        )
        .await
        .expect("invalidate first ref");

    let later_ref_id = Uuid::new_v4();
    backend
        .append_trace_object_ref(TraceObjectRefWrite {
            tenant_id: tenant_alpha.clone(),
            object_ref_id: later_ref_id,
            submission_id,
            artifact_kind: TraceObjectArtifactKind::RescrubbedEnvelope,
            object_store: "trace_commons_file_store".to_string(),
            object_key: format!("{tenant_alpha}/canonical/later.json"),
            content_sha256: "sha256:later-canonical".to_string(),
            encryption_key_ref: format!("tenant:{tenant_alpha}"),
            size_bytes: 96,
            compression: None,
            created_by_job_id: None,
        })
        .await
        .expect("append later object ref");

    // Different artifact kind on the same submission must not be returned.
    backend
        .append_trace_object_ref(TraceObjectRefWrite {
            tenant_id: tenant_alpha.clone(),
            object_ref_id: Uuid::new_v4(),
            submission_id,
            artifact_kind: TraceObjectArtifactKind::BenchmarkArtifact,
            object_store: "trace_commons_file_store".to_string(),
            object_key: format!("{tenant_alpha}/benchmark/other.json"),
            content_sha256: "sha256:benchmark-other".to_string(),
            encryption_key_ref: format!("tenant:{tenant_alpha}"),
            size_bytes: 128,
            compression: None,
            created_by_job_id: None,
        })
        .await
        .expect("append unrelated artifact ref");

    // Beta: an overlapping object_ref_id under a different tenant must not leak.
    backend
        .append_trace_object_ref(TraceObjectRefWrite {
            tenant_id: tenant_beta.clone(),
            object_ref_id: later_ref_id,
            submission_id,
            artifact_kind: TraceObjectArtifactKind::RescrubbedEnvelope,
            object_store: "trace_commons_file_store".to_string(),
            object_key: format!("{tenant_beta}/canonical/later.json"),
            content_sha256: "sha256:beta-canonical".to_string(),
            encryption_key_ref: format!("tenant:{tenant_beta}"),
            size_bytes: 96,
            compression: None,
            created_by_job_id: None,
        })
        .await
        .expect("append beta object ref with overlapping id");

    let alpha_latest = backend
        .get_latest_active_trace_object_ref(
            &tenant_alpha,
            submission_id,
            TraceObjectArtifactKind::RescrubbedEnvelope,
        )
        .await
        .expect("get latest alpha object ref")
        .expect("a non-invalidated ref exists");
    assert_eq!(alpha_latest.object_ref_id, later_ref_id);
    assert_eq!(alpha_latest.tenant_id, tenant_alpha);
    assert_eq!(alpha_latest.content_sha256, "sha256:later-canonical");

    let beta_latest = backend
        .get_latest_active_trace_object_ref(
            &tenant_beta,
            submission_id,
            TraceObjectArtifactKind::RescrubbedEnvelope,
        )
        .await
        .expect("get latest beta object ref")
        .expect("beta ref exists");
    assert_eq!(beta_latest.tenant_id, tenant_beta);
    assert_eq!(beta_latest.content_sha256, "sha256:beta-canonical");

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_list_recent_trace_audit_events_returns_limit_in_descending_order() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-recent-audit-{}", Uuid::new_v4());
    let other_tenant = format!("pg-recent-audit-other-{}", Uuid::new_v4());

    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert tenant submission");
    backend
        .upsert_trace_submission(sample_submission(&other_tenant, submission_id))
        .await
        .expect("insert other-tenant submission");

    // Insert 12 audit events for the target tenant; with limit=10 we expect
    // exactly 10 returned in audit_sequence DESC order (most recent first).
    let total = 12usize;
    let mut inserted_ids = Vec::with_capacity(total);
    // The store enforces the audit hash chain: every append after the first has
    // to name its predecessor. Passing None throughout reads as "genesis" and is
    // correctly refused from the second row on.
    let mut previous_event_hash: Option<String> = None;
    for idx in 0..total {
        let audit_event_id = Uuid::new_v4();
        inserted_ids.push(audit_event_id);
        let mut counts = BTreeMap::new();
        counts.insert(format!("step_{idx}"), 1);
        backend
            .append_trace_audit_event(TraceAuditEventWrite {
                audit_event_id,
                tenant_id: tenant_id.clone(),
                actor_principal_ref: format!("principal:auditor-{idx}"),
                actor_role: "auditor".to_string(),
                action: TraceAuditAction::Retain,
                reason: Some(format!("recent audit ordering test {idx}")),
                request_id: Some(format!("req-{idx}")),
                submission_id: Some(submission_id),
                object_ref_id: None,
                export_manifest_id: None,
                decision_inputs_hash: Some(format!("sha256:decision-{idx}")),
                previous_event_hash: previous_event_hash.clone(),
                event_hash: Some(format!("sha256:event-{idx}")),
                canonical_event_json: Some(format!("{{\"idx\":{idx}}}")),
                metadata: TraceAuditSafeMetadata::Maintenance {
                    surface: Some("maintenance".to_string()),
                    purpose_hash: None,
                    dry_run: true,
                    action_counts: counts,
                },
            })
            .await
            .expect("append audit event");
        previous_event_hash = Some(format!("sha256:event-{idx}"));
    }

    backend
        .append_trace_audit_event(TraceAuditEventWrite {
            audit_event_id: Uuid::new_v4(),
            tenant_id: other_tenant.clone(),
            actor_principal_ref: "principal:other-tenant-auditor".to_string(),
            actor_role: "auditor".to_string(),
            action: TraceAuditAction::Retain,
            reason: Some("other-tenant audit row".to_string()),
            request_id: None,
            submission_id: Some(submission_id),
            object_ref_id: None,
            export_manifest_id: None,
            decision_inputs_hash: None,
            previous_event_hash: None,
            event_hash: Some("sha256:other-tenant-event".to_string()),
            canonical_event_json: None,
            metadata: TraceAuditSafeMetadata::Maintenance {
                surface: Some("maintenance".to_string()),
                purpose_hash: None,
                dry_run: true,
                action_counts: BTreeMap::new(),
            },
        })
        .await
        .expect("append other-tenant audit");

    let recent = backend
        .list_recent_trace_audit_events(&tenant_id, 10)
        .await
        .expect("list recent audit events with limit 10");
    assert_eq!(recent.len(), 10, "limit must truncate to exactly 10");
    assert!(
        recent.iter().all(|event| event.tenant_id == tenant_id),
        "recent audit events must be tenant-scoped"
    );

    // The most recent (last inserted) events must come first.
    let returned_ids: Vec<Uuid> = recent.iter().map(|event| event.audit_event_id).collect();
    let expected_first_ten: Vec<Uuid> = inserted_ids.iter().rev().take(10).copied().collect();
    assert_eq!(
        returned_ids, expected_first_ten,
        "list_recent_trace_audit_events must return rows in audit_sequence DESC order"
    );

    cleanup_tenant(&backend, &tenant_id).await;
    cleanup_tenant(&backend, &other_tenant).await;
}

fn sample_export_access_grant(
    tenant_id: &str,
    export_job_id: Uuid,
    grant_id: Uuid,
    dataset_kind: &str,
    requested_at: chrono::DateTime<Utc>,
    expires_at: chrono::DateTime<Utc>,
) -> TraceExportAccessGrantWrite {
    TraceExportAccessGrantWrite {
        tenant_id: tenant_id.to_string(),
        export_job_id,
        grant_id,
        caller_principal_ref: "principal:export-caller".to_string(),
        requested_dataset_kind: dataset_kind.to_string(),
        purpose: format!("export grant for {dataset_kind}"),
        max_item_cap: Some(100),
        status: TraceExportAccessGrantStatus::Active,
        requested_at,
        expires_at,
        metadata: BTreeMap::new(),
    }
}

fn sample_export_job(
    tenant_id: &str,
    export_job_id: Uuid,
    grant_id: Uuid,
    dataset_kind: &str,
    status: TraceExportJobStatus,
    requested_at: chrono::DateTime<Utc>,
    expires_at: chrono::DateTime<Utc>,
) -> TraceExportJobWrite {
    TraceExportJobWrite {
        tenant_id: tenant_id.to_string(),
        export_job_id,
        grant_id,
        caller_principal_ref: "principal:export-caller".to_string(),
        requested_dataset_kind: dataset_kind.to_string(),
        purpose: format!("export job for {dataset_kind}"),
        max_item_cap: Some(100),
        status,
        requested_at,
        started_at: None,
        finished_at: None,
        expires_at,
        result_manifest_id: None,
        item_count: None,
        last_error: None,
        metadata: BTreeMap::new(),
    }
}

#[tokio::test]
async fn pg_store_claim_next_trace_export_job_respects_dataset_filter_and_tenant_scope() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-claim-export-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-claim-export-beta-{}", Uuid::new_v4());

    let now = Utc::now();
    let expires = now + chrono::Duration::hours(1);

    // Alpha: one ranker job (target) and one benchmark job (must be skipped).
    let ranker_grant_id = Uuid::new_v4();
    let ranker_job_id = Uuid::new_v4();
    let benchmark_grant_id = Uuid::new_v4();
    let benchmark_job_id = Uuid::new_v4();
    backend
        .upsert_trace_export_access_grant(sample_export_access_grant(
            &tenant_alpha,
            ranker_job_id,
            ranker_grant_id,
            "ranker_corpus",
            now,
            expires,
        ))
        .await
        .expect("upsert alpha ranker grant");
    backend
        .upsert_trace_export_job(sample_export_job(
            &tenant_alpha,
            ranker_job_id,
            ranker_grant_id,
            "ranker_corpus",
            TraceExportJobStatus::Queued,
            now,
            expires,
        ))
        .await
        .expect("upsert alpha ranker queued job");

    backend
        .upsert_trace_export_access_grant(sample_export_access_grant(
            &tenant_alpha,
            benchmark_job_id,
            benchmark_grant_id,
            "benchmark_corpus",
            now,
            expires,
        ))
        .await
        .expect("upsert alpha benchmark grant");
    backend
        .upsert_trace_export_job(sample_export_job(
            &tenant_alpha,
            benchmark_job_id,
            benchmark_grant_id,
            "benchmark_corpus",
            TraceExportJobStatus::Queued,
            now,
            expires,
        ))
        .await
        .expect("upsert alpha benchmark queued job");

    // Beta: queued job whose export_job_id collides with alpha's ranker job.
    let beta_grant_id = Uuid::new_v4();
    backend
        .upsert_trace_export_access_grant(sample_export_access_grant(
            &tenant_beta,
            ranker_job_id,
            beta_grant_id,
            "ranker_corpus",
            now,
            expires,
        ))
        .await
        .expect("upsert beta grant with overlapping job id");
    backend
        .upsert_trace_export_job(sample_export_job(
            &tenant_beta,
            ranker_job_id,
            beta_grant_id,
            "ranker_corpus",
            TraceExportJobStatus::Queued,
            now,
            expires,
        ))
        .await
        .expect("upsert beta queued job with overlapping id");

    let claimed = backend
        .claim_next_trace_export_job(
            &tenant_alpha,
            Some("ranker_corpus"),
            now,
            "principal:export-worker",
        )
        .await
        .expect("claim alpha ranker job")
        .expect("a queued job exists");
    assert_eq!(claimed.export_job_id, ranker_job_id);
    assert_eq!(claimed.status, TraceExportJobStatus::Running);
    assert_eq!(claimed.requested_dataset_kind, "ranker_corpus");
    assert_eq!(claimed.tenant_id, tenant_alpha);

    // Second call with the same filter: no remaining queued ranker job.
    // Assumption: claim_next is one-shot and does not re-claim running jobs
    // (matches the SQL, which filters on status='queued').
    let second = backend
        .claim_next_trace_export_job(
            &tenant_alpha,
            Some("ranker_corpus"),
            now,
            "principal:export-worker",
        )
        .await
        .expect("second claim returns None when no queued jobs match");
    assert!(second.is_none());

    // The benchmark job is still queued and claimable.
    let benchmark_claimed = backend
        .claim_next_trace_export_job(
            &tenant_alpha,
            Some("benchmark_corpus"),
            now,
            "principal:export-worker",
        )
        .await
        .expect("claim alpha benchmark job")
        .expect("benchmark queued job exists");
    assert_eq!(benchmark_claimed.export_job_id, benchmark_job_id);

    // Beta's overlapping queued job must NOT have been claimed.
    let beta_jobs = backend
        .list_trace_export_jobs(&tenant_beta)
        .await
        .expect("list beta export jobs");
    assert_eq!(beta_jobs.len(), 1);
    assert_eq!(
        beta_jobs[0].status,
        TraceExportJobStatus::Queued,
        "alpha's claim must not affect beta's job with the same id"
    );

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

#[tokio::test]
async fn pg_store_retry_failed_trace_export_job_transitions_failed_to_queued() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-retry-export-{}", Uuid::new_v4());
    let other_tenant = format!("pg-retry-export-other-{}", Uuid::new_v4());
    let now = Utc::now();
    let expires = now + chrono::Duration::hours(1);
    let retry_at = now + chrono::Duration::minutes(1);

    let grant_id = Uuid::new_v4();
    let job_id = Uuid::new_v4();
    backend
        .upsert_trace_export_access_grant(sample_export_access_grant(
            &tenant_id,
            job_id,
            grant_id,
            "ranker_corpus",
            now,
            expires,
        ))
        .await
        .expect("upsert retry grant");

    let mut failed_job = sample_export_job(
        &tenant_id,
        job_id,
        grant_id,
        "ranker_corpus",
        TraceExportJobStatus::Failed,
        now,
        expires,
    );
    failed_job.started_at = Some(now - chrono::Duration::minutes(5));
    failed_job.finished_at = Some(now - chrono::Duration::minutes(4));
    failed_job.last_error = Some("worker_timeout".to_string());
    backend
        .upsert_trace_export_job(failed_job)
        .await
        .expect("seed failed export job");

    let retried = backend
        .retry_failed_trace_export_job(
            &tenant_id,
            job_id,
            retry_at,
            TraceExportJobStatusUpdate {
                status: TraceExportJobStatus::Queued,
                started_at: None,
                finished_at: None,
                result_manifest_id: None,
                item_count: None,
                last_error: None,
                metadata: BTreeMap::new(),
            },
        )
        .await
        .expect("retry failed job")
        .expect("failed job exists and is retried");
    assert_eq!(retried.status, TraceExportJobStatus::Queued);
    assert!(retried.last_error.is_none());
    assert!(retried.started_at.is_none());
    assert!(retried.finished_at.is_none());

    // Edge case: retrying again when the job is no longer in `failed` state
    // (SQL filters on `status = 'failed'`); expect None.
    let second_retry = backend
        .retry_failed_trace_export_job(
            &tenant_id,
            job_id,
            retry_at,
            TraceExportJobStatusUpdate {
                status: TraceExportJobStatus::Queued,
                started_at: None,
                finished_at: None,
                result_manifest_id: None,
                item_count: None,
                last_error: None,
                metadata: BTreeMap::new(),
            },
        )
        .await
        .expect("repeat retry call must succeed (returning None when not failed)");
    assert!(
        second_retry.is_none(),
        "retry_failed_trace_export_job must refuse when job is no longer failed"
    );

    // Tenant scoping: a failed job with the same id under another tenant must
    // not be touched by the retry above.
    let other_grant_id = Uuid::new_v4();
    backend
        .upsert_trace_export_access_grant(sample_export_access_grant(
            &other_tenant,
            job_id,
            other_grant_id,
            "ranker_corpus",
            now,
            expires,
        ))
        .await
        .expect("upsert other-tenant grant");
    let mut other_failed_job = sample_export_job(
        &other_tenant,
        job_id,
        other_grant_id,
        "ranker_corpus",
        TraceExportJobStatus::Failed,
        now,
        expires,
    );
    other_failed_job.last_error = Some("worker_timeout".to_string());
    backend
        .upsert_trace_export_job(other_failed_job)
        .await
        .expect("seed other-tenant failed job");
    let other_jobs = backend
        .list_trace_export_jobs(&other_tenant)
        .await
        .expect("list other-tenant jobs");
    assert_eq!(other_jobs.len(), 1);
    assert_eq!(
        other_jobs[0].status,
        TraceExportJobStatus::Failed,
        "retry on tenant A must not leak to tenant B with the same job id"
    );

    cleanup_tenant(&backend, &tenant_id).await;
    cleanup_tenant(&backend, &other_tenant).await;
}

#[tokio::test]
async fn pg_store_list_due_trace_revocation_propagation_items_filters_by_next_attempt_at() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-revocation-due-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-revocation-due-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    let trace_id = Uuid::new_v4();

    for tenant_id in [&tenant_alpha, &tenant_beta] {
        let mut submission = sample_submission(tenant_id, submission_id);
        submission.trace_id = trace_id;
        backend
            .upsert_trace_submission(submission)
            .await
            .expect("insert source submission for revocation propagation");
    }

    let now = Utc::now();
    let past_due_id = Uuid::new_v4();
    let no_schedule_id = Uuid::new_v4();
    let future_id = Uuid::new_v4();

    backend
        .upsert_trace_revocation_propagation_item(TraceRevocationPropagationItemWrite {
            tenant_id: tenant_alpha.clone(),
            propagation_item_id: past_due_id,
            source_submission_id: submission_id,
            target: TraceRevocationPropagationTarget::VectorEntry {
                vector_entry_id: Uuid::new_v4(),
            },
            action: TraceRevocationPropagationAction::InvalidateVector,
            status: TraceRevocationPropagationItemStatus::Pending,
            idempotency_key: "alpha-past-due".to_string(),
            reason: "past due".to_string(),
            attempt_count: 0,
            last_error: None,
            next_attempt_at: Some(now - chrono::Duration::minutes(5)),
            completed_at: None,
            evidence_hash: None,
            metadata: BTreeMap::new(),
        })
        .await
        .expect("insert past-due propagation item");

    // Unscheduled (NULL next_attempt_at) item — should also be returned.
    backend
        .upsert_trace_revocation_propagation_item(TraceRevocationPropagationItemWrite {
            tenant_id: tenant_alpha.clone(),
            propagation_item_id: no_schedule_id,
            source_submission_id: submission_id,
            target: TraceRevocationPropagationTarget::VectorEntry {
                vector_entry_id: Uuid::new_v4(),
            },
            action: TraceRevocationPropagationAction::InvalidateVector,
            status: TraceRevocationPropagationItemStatus::Failed,
            idempotency_key: "alpha-no-schedule".to_string(),
            reason: "no schedule".to_string(),
            attempt_count: 1,
            last_error: Some("transient".to_string()),
            next_attempt_at: None,
            completed_at: None,
            evidence_hash: None,
            metadata: BTreeMap::new(),
        })
        .await
        .expect("insert no-schedule propagation item");

    // Future-scheduled item — must NOT be returned.
    backend
        .upsert_trace_revocation_propagation_item(TraceRevocationPropagationItemWrite {
            tenant_id: tenant_alpha.clone(),
            propagation_item_id: future_id,
            source_submission_id: submission_id,
            target: TraceRevocationPropagationTarget::VectorEntry {
                vector_entry_id: Uuid::new_v4(),
            },
            action: TraceRevocationPropagationAction::InvalidateVector,
            status: TraceRevocationPropagationItemStatus::Pending,
            idempotency_key: "alpha-future".to_string(),
            reason: "future".to_string(),
            attempt_count: 0,
            last_error: None,
            next_attempt_at: Some(now + chrono::Duration::hours(1)),
            completed_at: None,
            evidence_hash: None,
            metadata: BTreeMap::new(),
        })
        .await
        .expect("insert future propagation item");

    // Beta tenant: a past-due item under a different tenant — must not leak.
    backend
        .upsert_trace_revocation_propagation_item(TraceRevocationPropagationItemWrite {
            tenant_id: tenant_beta.clone(),
            propagation_item_id: Uuid::new_v4(),
            source_submission_id: submission_id,
            target: TraceRevocationPropagationTarget::VectorEntry {
                vector_entry_id: Uuid::new_v4(),
            },
            action: TraceRevocationPropagationAction::InvalidateVector,
            status: TraceRevocationPropagationItemStatus::Pending,
            idempotency_key: "beta-past-due".to_string(),
            reason: "beta past due".to_string(),
            attempt_count: 0,
            last_error: None,
            next_attempt_at: Some(now - chrono::Duration::minutes(5)),
            completed_at: None,
            evidence_hash: None,
            metadata: BTreeMap::new(),
        })
        .await
        .expect("insert beta propagation item");

    let due = backend
        .list_due_trace_revocation_propagation_items(&tenant_alpha, now, 10)
        .await
        .expect("list due alpha propagation items");
    assert_eq!(due.len(), 2, "only past-due and unscheduled items are due");
    assert!(due.iter().all(|item| item.tenant_id == tenant_alpha));
    let due_ids: std::collections::HashSet<Uuid> =
        due.iter().map(|item| item.propagation_item_id).collect();
    assert!(due_ids.contains(&past_due_id));
    assert!(due_ids.contains(&no_schedule_id));
    assert!(!due_ids.contains(&future_id));

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

fn sample_gate_decision(submission_id: Uuid) -> TraceGateDecisionRow {
    TraceGateDecisionRow {
        decision_id: Uuid::new_v4(),
        submission_id,
        gate_policy_version: "enclave_mock_v1".to_string(),
        gate_version_hash: "sha256:enclave_mock_v1".to_string(),
        perplexity_micros: 1_500_000,
        tail_fraction_micros: 750_000,
        perplexity_passed: true,
        novelty_score_micros: 900_000,
        nearest_neighbor_hash: "sha256:fixture-neighbor".to_string(),
        novelty_passed: true,
        embedding_evidence_hash: "sha256:fixture-evidence".to_string(),
        attestation_chain_hash: "sha256:fixture-attestation".to_string(),
        decided_at: Utc::now(),
        vector_entry_id: Some(Uuid::new_v4()),
        credit_withheld_reason: None,
        peak_perplexity_micros: None,
        peak_novelty_micros: None,
        chunk_count: None,
        total_chunk_count: None,
        qualifying_token_fraction_micros: None,
        // Per-author perplexity (V73): absent here, never a real zero.
        agent_prose_perplexity_micros: None,
        agent_prose_tokens: None,
        tool_result_perplexity_micros: None,
        tool_result_tokens: None,
        attributed_token_fraction_micros: None,
        chunks_capped: None,
        composite_score_micros: None,
        vector_index_snapshot_id: None,
        index_cardinality_at_scoring: None,
    }
}

/// The three #199 instrumentation columns (migration V53) must survive a
/// write and a read, and a decision that carries none of them must read back
/// as NOT INSTRUMENTED rather than as a zero-scored trace against an empty
/// index. Both halves matter: a composite score of 0 is what a below-floor
/// trace genuinely earns, and a cardinality of 0 is what a tenant's first
/// trace genuinely scores against, so neither zero can double as "absent".
#[tokio::test]
async fn pg_store_round_trips_prospective_gate_instrumentation() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-gate-instr-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    let snapshot_id = Uuid::new_v4();
    let mut instrumented = sample_gate_decision(submission_id);
    // A genuinely below-floor trace: q == 0, scored against an empty shard.
    // The values most likely to be confused with "no value".
    instrumented.composite_score_micros = Some(0);
    instrumented.vector_index_snapshot_id = Some(snapshot_id);
    instrumented.index_cardinality_at_scoring = Some(0);
    let instrumented_id = instrumented.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, instrumented)
        .await
        .expect("insert instrumented gate decision");

    let mut uninstrumented = sample_gate_decision(submission_id);
    let uninstrumented_id = uninstrumented.decision_id;
    uninstrumented.decided_at = Utc::now() + chrono::Duration::seconds(1);
    backend
        .insert_trace_gate_decision(&tenant_id, uninstrumented)
        .await
        .expect("insert uninstrumented gate decision");

    let rows = backend
        .stream_trace_gate_decisions_for_replay(&tenant_id, 50, None)
        .await
        .expect("read back gate decisions");
    let read_instrumented = rows
        .iter()
        .find(|r| r.decision_id == instrumented_id)
        .expect("instrumented decision must be readable");
    assert_eq!(read_instrumented.composite_score_micros, Some(0));
    assert_eq!(
        read_instrumented.vector_index_snapshot_id,
        Some(snapshot_id)
    );
    assert_eq!(read_instrumented.index_cardinality_at_scoring, Some(0));

    let read_uninstrumented = rows
        .iter()
        .find(|r| r.decision_id == uninstrumented_id)
        .expect("uninstrumented decision must be readable");
    assert_eq!(
        read_uninstrumented.composite_score_micros, None,
        "an unrecorded composite must not read as a score of zero"
    );
    assert_eq!(read_uninstrumented.vector_index_snapshot_id, None);
    assert_eq!(
        read_uninstrumented.index_cardinality_at_scoring, None,
        "an unrecorded cardinality must not read as an empty index"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

/// V73: the five per-author perplexity columns round-trip, and the difference
/// between "measured zero tokens" and "never measured" survives storage.
#[tokio::test]
async fn pg_store_round_trips_author_perplexity_including_null() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-author-ppl-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    let mut measured = sample_gate_decision(submission_id);
    measured.agent_prose_perplexity_micros = Some(4_540_000);
    measured.agent_prose_tokens = Some(397);
    measured.tool_result_perplexity_micros = None; // no tool-result tokens
    measured.tool_result_tokens = Some(0);
    measured.attributed_token_fraction_micros = Some(850_000);
    let measured_id = measured.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, measured)
        .await
        .expect("insert measured gate decision");

    let mut unmeasured = sample_gate_decision(submission_id);
    let unmeasured_id = unmeasured.decision_id;
    unmeasured.decided_at = Utc::now() + chrono::Duration::seconds(1);
    backend
        .insert_trace_gate_decision(&tenant_id, unmeasured)
        .await
        .expect("insert unmeasured gate decision");

    let rows = backend
        .stream_trace_gate_decisions_for_replay(&tenant_id, 50, None)
        .await
        .expect("read back gate decisions");
    let got = rows
        .iter()
        .find(|r| r.decision_id == measured_id)
        .expect("measured row");
    assert_eq!(got.agent_prose_perplexity_micros, Some(4_540_000));
    assert_eq!(got.agent_prose_tokens, Some(397));
    assert_eq!(got.tool_result_perplexity_micros, None);
    assert_eq!(
        got.tool_result_tokens,
        Some(0),
        "a real zero must not read as NULL"
    );
    assert_eq!(got.attributed_token_fraction_micros, Some(850_000));

    let got = rows
        .iter()
        .find(|r| r.decision_id == unmeasured_id)
        .expect("unmeasured row");
    assert_eq!(
        got.agent_prose_tokens, None,
        "unmeasured must stay NULL, not 0"
    );
    assert_eq!(got.tool_result_tokens, None);
    assert_eq!(got.attributed_token_fraction_micros, None);

    cleanup_tenant(&backend, &tenant_id).await;
}

/// `insert_trace_gate_decision_with_chunk_entries` is the INSERT ingest
/// actually calls, and it has its own positional `$26..$30` binding. All five
/// columns are BIGINT, so a swapped pair there is no type error -- only five
/// distinct values read back in order can see it.
#[tokio::test]
async fn pg_store_chunk_entries_insert_binds_author_perplexity_in_order() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-author-ppl-chunks-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    let mut decision = sample_gate_decision(submission_id);
    decision.agent_prose_perplexity_micros = Some(222);
    decision.agent_prose_tokens = Some(333);
    decision.tool_result_perplexity_micros = Some(444);
    decision.tool_result_tokens = Some(555);
    decision.attributed_token_fraction_micros = Some(666);
    let decision_id = decision.decision_id;
    let entries = vec![TraceGateChunkVectorEntryRow {
        decision_id,
        submission_id,
        chunk_index: 0,
        vector_entry_id: Uuid::new_v4(),
    }];
    backend
        .insert_trace_gate_decision_with_chunk_entries(&tenant_id, decision, entries)
        .await
        .expect("atomic insert of decision + chunk entries");

    let rows = backend
        .stream_trace_gate_decisions_for_replay(&tenant_id, 50, None)
        .await
        .expect("read back gate decisions");
    let got = rows
        .iter()
        .find(|r| r.decision_id == decision_id)
        .expect("decision row");
    assert_eq!(got.agent_prose_perplexity_micros, Some(222));
    assert_eq!(got.agent_prose_tokens, Some(333));
    assert_eq!(got.tool_result_perplexity_micros, Some(444));
    assert_eq!(got.tool_result_tokens, Some(555));
    assert_eq!(got.attributed_token_fraction_micros, Some(666));

    cleanup_tenant(&backend, &tenant_id).await;
}

/// `find_gate_decision_by_canonical_hash` reads its row POSITIONALLY, so the
/// by-name roundtrip above does not reach it: a wrong index there is a
/// runtime type error or a silently swapped value, not a compile error.
#[tokio::test]
async fn pg_store_canonical_hash_lookup_reads_author_perplexity_by_position() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-author-ppl-pos-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    // Five distinct values, so a swapped index cannot pass.
    let mut decision = sample_gate_decision(submission_id);
    decision.qualifying_token_fraction_micros = Some(111);
    decision.agent_prose_perplexity_micros = Some(222);
    decision.agent_prose_tokens = Some(333);
    decision.tool_result_perplexity_micros = Some(444);
    decision.tool_result_tokens = Some(555);
    decision.attributed_token_fraction_micros = Some(666);
    backend
        .insert_trace_gate_decision(&tenant_id, decision)
        .await
        .expect("insert gate decision");

    let found = backend
        .find_gate_decision_by_canonical_hash(&tenant_id, "sha256:canonical", Uuid::new_v4())
        .await
        .expect("lookup succeeds")
        .expect("a decision for the fixture's canonical hash");
    assert_eq!(found.qualifying_token_fraction_micros, Some(111));
    assert_eq!(found.agent_prose_perplexity_micros, Some(222));
    assert_eq!(found.agent_prose_tokens, Some(333));
    assert_eq!(found.tool_result_perplexity_micros, Some(444));
    assert_eq!(found.tool_result_tokens, Some(555));
    assert_eq!(found.attributed_token_fraction_micros, Some(666));

    cleanup_tenant(&backend, &tenant_id).await;
}

/// The author-only backfill writes the five V73 columns on the LATEST decision
/// row and nothing else: not whole-trace perplexity, not the pass flag, and
/// not an older row for the same submission.
#[tokio::test]
async fn pg_store_author_perplexity_update_touches_only_its_columns_on_the_latest_row() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-author-ppl-upd-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");

    let older = sample_gate_decision(submission_id);
    let older_id = older.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, older)
        .await
        .expect("insert older decision");
    let mut latest = sample_gate_decision(submission_id);
    latest.decided_at = Utc::now() + chrono::Duration::seconds(5);
    let latest_id = latest.decision_id;
    let (ppl_before, passed_before) = (latest.perplexity_micros, latest.perplexity_passed);
    backend
        .insert_trace_gate_decision(&tenant_id, latest)
        .await
        .expect("insert latest decision");

    backend
        .update_trace_gate_decision_author_perplexity(
            &tenant_id,
            submission_id,
            [Some(222), Some(333), None, Some(0), Some(666)],
        )
        .await
        .expect("author-only update succeeds");

    let rows = backend
        .stream_trace_gate_decisions_for_replay(&tenant_id, 50, None)
        .await
        .expect("read back gate decisions");
    let got = rows
        .iter()
        .find(|r| r.decision_id == latest_id)
        .expect("latest row");
    assert_eq!(got.agent_prose_perplexity_micros, Some(222));
    assert_eq!(got.agent_prose_tokens, Some(333));
    assert_eq!(got.tool_result_perplexity_micros, None);
    assert_eq!(got.tool_result_tokens, Some(0));
    assert_eq!(got.attributed_token_fraction_micros, Some(666));
    assert_eq!(
        got.perplexity_micros, ppl_before,
        "whole-trace perplexity untouched"
    );
    assert_eq!(got.perplexity_passed, passed_before, "pass flag untouched");

    let got = rows
        .iter()
        .find(|r| r.decision_id == older_id)
        .expect("older row");
    assert_eq!(
        got.agent_prose_tokens, None,
        "only the latest row is written"
    );
    assert_eq!(got.attributed_token_fraction_micros, None);

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_inserts_trace_gate_decision_under_tenant_scope() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-gate-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-gate-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();

    for tenant_id in [&tenant_alpha, &tenant_beta] {
        backend
            .upsert_trace_submission(sample_submission(tenant_id, submission_id))
            .await
            .expect("insert scoped submission");
    }

    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    let expected_vector_entry_id = decision.vector_entry_id;
    backend
        .insert_trace_gate_decision(&tenant_alpha, decision.clone())
        .await
        .expect("insert alpha gate decision");

    // A second insert with the same decision_id under the same tenant must
    // hit the (tenant_id, decision_id) PK and fail.
    let dup_err = backend
        .insert_trace_gate_decision(&tenant_alpha, decision.clone())
        .await
        .expect_err("duplicate gate decision_id must violate PK");
    assert!(
        matches!(dup_err, DatabaseError::Postgres(_)),
        "expected Postgres error on duplicate, got {dup_err:?}"
    );

    // The same decision_id under a DIFFERENT tenant is a distinct PK and
    // must succeed.
    backend
        .insert_trace_gate_decision(&tenant_beta, decision)
        .await
        .expect("same decision_id under different tenant must succeed");

    // Read back the row for tenant_alpha and assert vector_entry_id
    // round-trips (migration V24 nullable column).
    {
        let row = tenant_query_one(
            &backend,
            &tenant_alpha,
            "SELECT vector_entry_id FROM trace_gate_decisions \
                 WHERE tenant_id = $1 AND decision_id = $2",
            &[&tenant_alpha, &decision_id],
        )
        .await;
        let stored: Option<Uuid> = row.get("vector_entry_id");
        assert_eq!(
            stored, expected_vector_entry_id,
            "vector_entry_id must round-trip through trace_gate_decisions"
        );
    }

    // Also verify that a decision with vector_entry_id = None stores NULL
    // cleanly.
    let mut null_decision = sample_gate_decision(submission_id);
    null_decision.decision_id = Uuid::new_v4();
    null_decision.vector_entry_id = None;
    let null_decision_id = null_decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_alpha, null_decision)
        .await
        .expect("insert gate decision with null vector_entry_id");
    {
        let row = tenant_query_one(
            &backend,
            &tenant_alpha,
            "SELECT vector_entry_id FROM trace_gate_decisions \
                 WHERE tenant_id = $1 AND decision_id = $2",
            &[&tenant_alpha, &null_decision_id],
        )
        .await;
        let stored: Option<Uuid> = row.get("vector_entry_id");
        assert!(
            stored.is_none(),
            "NULL vector_entry_id must round-trip as None"
        );
    }

    // Phase A5: insert a decision row carrying `credit_withheld_reason` and
    // assert the new V25 column round-trips for both Some and None. The
    // earlier rows we wrote in this test already cover the None case (the
    // sample fixture sets it to None); this block covers the Some case and
    // re-asserts None for completeness.
    let mut withheld_decision = sample_gate_decision(submission_id);
    withheld_decision.decision_id = Uuid::new_v4();
    withheld_decision.credit_withheld_reason = Some("policy_mismatch".to_string());
    let withheld_decision_id = withheld_decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_alpha, withheld_decision)
        .await
        .expect("insert decision row with credit_withheld_reason");
    {
        let row = tenant_query_one(
            &backend,
            &tenant_alpha,
            "SELECT credit_withheld_reason FROM trace_gate_decisions \
                 WHERE tenant_id = $1 AND decision_id = $2",
            &[&tenant_alpha, &withheld_decision_id],
        )
        .await;
        let stored: Option<String> = row.get("credit_withheld_reason");
        assert_eq!(
            stored,
            Some("policy_mismatch".to_string()),
            "credit_withheld_reason must round-trip through trace_gate_decisions"
        );
    }
    // Re-assert that the earlier rows (with credit_withheld_reason = None)
    // surface NULL on readback so the column is genuinely nullable.
    {
        let row = tenant_query_one(
            &backend,
            &tenant_alpha,
            "SELECT credit_withheld_reason FROM trace_gate_decisions \
                 WHERE tenant_id = $1 AND decision_id = $2",
            &[&tenant_alpha, &decision_id],
        )
        .await;
        let stored: Option<String> = row.get("credit_withheld_reason");
        assert!(
            stored.is_none(),
            "NULL credit_withheld_reason must round-trip as None"
        );
    }

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

/// Phase A5 driver-extraction: the gate-worker HTTP handler now writes the
/// `trace_gate_decisions` row (via `evaluate_and_record_gate`) BEFORE credit
/// computation, then patches `credit_withheld_reason` afterward. When credit
/// computation fails with a hard error, the handler best-effort patches the
/// row to the `credit_check_error` sentinel so the persisted audit row is not
/// silently left at `None` (which would misrepresent a failed request as a
/// clean non-withheld outcome). This exercises the underlying storage patch
/// that mechanism depends on: an already-inserted `None` row can be updated to
/// a `Some(sentinel)` and back to `None`.
#[tokio::test]
async fn pg_store_patches_trace_gate_decision_credit_withheld_reason() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-gate-patch-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    // Insert the row as the non-auth scoring core does: credit_withheld_reason
    // starts as None because credit eligibility is not yet known.
    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, decision)
        .await
        .expect("insert gate decision with None credit_withheld_reason");

    let read_withheld = |tenant_id: String, decision_id: Uuid| {
        let backend = &backend;
        async move {
            let row = tenant_query_one(
                backend,
                &tenant_id,
                "SELECT credit_withheld_reason FROM trace_gate_decisions \
                     WHERE tenant_id = $1 AND decision_id = $2",
                &[&tenant_id, &decision_id],
            )
            .await;
            let stored: Option<String> = row.get("credit_withheld_reason");
            stored
        }
    };

    assert!(
        read_withheld(tenant_id.clone(), decision_id)
            .await
            .is_none(),
        "row starts with NULL credit_withheld_reason"
    );

    // Simulate the handler's best-effort sentinel patch on a credit-error path.
    backend
        .update_trace_gate_decision_credit_withheld_reason(
            &tenant_id,
            decision_id,
            Some("credit_check_error".to_string()),
        )
        .await
        .expect("patch credit_withheld_reason to sentinel");
    assert_eq!(
        read_withheld(tenant_id.clone(), decision_id).await,
        Some("credit_check_error".to_string()),
        "sentinel patch makes the persisted audit row honest"
    );

    // The same method also clears back to NULL (defensive: not used by the
    // handler today, but the column must round-trip both ways).
    backend
        .update_trace_gate_decision_credit_withheld_reason(&tenant_id, decision_id, None)
        .await
        .expect("clear credit_withheld_reason back to NULL");
    assert!(
        read_withheld(tenant_id.clone(), decision_id)
            .await
            .is_none(),
        "clearing the sentinel restores NULL"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_update_trace_gate_decision_perplexity_scopes_to_latest_decision_row() {
    // A single submission can own MULTIPLE `trace_gate_decisions` rows (the
    // `Cached` gate outcome inserts a fresh row on every cache hit), and
    // `find_gate_decision_by_canonical_hash` explicitly picks the latest by
    // `ORDER BY decided_at DESC LIMIT 1`. The perplexity re-score UPDATE
    // must apply that same selection against real Postgres, not blast the
    // new value across every historical decision row for the submission.
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-gate-rescore-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    let now = Utc::now();
    let mut older = sample_gate_decision(submission_id);
    older.decided_at = now - chrono::Duration::hours(1);
    older.gate_policy_version = "gate_v35b".to_string();
    older.gate_version_hash = "sha256:gate_v35b".to_string();
    older.perplexity_micros = 111;
    older.peak_perplexity_micros = Some(444);
    older.perplexity_passed = false;
    let older_decision_id = older.decision_id;

    let mut newer = sample_gate_decision(submission_id);
    newer.decided_at = now;
    newer.gate_policy_version = "gate_v27b".to_string();
    newer.gate_version_hash = "sha256:gate_v27b".to_string();
    newer.perplexity_micros = 222;
    newer.peak_perplexity_micros = Some(555);
    newer.perplexity_passed = false;
    let newer_decision_id = newer.decision_id;

    backend
        .insert_trace_gate_decision(&tenant_id, older)
        .await
        .expect("insert older gate decision");
    backend
        .insert_trace_gate_decision(&tenant_id, newer)
        .await
        .expect("insert newer gate decision");

    backend
        .update_trace_gate_decision_perplexity(
            &tenant_id,
            submission_id,
            6_000_001,
            Some(9_000_002),
            true,
        )
        .await
        .expect("perplexity re-score update succeeds");

    let read_decision = |decision_id: Uuid| {
        let backend = &backend;
        let tenant_id = tenant_id.clone();
        async move {
            let row = tenant_query_one(
                backend,
                &tenant_id,
                "SELECT perplexity_micros, peak_perplexity_micros, perplexity_passed, \
                            gate_policy_version, gate_version_hash \
                     FROM trace_gate_decisions WHERE tenant_id = $1 AND decision_id = $2",
                &[&tenant_id, &decision_id],
            )
            .await;
            (
                row.get::<_, i64>("perplexity_micros"),
                row.get::<_, Option<i64>>("peak_perplexity_micros"),
                row.get::<_, bool>("perplexity_passed"),
                row.get::<_, String>("gate_policy_version"),
                row.get::<_, String>("gate_version_hash"),
            )
        }
    };

    let (newer_perplexity, newer_peak, newer_passed, newer_policy, newer_hash) =
        read_decision(newer_decision_id).await;
    assert_eq!(
        newer_perplexity, 6_000_001,
        "latest row's perplexity was updated"
    );
    assert_eq!(
        newer_peak,
        Some(9_000_002),
        "latest row's peak perplexity was updated"
    );
    assert!(newer_passed, "latest row's perplexity_passed was updated");
    assert_eq!(
        newer_policy, "gate_v27b",
        "latest row's version stamp untouched"
    );
    assert_eq!(
        newer_hash, "sha256:gate_v27b",
        "latest row's version stamp untouched"
    );

    let (older_perplexity, older_peak, older_passed, older_policy, older_hash) =
        read_decision(older_decision_id).await;
    assert_eq!(
        older_perplexity, 111,
        "older decision row's perplexity must be untouched by the re-score"
    );
    assert_eq!(
        older_peak,
        Some(444),
        "older decision row's peak perplexity must be untouched"
    );
    assert!(
        !older_passed,
        "older decision row's perplexity_passed must be untouched"
    );
    assert_eq!(
        older_policy, "gate_v35b",
        "older decision row's version stamp must not be corrupted"
    );
    assert_eq!(
        older_hash, "sha256:gate_v35b",
        "older decision row's version stamp must not be corrupted"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_update_trace_gate_decision_credit_quality_touches_only_credit_columns() {
    // `update_trace_gate_decision_credit_quality` targets the exact PK
    // `(tenant_id, decision_id)` supplied by the caller (no "latest decision
    // row" subquery, unlike the perplexity re-score path) and must set ONLY
    // the three shadow-mode credit_quality columns (migration V39) — every
    // other column, including perplexity/novelty/status on the SAME row,
    // must be byte-identical before and after.
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-gate-credit-quality-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, decision.clone())
        .await
        .expect("insert gate decision");

    backend
        .update_trace_gate_decision_credit_quality(&tenant_id, decision_id, 730_000, 2_500_000, 1)
        .await
        .expect("credit-quality update succeeds");

    let row = tenant_query_one(
        &backend,
        &tenant_id,
        "SELECT credit_quality_micros, credit_quality_anomaly_ratio_micros, \
                    credit_quality_calibration_version, \
                    perplexity_micros, peak_perplexity_micros, perplexity_passed, \
                    novelty_score_micros, nearest_neighbor_hash, novelty_passed, \
                    gate_policy_version, gate_version_hash, credit_withheld_reason \
             FROM trace_gate_decisions WHERE tenant_id = $1 AND decision_id = $2",
        &[&tenant_id, &decision_id],
    )
    .await;

    assert_eq!(
        row.get::<_, Option<i64>>("credit_quality_micros"),
        Some(730_000),
        "credit_quality_micros was set"
    );
    assert_eq!(
        row.get::<_, Option<i64>>("credit_quality_anomaly_ratio_micros"),
        Some(2_500_000),
        "credit_quality_anomaly_ratio_micros was set"
    );
    assert_eq!(
        row.get::<_, Option<i32>>("credit_quality_calibration_version"),
        Some(1),
        "credit_quality_calibration_version was set"
    );

    // Every non-credit column on the SAME row is byte-identical to the
    // seeded fixture.
    assert_eq!(
        row.get::<_, i64>("perplexity_micros"),
        decision.perplexity_micros,
        "perplexity_micros untouched"
    );
    assert_eq!(
        row.get::<_, Option<i64>>("peak_perplexity_micros"),
        decision.peak_perplexity_micros,
        "peak_perplexity_micros untouched"
    );
    assert_eq!(
        row.get::<_, bool>("perplexity_passed"),
        decision.perplexity_passed,
        "perplexity_passed untouched"
    );
    assert_eq!(
        row.get::<_, i64>("novelty_score_micros"),
        decision.novelty_score_micros,
        "novelty_score_micros untouched"
    );
    assert_eq!(
        row.get::<_, String>("nearest_neighbor_hash"),
        decision.nearest_neighbor_hash,
        "nearest_neighbor_hash untouched"
    );
    assert_eq!(
        row.get::<_, bool>("novelty_passed"),
        decision.novelty_passed,
        "novelty_passed untouched"
    );
    assert_eq!(
        row.get::<_, String>("gate_policy_version"),
        decision.gate_policy_version,
        "gate_policy_version untouched"
    );
    assert_eq!(
        row.get::<_, String>("gate_version_hash"),
        decision.gate_version_hash,
        "gate_version_hash untouched"
    );
    assert_eq!(
        row.get::<_, Option<String>>("credit_withheld_reason"),
        decision.credit_withheld_reason,
        "credit_withheld_reason untouched"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_update_trace_gate_decision_dedup_touches_only_dedup_columns() {
    // `update_trace_gate_decision_dedup` targets the exact PK `(tenant_id,
    // decision_id)` supplied by the caller and must set ONLY the four
    // cross-trace dedup columns (migrations V40 and V57) — every other
    // column, including perplexity/novelty/status/credit_quality on the SAME
    // row, must be byte-identical before and after.
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-gate-dedup-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, decision.clone())
        .await
        .expect("insert gate decision");

    let cluster_id = Uuid::new_v4();
    let signal_version = "events.v1+fnv1a-2shingle.v1";
    backend
        .update_trace_gate_decision_dedup(
            &tenant_id,
            decision_id,
            trace_commons_server::trace_corpus_storage::DedupAssignmentWrite {
                dedup_simhash: 42,
                dedup_cluster_id: cluster_id,
                dedup_cluster_size: 3,
                dedup_signal_version: signal_version.to_string(),
            },
        )
        .await
        .expect("dedup update succeeds");

    let row = tenant_query_one(
        &backend,
        &tenant_id,
        "SELECT dedup_simhash, dedup_cluster_id, dedup_cluster_size, \
                    dedup_signal_version, \
                    perplexity_micros, peak_perplexity_micros, perplexity_passed, \
                    novelty_score_micros, nearest_neighbor_hash, novelty_passed, \
                    gate_policy_version, gate_version_hash, credit_withheld_reason, \
                    credit_quality_micros, credit_quality_anomaly_ratio_micros, \
                    credit_quality_calibration_version \
             FROM trace_gate_decisions WHERE tenant_id = $1 AND decision_id = $2",
        &[&tenant_id, &decision_id],
    )
    .await;

    assert_eq!(
        row.get::<_, Option<i64>>("dedup_simhash"),
        Some(42),
        "dedup_simhash was set"
    );
    assert_eq!(
        row.get::<_, Option<Uuid>>("dedup_cluster_id"),
        Some(cluster_id),
        "dedup_cluster_id was set"
    );
    assert_eq!(
        row.get::<_, Option<i32>>("dedup_cluster_size"),
        Some(3),
        "dedup_cluster_size was set"
    );
    // Set in the SAME statement as the simhash it names (V57): a row holding
    // one without the other reads as the legacy version to the recluster
    // sweep for as long as the gap lasts.
    assert_eq!(
        row.get::<_, Option<String>>("dedup_signal_version"),
        Some(signal_version.to_string()),
        "dedup_signal_version was set"
    );

    // Every non-dedup column on the SAME row is byte-identical to the
    // seeded fixture.
    assert_eq!(
        row.get::<_, i64>("perplexity_micros"),
        decision.perplexity_micros,
        "perplexity_micros untouched"
    );
    assert_eq!(
        row.get::<_, Option<i64>>("peak_perplexity_micros"),
        decision.peak_perplexity_micros,
        "peak_perplexity_micros untouched"
    );
    assert_eq!(
        row.get::<_, bool>("perplexity_passed"),
        decision.perplexity_passed,
        "perplexity_passed untouched"
    );
    assert_eq!(
        row.get::<_, i64>("novelty_score_micros"),
        decision.novelty_score_micros,
        "novelty_score_micros untouched"
    );
    assert_eq!(
        row.get::<_, String>("nearest_neighbor_hash"),
        decision.nearest_neighbor_hash,
        "nearest_neighbor_hash untouched"
    );
    assert_eq!(
        row.get::<_, bool>("novelty_passed"),
        decision.novelty_passed,
        "novelty_passed untouched"
    );
    assert_eq!(
        row.get::<_, String>("gate_policy_version"),
        decision.gate_policy_version,
        "gate_policy_version untouched"
    );
    assert_eq!(
        row.get::<_, String>("gate_version_hash"),
        decision.gate_version_hash,
        "gate_version_hash untouched"
    );
    assert_eq!(
        row.get::<_, Option<String>>("credit_withheld_reason"),
        decision.credit_withheld_reason,
        "credit_withheld_reason untouched"
    );
    assert_eq!(
        row.get::<_, Option<i64>>("credit_quality_micros"),
        None,
        "credit_quality_micros untouched (never set)"
    );
    assert_eq!(
        row.get::<_, Option<i64>>("credit_quality_anomaly_ratio_micros"),
        None,
        "credit_quality_anomaly_ratio_micros untouched (never set)"
    );
    assert_eq!(
        row.get::<_, Option<i32>>("credit_quality_calibration_version"),
        None,
        "credit_quality_calibration_version untouched (never set)"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn pg_store_list_dedup_signals_round_trips_the_stamp() {
    // The V57 grant, exercised the way production exercises it.
    //
    // `list_dedup_signals` runs on the NARROW trace_gate_driver pool, which
    // holds column-level SELECT grants (V45/V47/V48), and PostgreSQL column
    // privileges cover every column a query REFERENCES. So a missing or
    // misspelled `GRANT SELECT (dedup_signal_version)` is a permission error
    // on this query and on nothing else -- not a deploy failure, and not
    // anything the in-memory double can model, because the double is a
    // hand-written parity implementation with no grants in it at all.
    //
    // Worth stating why this matters more than a permission error usually
    // does: the inline call site is
    // `db.list_dedup_signals(i64::MAX).await.unwrap_or_default()`. That
    // swallow is pre-existing and is not touched here, but it means a bad
    // grant does not surface as an error anywhere -- clustering simply finds
    // no candidates, every trace becomes a singleton, and
    // `dedup_cluster_size` silently stops dividing the duplicate penalty.
    // This test is the thing that would fail instead -- but only on the real
    // narrow role, which is why it takes `gate_driver_backend` rather than
    // `postgres_backend`. See #751.
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant_id = format!("pg-dedup-signals-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, decision.clone())
        .await
        .expect("insert gate decision");

    let cluster_id = Uuid::new_v4();
    let signal_version = "events.v1+fnv1a-2shingle.v1";
    backend
        .update_trace_gate_decision_dedup(
            &tenant_id,
            decision_id,
            trace_commons_server::trace_corpus_storage::DedupAssignmentWrite {
                dedup_simhash: 4242,
                dedup_cluster_id: cluster_id,
                dedup_cluster_size: 1,
                dedup_signal_version: signal_version.to_string(),
            },
        )
        .await
        .expect("dedup update succeeds");

    // Cross-tenant enumeration on the gate-driver pool, exactly as both the
    // inline path and the recluster sweep call it.
    let signals = backend
        .list_dedup_signals(i64::MAX)
        .await
        .expect("list_dedup_signals runs on the gate-driver pool");

    let seen = signals
        .iter()
        .find(|row| row.tenant_id == tenant_id && row.decision_id == decision_id)
        .expect("the stamped decision is enumerated");

    assert_eq!(seen.dedup_simhash, Some(4242));
    assert_eq!(seen.dedup_cluster_id, Some(cluster_id));
    assert_eq!(
        seen.dedup_signal_version,
        Some(signal_version.to_string()),
        "the stamp survives the round trip through the narrow pool"
    );
    // And it decodes to itself, not to the legacy fallback: the fallback is
    // for a NULL, and this row is not one.
    assert_eq!(seen.effective_signal_version(), signal_version);

    cleanup_tenant(&backend, &tenant_id).await;
}

/// The cluster table (V145) must hand the inline gate path exactly the
/// candidates the full `list_dedup_signals` fold it replaces would have, and
/// keep doing so as decisions join, move between, and leave clusters, across
/// tenants. Run on the NARROW gate-driver pool, so the V145 grant and policy
/// are what authorize the read, and every write goes through the store's own
/// tenant-scoped methods, so the trigger is what keeps the table in step.
#[tokio::test]
async fn pg_store_dedup_cluster_table_matches_the_full_enumeration_fold() {
    use trace_commons_server::dedup_assign::{ClusterCandidate, assign_cluster};
    use trace_commons_server::dedup_simhash::ACTIVE_DEDUP_ALGORITHM;
    use trace_commons_server::trace_corpus_storage::{
        DedupAssignmentWrite, DedupClusterCandidateRow, dedup_cluster_candidates_from_signals,
    };

    let Some(backend) = gate_driver_backend().await else {
        return;
    };
    let constants = ACTIVE_DEDUP_ALGORITHM.constants();
    let tau = constants.tau_hamming;
    let stamp = "events.v2+fnv1a-3shingle-set.v2";
    let query: i64 = 0x0123_4567_89ab_cdef;
    let near = |bits: u32| query ^ ((1i64 << bits) - 1); // `bits` low bits flipped
    let far = !query;

    let tenant_a = format!("pg-dedup-table-a-{}", Uuid::new_v4());
    let tenant_b = format!("pg-dedup-table-b-{}", Uuid::new_v4());
    let (c1, c2, c3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let ours = [c1, c2, c3];
    let t0 = Utc::now().trunc_subsecs(0) - chrono::Duration::hours(1);

    // (tenant, seconds after t0, cluster, simhash, stamp); `None` cluster =
    // never clustered, so not a member.
    let seed: [(&str, i64, Option<Uuid>, i64, Option<&str>); 5] = [
        (&tenant_a, 1, Some(c1), near(1), Some(stamp)), // C1 representative
        (&tenant_b, 2, Some(c1), far, Some(stamp)),     // C1 second member, other tenant
        (&tenant_b, 3, Some(c2), near(3), None),        // C2: empty stamp, reads as legacy
        (&tenant_a, 4, Some(c3), far, Some(stamp)),     // C3: outside tau
        (&tenant_a, 5, None, near(0), Some(stamp)),     // no cluster: not a member
    ];
    let mut decisions = Vec::new();
    for (tenant, offset, cluster, simhash, version) in seed {
        let submission_id = Uuid::new_v4();
        backend
            .upsert_trace_submission(sample_submission(tenant, submission_id))
            .await
            .expect("insert submission");
        let mut decision = sample_gate_decision(submission_id);
        decision.decided_at = t0 + chrono::Duration::seconds(offset);
        backend
            .insert_trace_gate_decision(tenant, decision.clone())
            .await
            .expect("insert gate decision");
        if let Some(cluster) = cluster {
            backend
                .update_trace_gate_decision_dedup(
                    tenant,
                    decision.decision_id,
                    DedupAssignmentWrite {
                        dedup_simhash: simhash,
                        dedup_cluster_id: cluster,
                        dedup_cluster_size: 1,
                        dedup_signal_version: version.unwrap_or_default().to_string(),
                    },
                )
                .await
                .expect("dedup write");
        }
        decisions.push((tenant.to_string(), submission_id, decision.decision_id));
    }

    // Both sides restricted to this test's clusters: the database is shared
    // with every other test in the suite.
    let mine = |mut rows: Vec<DedupClusterCandidateRow>| {
        rows.retain(|r| ours.contains(&r.dedup_cluster_id));
        rows.sort_by_key(|r| r.dedup_cluster_id);
        rows
    };
    let assign = |rows: &[DedupClusterCandidateRow]| {
        let candidates: Vec<ClusterCandidate<'_>> = rows
            .iter()
            .map(|r| ClusterCandidate {
                cluster_id: r.dedup_cluster_id,
                size: r.member_count,
                simhash: r.representative_simhash as u64,
                embed_cosine_micros: None,
                signal_version: r.effective_signal_version(),
            })
            .collect();
        assign_cluster(query as u64, stamp, &candidates, constants)
    };
    let check = |label: &'static str| {
        let backend = &backend;
        async move {
            let table = mine(
                backend
                    .list_dedup_cluster_candidates(query, tau)
                    .await
                    .unwrap_or_else(|e| panic!("{label}: cluster table read: {e:?}")),
            );
            let signals = backend
                .list_dedup_signals(i64::MAX)
                .await
                .unwrap_or_else(|e| panic!("{label}: enumeration: {e:?}"));
            let fold = mine(dedup_cluster_candidates_from_signals(&signals, query, tau));
            assert_eq!(table, fold, "{label}: the table and the fold disagree");
            assert_eq!(
                assign(&table),
                assign(&fold),
                "{label}: different assignment"
            );
            table
        }
    };

    // Seeded: C1 (representative from tenant A, two members across tenants)
    // and C2 (legacy stamp) are within tau; C3 is not.
    let table = check("seeded").await;
    assert_eq!(table.len(), 2, "C1 and C2 only: {table:?}");
    let row_c1 = table
        .iter()
        .find(|r| r.dedup_cluster_id == c1)
        .expect("C1 listed");
    assert_eq!(row_c1.member_count, 2, "C1 counts both tenants' members");
    assert_eq!(row_c1.representative_simhash, near(1));
    let row_c2 = table
        .iter()
        .find(|r| r.dedup_cluster_id == c2)
        .expect("C2 listed");
    // Stored raw (the empty stamp the write sent), decoded only on read.
    assert_eq!(row_c2.representative_signal_version.as_deref(), Some(""));
    assert_ne!(row_c2.effective_signal_version(), stamp);
    // The new decision joins C1: the only same-stamped cluster within tau.
    assert_eq!(
        assign(&table),
        trace_commons_server::dedup_assign::ClusterAssignment::Existing(c1)
    );

    // The recluster pass moves C1's representative into C3. C1's
    // representative becomes tenant B's far member, so C1 leaves the radius;
    // C3 gains an earlier, near representative and enters it.
    let (tenant, _, decision_id) = &decisions[0];
    backend
        .update_trace_gate_decision_dedup_cluster(tenant, *decision_id, c3, 2)
        .await
        .expect("move the representative");
    let table = check("representative moved").await;
    let ids: Vec<Uuid> = table.iter().map(|r| r.dedup_cluster_id).collect();
    assert!(!ids.contains(&c1) && ids.contains(&c3), "{table:?}");
    let row_c3 = table
        .iter()
        .find(|r| r.dedup_cluster_id == c3)
        .expect("C3 listed");
    assert_eq!(
        (row_c3.member_count, row_c3.representative_simhash),
        (2, near(1))
    );

    // A withdrawal clears C2's only member: the cluster is gone.
    let (tenant, submission_id, _) = &decisions[2];
    backend
        .clear_trace_dedup_cluster_for_submission(tenant, *submission_id)
        .await
        .expect("clear dedup columns");
    let table = check("only member cleared").await;
    assert!(table.iter().all(|r| r.dedup_cluster_id != c2), "{table:?}");

    // Deleting the tenants deletes their decisions, and with them every row
    // of the table this test produced.
    cleanup_tenant(&backend, &tenant_a).await;
    cleanup_tenant(&backend, &tenant_b).await;
    let client = backend
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .expect("diagnostics connection");
    let left: i64 = client
        .query_one(
            "SELECT count(*) FROM trace_dedup_cluster_representatives
             WHERE dedup_cluster_id = ANY($1)",
            &[&ours.to_vec()],
        )
        .await
        .expect("count leftover cluster rows")
        .get(0);
    assert_eq!(left, 0, "deleting every member deletes the cluster row");
}

/// Each writer of the dedup columns must apply while a concurrent writer to
/// the same cluster holds that cluster's row of
/// `trace_dedup_cluster_representatives`, even on a connection whose default
/// isolation is REPEATABLE READ. V145's trigger locks the row `FOR UPDATE`
/// and writes it, so a REPEATABLE READ writer whose snapshot predates the
/// other's commit fails with 40001, and the inline gate path drops the write.
/// The writers therefore open their transactions READ COMMITTED.
#[tokio::test]
async fn pg_store_dedup_writers_apply_after_waiting_on_a_repeatable_read_default() {
    use std::future::Future;
    use trace_commons_server::trace_corpus_storage::DedupAssignmentWrite;

    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");
    let config = postgres_test_config().expect("test database configured");
    let mut rr_url = reqwest::Url::parse(config.url()).expect("parse the test database URL");
    // Percent-encoded by hand: the URL parser that tokio-postgres uses does
    // not read `+` as a space, and the server reads `\ ` as a literal one.
    let options = "options=-c%20default_transaction_isolation%3Drepeatable%5C%20read";
    let query = match rr_url.query() {
        Some(query) if !query.is_empty() => format!("{query}&{options}"),
        _ => options.to_string(),
    };
    rr_url.set_query(Some(&query));
    let rr = PgBackend::new(&DatabaseConfig {
        url: SecretString::from(rr_url.to_string()),
        ..config
    })
    .await
    .expect("connect with a REPEATABLE READ default");
    let isolation: String = rr
        .trace_pool_for_test()
        .get()
        .await
        .expect("connection")
        .query_one("SHOW default_transaction_isolation", &[])
        .await
        .expect("read the default isolation")
        .get(0);
    assert_eq!(isolation, "repeatable read", "the test must run on RR");

    let stamp = "events.v2+fnv1a-3shingle-set.v2";
    let tenant = format!("pg-dedup-rc-{}", Uuid::new_v4());
    let (cluster, other) = (Uuid::new_v4(), Uuid::new_v4());
    let t0 = Utc::now().trunc_subsecs(0) - chrono::Duration::hours(1);
    let write = |cluster_id| DedupAssignmentWrite {
        dedup_simhash: 7,
        dedup_cluster_id: cluster_id,
        dedup_cluster_size: 1,
        dedup_signal_version: stamp.to_string(),
    };
    // (submission_id, decision_id) of a fresh, unclustered decision.
    async fn decide(
        backend: &PgBackend,
        tenant: &str,
        decided_at: chrono::DateTime<Utc>,
    ) -> (Uuid, Uuid) {
        let submission_id = Uuid::new_v4();
        backend
            .upsert_trace_submission(sample_submission(tenant, submission_id))
            .await
            .expect("insert submission");
        let mut decision = sample_gate_decision(submission_id);
        decision.decided_at = decided_at;
        backend
            .insert_trace_gate_decision(tenant, decision.clone())
            .await
            .expect("insert gate decision");
        (submission_id, decision.decision_id)
    }
    let mut next = 0;
    let mut at = || {
        next += 1;
        t0 + chrono::Duration::seconds(next)
    };

    // Holds `cluster`'s row by joining `holder` to it in an open
    // transaction, runs `writer` until it is seen waiting on that
    // transaction, commits, and returns what `writer` returned.
    async fn contend<T>(
        backend: &PgBackend,
        tenant: &str,
        holder: Uuid,
        cluster: Uuid,
        writer: impl Future<Output = Result<T, DatabaseError>>,
    ) -> Result<T, DatabaseError> {
        let pool = backend.raw_pool_for_tests_and_diagnostics();
        let mut holding = pool.get().await.expect("holder connection");
        let watch = pool.get().await.expect("watcher connection");
        let tx = holding.transaction().await.expect("holder transaction");
        tx.execute(
            "SELECT set_config('trace_commons.trace_tenant_id', $1, true)",
            &[&tenant],
        )
        .await
        .expect("holder tenant");
        tx.execute(
            "UPDATE trace_gate_decisions
                SET dedup_simhash = 7, dedup_cluster_id = $3, dedup_cluster_size = 1,
                    dedup_signal_version = 'events.v2+fnv1a-3shingle-set.v2'
              WHERE tenant_id = $1 AND decision_id = $2",
            &[&tenant, &holder, &cluster],
        )
        .await
        .expect("holder joins the cluster");
        let pid: i32 = tx
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .expect("holder pid")
            .get(0);
        let writer = std::pin::pin!(writer);
        let mut writer = writer;
        let mut waited = false;
        for _ in 0..1200 {
            tokio::select! {
                _ = &mut writer => panic!("the writer finished while the cluster row was held"),
                _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
            }
            let blocked: i64 = watch
                .query_one(
                    "SELECT count(*) FROM pg_stat_activity
                      WHERE $1 = ANY (pg_blocking_pids(pid))",
                    &[&pid],
                )
                .await
                .expect("read lock waits")
                .get(0);
            if blocked > 0 {
                waited = true;
                break;
            }
        }
        assert!(waited, "the writer never waited on the held cluster row");
        tx.commit().await.expect("holder commits");
        writer.await
    }

    // Seed: one member of `cluster`, one of `other`, both uncontended.
    let (_, first) = decide(&backend, &tenant, at()).await;
    rr.update_trace_gate_decision_dedup(&tenant, first, write(cluster))
        .await
        .expect("seed the cluster");
    let (_, mover) = decide(&backend, &tenant, at()).await;
    rr.update_trace_gate_decision_dedup(&tenant, mover, write(other))
        .await
        .expect("seed the other cluster");

    let (_, holder) = decide(&backend, &tenant, at()).await;
    let (joined_submission, joined) = decide(&backend, &tenant, at()).await;
    contend(
        &backend,
        &tenant,
        holder,
        cluster,
        rr.update_trace_gate_decision_dedup(&tenant, joined, write(cluster)),
    )
    .await
    .expect("update_trace_gate_decision_dedup after waiting");

    let (_, holder) = decide(&backend, &tenant, at()).await;
    let (_, unset) = decide(&backend, &tenant, at()).await;
    let written = contend(
        &backend,
        &tenant,
        holder,
        cluster,
        rr.update_trace_gate_decision_dedup_if_unset(&tenant, unset, write(cluster)),
    )
    .await
    .expect("update_trace_gate_decision_dedup_if_unset after waiting");
    assert!(written, "the unset row takes the cluster");

    let (_, holder) = decide(&backend, &tenant, at()).await;
    contend(
        &backend,
        &tenant,
        holder,
        cluster,
        rr.update_trace_gate_decision_dedup_cluster(&tenant, mover, cluster, 2),
    )
    .await
    .expect("update_trace_gate_decision_dedup_cluster after waiting");

    let (_, holder) = decide(&backend, &tenant, at()).await;
    contend(
        &backend,
        &tenant,
        holder,
        cluster,
        rr.clear_trace_dedup_cluster_for_submission(&tenant, joined_submission),
    )
    .await
    .expect("clear_trace_dedup_cluster_for_submission after waiting");

    // first, four holders, unset and mover are members; joined left.
    let client = backend
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .expect("diagnostics connection");
    let rows = client
        .query(
            "SELECT dedup_cluster_id, member_count, representative_decision_id
               FROM trace_dedup_cluster_representatives
              WHERE dedup_cluster_id = ANY ($1)",
            &[&vec![cluster, other]],
        )
        .await
        .expect("read the cluster rows");
    let rows: Vec<(Uuid, i64, Uuid)> = rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(rows, vec![(cluster, 7, first)], "only `cluster` remains");

    cleanup_tenant(&backend, &tenant).await;
}

/// The re-derivation pass enumerates through the NARROW trace_gate_driver
/// pool: every column it selects (`tenant_id, submission_id, decision_id,
/// decided_at, dedup_cluster_id, dedup_simhash, dedup_cluster_size` from V45
/// and `dedup_signal_version` from V57) must already be granted, which is why
/// the spec says no migration -- and why this runs as the role, so the claim
/// is tested rather than asserted. Rows come back across tenants in
/// `decided_at ASC, decision_id ASC` order, un-stamped rows included, and a
/// four-column write followed by a re-read shows the stamp, the value, the
/// cluster and the size while the must-not-touch assertion still holds.
#[tokio::test]
async fn pg_store_list_dedup_rederive_rows_enumerates_cross_tenant_in_decided_order() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant_a = format!("pg-rederive-a-{}", Uuid::new_v4());
    let tenant_b = format!("pg-rederive-b-{}", Uuid::new_v4());
    let base = Utc::now() - chrono::Duration::days(30);

    // Three decisions, interleaved across two tenants and inserted OUT of
    // decided order so the ORDER BY is what sorts them, not insertion.
    let mut seeded = Vec::new();
    for (i, (tenant, offset_secs)) in [(&tenant_b, 20), (&tenant_a, 10), (&tenant_a, 30)]
        .into_iter()
        .enumerate()
    {
        let submission_id = Uuid::new_v4();
        backend
            .upsert_trace_submission(sample_submission(tenant, submission_id))
            .await
            .expect("insert scoped submission");
        let mut decision = sample_gate_decision(submission_id);
        decision.decided_at = base + chrono::Duration::seconds(offset_secs);
        backend
            .insert_trace_gate_decision(tenant, decision.clone())
            .await
            .expect("insert gate decision");
        seeded.push((tenant.clone(), submission_id, decision.decision_id, i));
    }
    // The middle one (tenant_a, +10) is stamped and clustered already; the
    // other two have never been through a dedup pass.
    let (stamped_tenant, stamped_submission, stamped_decision, _) = seeded[1].clone();
    let cluster_id = Uuid::new_v4();
    backend
        .update_trace_gate_decision_dedup(
            &stamped_tenant,
            stamped_decision,
            trace_commons_server::trace_corpus_storage::DedupAssignmentWrite {
                dedup_simhash: -77,
                dedup_cluster_id: cluster_id,
                dedup_cluster_size: 4,
                dedup_signal_version: "events.v1+fnv1a-3shingle-set.v2".to_string(),
            },
        )
        .await
        .expect("dedup update succeeds");

    let rows = backend
        .list_dedup_rederive_rows(i64::MAX)
        .await
        .expect("list_dedup_rederive_rows runs on the gate-driver pool");
    let ours: Vec<_> = rows
        .iter()
        .filter(|r| r.tenant_id == tenant_a || r.tenant_id == tenant_b)
        .collect();
    assert_eq!(
        ours.len(),
        3,
        "every decision is enumerated, stamped or not"
    );
    // decided_at order: tenant_a +10, tenant_b +20, tenant_a +30.
    assert_eq!(ours[0].tenant_id, tenant_a);
    assert_eq!(ours[1].tenant_id, tenant_b);
    assert_eq!(ours[2].tenant_id, tenant_a);
    assert!(ours.windows(2).all(|w| w[0].decided_at <= w[1].decided_at));
    for (tenant, submission_id, decision_id, _) in &seeded {
        let row = ours
            .iter()
            .find(|r| r.decision_id == *decision_id)
            .expect("seeded decision enumerated");
        assert_eq!(&row.tenant_id, tenant);
        assert_eq!(row.submission_id, *submission_id);
    }

    let stamped = ours
        .iter()
        .find(|r| r.decision_id == stamped_decision)
        .expect("stamped row enumerated");
    assert_eq!(stamped.submission_id, stamped_submission);
    assert_eq!(stamped.dedup_simhash, Some(-77));
    assert_eq!(stamped.dedup_cluster_id, Some(cluster_id));
    assert_eq!(stamped.dedup_cluster_size, Some(4));
    assert_eq!(
        stamped.dedup_signal_version.as_deref(),
        Some("events.v1+fnv1a-3shingle-set.v2")
    );
    assert_eq!(
        stamped.effective_signal_version(),
        "events.v1+fnv1a-3shingle-set.v2"
    );
    for r in ours.iter().filter(|r| r.decision_id != stamped_decision) {
        assert_eq!(r.dedup_simhash, None);
        assert_eq!(r.dedup_cluster_id, None);
        assert_eq!(r.dedup_cluster_size, None);
        assert_eq!(r.dedup_signal_version, None);
        assert_eq!(
            r.effective_signal_version(),
            trace_commons_server::dedup_assign::LEGACY_DEDUP_SIGNAL_VERSION,
            "NULL reads as the legacy stamp here as everywhere"
        );
    }

    // A `limit` bounds the enumeration from the oldest end.
    let limited = backend
        .list_dedup_rederive_rows(1)
        .await
        .expect("limited enumeration");
    assert_eq!(limited.len(), 1);

    cleanup_tenant(&backend, &tenant_a).await;
    cleanup_tenant(&backend, &tenant_b).await;
}

/// The credit estimate eval enumerates decisions newest first through the
/// NARROW trace_gate_driver pool (Kristi's #1285 review, finding 3). The
/// four columns must already be granted to the role (V45), which is why this
/// runs as the role: a column it cannot select is a runtime permission
/// error an in-memory store cannot see. Rows come back across tenants in
/// `decided_at DESC` order, and a `limit` keeps the newest end.
#[tokio::test]
async fn pg_store_list_recent_gate_decision_keys_enumerates_newest_first() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant_a = format!("pg-recent-a-{}", Uuid::new_v4());
    let tenant_b = format!("pg-recent-b-{}", Uuid::new_v4());
    // In the future, so no other test's decision sorts ahead of these.
    let base = Utc::now() + chrono::Duration::days(3650);

    // Inserted OUT of decided order so the ORDER BY is what sorts them.
    let mut seeded = Vec::new();
    for (tenant, offset_secs) in [(&tenant_b, 20), (&tenant_a, 10), (&tenant_a, 30)] {
        let submission_id = Uuid::new_v4();
        backend
            .upsert_trace_submission(sample_submission(tenant, submission_id))
            .await
            .expect("insert scoped submission");
        let mut decision = sample_gate_decision(submission_id);
        decision.decided_at = base + chrono::Duration::seconds(offset_secs);
        backend
            .insert_trace_gate_decision(tenant, decision.clone())
            .await
            .expect("insert gate decision");
        seeded.push((tenant.clone(), submission_id, decision.decision_id));
    }

    let rows = backend
        .list_recent_gate_decision_keys(i64::MAX)
        .await
        .expect("list_recent_gate_decision_keys runs on the gate-driver pool");
    let ours: Vec<_> = rows
        .iter()
        .filter(|r| r.tenant_id == tenant_a || r.tenant_id == tenant_b)
        .collect();
    assert_eq!(ours.len(), 3);
    // Newest first: tenant_a +30, tenant_b +20, tenant_a +10.
    assert_eq!(ours[0].decision_id, seeded[2].2);
    assert_eq!(ours[1].decision_id, seeded[0].2);
    assert_eq!(ours[2].decision_id, seeded[1].2);
    assert!(ours.windows(2).all(|w| w[0].decided_at >= w[1].decided_at));
    for (tenant, submission_id, decision_id) in &seeded {
        let row = ours
            .iter()
            .find(|r| r.decision_id == *decision_id)
            .expect("seeded decision enumerated");
        assert_eq!(&row.tenant_id, tenant);
        assert_eq!(row.submission_id, *submission_id);
    }

    // A `limit` keeps the newest end: these are dated ahead of every other
    // test's decisions.
    let limited = backend
        .list_recent_gate_decision_keys(1)
        .await
        .expect("limited enumeration");
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].decision_id, seeded[2].2);

    cleanup_tenant(&backend, &tenant_a).await;
    cleanup_tenant(&backend, &tenant_b).await;
}

/// The credit-quality batch pass picks its calibration from each row's
/// `decided_at`, read through the NARROW trace_gate_driver pool. A column the
/// narrow role cannot select is a runtime permission error, not a compile
/// error, and an in-memory store cannot see it.
#[tokio::test]
async fn pg_store_credit_scoring_inputs_carry_decided_at_through_the_narrow_pool() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant_id = format!("pg-credit-inputs-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert scoped submission");

    // One second before the Qwen3.8 switch: the instant the schedule turns on.
    let decided_at = chrono::DateTime::<Utc>::from_timestamp(
        trace_commons_server::credit_quality::QWEN3_8_EFFECTIVE_FROM_UNIX - 1,
        0,
    )
    .expect("valid timestamp");
    let mut decision = sample_gate_decision(submission_id);
    decision.decided_at = decided_at;
    let decision_id = decision.decision_id;
    backend
        .insert_trace_gate_decision(&tenant_id, decision)
        .await
        .expect("insert gate decision");

    let inputs = backend
        .list_gate_decisions_for_credit_scoring(i64::MAX)
        .await
        .expect("enumeration runs on the gate-driver pool");
    let seen = inputs
        .iter()
        .find(|row| row.tenant_id == tenant_id && row.decision_id == decision_id)
        .expect("the decision is enumerated");
    assert_eq!(seen.decided_at, decided_at);
    assert_eq!(
        trace_commons_server::credit_quality::constants_at(seen.decided_at.timestamp()).version,
        2,
        "a row decided before the switch resolves to the Qwen3.6 calibration"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

/// The real enumeration query, through the narrow pool: a decision the gate
/// never scored (perplexity 0, the skip-duplicate branch) is not a
/// credit-scoring input, and a scored one decided at the same time is.
#[tokio::test]
async fn pg_store_credit_scoring_inputs_exclude_never_scored_decisions() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant_id = format!("pg-credit-unscored-{}", Uuid::new_v4());
    let scored_submission = Uuid::new_v4();
    let skipped_submission = Uuid::new_v4();
    for submission_id in [scored_submission, skipped_submission] {
        backend
            .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
            .await
            .expect("insert scoped submission");
    }

    let scored = sample_gate_decision(scored_submission);
    assert!(scored.perplexity_micros > 0, "the fixture is a scored row");
    let scored_id = scored.decision_id;
    let mut skipped = sample_gate_decision(skipped_submission);
    skipped.perplexity_micros = 0;
    let skipped_id = skipped.decision_id;
    for decision in [scored, skipped] {
        backend
            .insert_trace_gate_decision(&tenant_id, decision)
            .await
            .expect("insert gate decision");
    }

    let inputs = backend
        .list_gate_decisions_for_credit_scoring(i64::MAX)
        .await
        .expect("enumeration runs on the gate-driver pool");
    let ours: Vec<_> = inputs
        .iter()
        .filter(|row| row.tenant_id == tenant_id)
        .map(|row| row.decision_id)
        .collect();
    assert!(ours.contains(&scored_id), "a scored decision is an input");
    assert!(
        !ours.contains(&skipped_id),
        "a never-scored decision must not be an input"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn revocation_propagation_failure_audit_metadata_round_trips() {
    // Phase A6: the typed RevocationPropagationFailure audit-metadata variant
    // is serialized as JSON into trace_audit_events.metadata_json. Exercise
    // the round-trip through PgBackend so a schema or serde drift surfaces
    // here rather than silently in production.
    let Some(backend) = postgres_backend().await else {
        return;
    };
    let tenant_id = "tenant-phase-a6-failure".to_string();
    cleanup_tenant(&backend, &tenant_id).await;

    let audit_event_id = Uuid::new_v4();
    let submission_id = Uuid::new_v4();
    let propagation_item_id = Uuid::new_v4();

    backend
        .append_trace_audit_event(TraceAuditEventWrite {
            audit_event_id,
            tenant_id: tenant_id.clone(),
            actor_principal_ref: "principal:phase-a6-revocation-worker".to_string(),
            actor_role: "revocation_worker".to_string(),
            action: TraceAuditAction::Revoke,
            reason: Some(format!(
                "propagation_item_id={};target_kind=VectorEntry;error_class=VectorInvalidationFailed;attempt_count=5;is_terminal=true",
                propagation_item_id
            )),
            request_id: Some(format!("req-phase-a6-{propagation_item_id}")),
            submission_id: Some(submission_id),
            object_ref_id: None,
            export_manifest_id: None,
            decision_inputs_hash: None,
            previous_event_hash: None,
            event_hash: Some(format!("sha256:phase-a6-{propagation_item_id}")),
            canonical_event_json: Some("{\"phase\":\"a6\"}".to_string()),
            metadata: TraceAuditSafeMetadata::RevocationPropagationFailure {
                propagation_item_id,
                source_submission_id: submission_id,
                target_kind: TraceRevocationPropagationTargetKind::VectorEntry,
                action: TraceRevocationPropagationAction::InvalidateVector,
                error_class: "VectorInvalidationFailed".to_string(),
                error_hash: "sha256:phase-a6-failure-hash".to_string(),
                attempt_count: 5,
                is_terminal: true,
            },
        })
        .await
        .expect("append revocation propagation failure audit row");

    let event = backend
        .get_trace_audit_event_by_id(&tenant_id, audit_event_id)
        .await
        .expect("audit row read")
        .expect("audit row present");

    match event.metadata {
        TraceAuditSafeMetadata::RevocationPropagationFailure {
            propagation_item_id: round_trip_item_id,
            source_submission_id: round_trip_sub_id,
            target_kind,
            action,
            error_class,
            error_hash,
            attempt_count,
            is_terminal,
        } => {
            assert_eq!(round_trip_item_id, propagation_item_id);
            assert_eq!(round_trip_sub_id, submission_id);
            assert_eq!(
                target_kind,
                TraceRevocationPropagationTargetKind::VectorEntry
            );
            assert_eq!(action, TraceRevocationPropagationAction::InvalidateVector);
            assert_eq!(error_class, "VectorInvalidationFailed");
            assert_eq!(error_hash, "sha256:phase-a6-failure-hash");
            assert_eq!(attempt_count, 5);
            assert!(is_terminal);
        }
        other => panic!("expected RevocationPropagationFailure metadata, got {other:?}"),
    }

    cleanup_tenant(&backend, &tenant_id).await;
}

#[tokio::test]
async fn reserve_instance_enrollment_dedups_and_caps() {
    let Some(backend) = postgres_backend().await else {
        return;
    };

    let inst = format!("sha256:{}", "a1b2c3d4".repeat(8));
    let u1 = format!("sha256:{}", "1111".repeat(16));
    let u2 = format!("sha256:{}", "2222".repeat(16));

    // Pre-clean any leftover rows from a previous run so the test is idempotent.
    {
        let mut client = backend
            .raw_pool_for_tests_and_diagnostics()
            .get()
            .await
            .expect("get pre-cleanup connection");
        let tx = client
            .transaction()
            .await
            .expect("start pre-cleanup transaction");
        tx.execute(
            "DELETE FROM trace_instance_enrollments WHERE instance_subject_hash = $1",
            &[&inst],
        )
        .await
        .expect("delete leftover enrollment rows");
        tx.commit().await.expect("commit pre-cleanup transaction");
    }

    // First enrollment: cap = 1, new user.
    let outcome = backend
        .reserve_instance_enrollment(&inst, &u1, "tenant-rie-u1", 1)
        .await
        .expect("first enrollment should succeed");
    assert_eq!(
        outcome,
        InstanceEnrollmentOutcome::NewlyEnrolled,
        "first user should be newly enrolled"
    );

    // Same user again: idempotent, no cap consumption.
    let outcome = backend
        .reserve_instance_enrollment(&inst, &u1, "tenant-rie-u1", 1)
        .await
        .expect("idempotent enrollment should succeed");
    assert_eq!(
        outcome,
        InstanceEnrollmentOutcome::ExistingUser,
        "re-enrolling same user should return ExistingUser"
    );

    // Second distinct user with cap = 1 already full.
    let outcome = backend
        .reserve_instance_enrollment(&inst, &u2, "tenant-rie-u2", 1)
        .await
        .expect("cap-exceeded check should not error");
    assert_eq!(
        outcome,
        InstanceEnrollmentOutcome::CapExceeded,
        "second distinct user should be rejected when cap is 1"
    );

    // Clean up: remove the enrolled rows so repeated runs against the shared
    // persistent DB don't accumulate state.
    {
        let mut client = backend
            .raw_pool_for_tests_and_diagnostics()
            .get()
            .await
            .expect("get cleanup connection");
        let tx = client
            .transaction()
            .await
            .expect("start cleanup transaction");
        tx.execute(
            "DELETE FROM trace_instance_enrollments WHERE instance_subject_hash = $1",
            &[&inst],
        )
        .await
        .expect("delete test enrollment rows");
        tx.commit().await.expect("commit cleanup transaction");
    }
}

#[tokio::test]
async fn enroll_instance_user_provisions_tenant_and_device_key() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    // Use a test-name-embedded tenant id so reruns against the shared
    // persistent DB are safe.
    let tenant_id = "enroll-instance-user-test";
    let device_key_id = format!("sha256:{}", "d".repeat(64));
    let instance_subject_hash = format!("sha256:{}", "e".repeat(64));

    let p = InstanceUserProvision {
        device_key_id: device_key_id.clone(),
        tenant_id: tenant_id.to_string(),
        public_key: "ZGV2a2V5".to_string(),
        instance_subject_hash: instance_subject_hash.clone(),
        client_info: serde_json::json!({"agent": "ironclaw", "version": "0.x"}),
        policy_version: "ironclaw-pilot-v1".to_string(),
        allowed_consent_scopes: serde_json::json!(["debugging_evaluation", "model_training"]),
        allowed_uses: serde_json::json!(["model_training"]),
    };

    // First call provisions tenant, policy, and device key.
    backend
        .enroll_instance_user(p.clone())
        .await
        .expect("first enroll_instance_user call should succeed");

    // Second call is idempotent: policy must NOT be overwritten, device key
    // insert silently skipped.
    backend
        .enroll_instance_user(p.clone())
        .await
        .expect("second enroll_instance_user call should be idempotent");

    // Verify: tenant row, policy row (with correct version), and device key
    // all exist under an explicit tenant context.
    let mut client = backend
        .raw_pool_for_tests_and_diagnostics()
        .get()
        .await
        .expect("get verification connection");
    let tx = client
        .transaction()
        .await
        .expect("start verification transaction");
    tx.execute(
        "SELECT set_config('trace_commons.trace_tenant_id', $1, true)",
        &[&tenant_id],
    )
    .await
    .expect("set verification tenant context");

    let tenant_count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM trace_tenants WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .expect("count tenant rows")
        .get(0);
    assert_eq!(tenant_count, 1, "tenant row must exist after enrollment");

    let policy_version: String = tx
        .query_one(
            "SELECT policy_version FROM trace_tenant_policies WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .expect("policy row must exist")
        .get(0);
    assert_eq!(
        policy_version, "ironclaw-pilot-v1",
        "policy_version must match the provisioned value"
    );

    let device_count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM device_keys WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .expect("count device key rows")
        .get(0);
    assert_eq!(device_count, 1, "exactly one device key row must exist");

    // The device must receive the default contributor tenant-access grant, or it
    // cannot mint upload claims when require_tenant_access_grants is enabled.
    let grant_count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM trace_tenant_access_grants
              WHERE tenant_id = $1 AND role = 'contributor' AND status = 'active'",
            &[&tenant_id],
        )
        .await
        .expect("count tenant access grants")
        .get(0);
    assert_eq!(
        grant_count, 1,
        "instance-enrolled device must have an active contributor grant"
    );

    // The grant must persist the instance policy template's consent scopes
    // instead of the hardcoded pilot defaults.
    let grant_principal_ref: String = tx
        .query_one(
            "SELECT principal_ref FROM trace_tenant_access_grants
              WHERE tenant_id = $1 AND role = 'contributor' AND status = 'active'",
            &[&tenant_id],
        )
        .await
        .expect("fetch grant principal_ref")
        .get(0);

    tx.commit().await.expect("commit verification transaction");

    let active_grants = backend
        .list_active_trace_tenant_access_grants_for_principal(
            tenant_id,
            &grant_principal_ref,
            Utc::now(),
        )
        .await
        .expect("list active tenant access grants for principal");
    assert_eq!(
        active_grants.len(),
        1,
        "exactly one active grant must exist for the enrolled device principal"
    );
    assert!(
        active_grants[0]
            .allowed_consent_scopes
            .iter()
            .any(|s| s == "model_training"),
        "grant must carry the instance policy template's allowed_consent_scopes, got {:?}",
        active_grants[0].allowed_consent_scopes
    );

    let tx = client
        .transaction()
        .await
        .expect("start second verification transaction");
    tx.execute(
        "SELECT set_config('trace_commons.trace_tenant_id', $1, true)",
        &[&tenant_id],
    )
    .await
    .expect("set verification tenant context");

    // Account creation: exactly one account and one active principal link must
    // exist (and the idempotent second enroll call must NOT create a second).
    let account_count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM trace_accounts WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .expect("count accounts")
        .get(0);
    assert_eq!(account_count, 1, "exactly one account must exist");

    let active_principal_count: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM trace_account_principals
              WHERE tenant_id = $1 AND unlinked_at IS NULL",
            &[&tenant_id],
        )
        .await
        .expect("count active principal links")
        .get(0);
    assert_eq!(
        active_principal_count, 1,
        "exactly one active principal link must bind the device to its account"
    );

    tx.commit().await.expect("commit verification transaction");

    // Clean up: cascade-delete via trace_tenants to avoid FK violations.
    cleanup_tenant(&backend, tenant_id).await;
}

#[tokio::test]
async fn enroll_instance_user_fails_closed_on_cross_tenant_device_key_conflict() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    // device_key_id is a GLOBAL primary key. Pre-register it under tenant A, then
    // attempt to enroll the same device key id under a DIFFERENT derived tenant.
    // The provisioning op must fail closed rather than report success with a
    // device key that actually lives under tenant A.
    let device_key_id = format!("sha256:{}", "c".repeat(64));
    let tenant_a = "enroll-collision-tenant-a";
    let tenant_b = "enroll-collision-tenant-b";
    let instance_subject_hash = format!("sha256:{}", "f".repeat(64));

    let first = InstanceUserProvision {
        device_key_id: device_key_id.clone(),
        tenant_id: tenant_a.to_string(),
        public_key: "ZGV2a2V5LWE=".to_string(),
        instance_subject_hash: instance_subject_hash.clone(),
        client_info: serde_json::json!({"agent": "ironclaw", "version": "0.x"}),
        policy_version: "v".to_string(),
        allowed_consent_scopes: serde_json::json!([]),
        allowed_uses: serde_json::json!([]),
    };
    backend
        .enroll_instance_user(first)
        .await
        .expect("first enrollment under tenant A succeeds");

    let colliding = InstanceUserProvision {
        device_key_id: device_key_id.clone(),
        tenant_id: tenant_b.to_string(),
        public_key: "ZGV2a2V5LWI=".to_string(),
        instance_subject_hash: instance_subject_hash.clone(),
        client_info: serde_json::json!({"agent": "ironclaw", "version": "0.x"}),
        policy_version: "v".to_string(),
        allowed_consent_scopes: serde_json::json!([]),
        allowed_uses: serde_json::json!([]),
    };
    let result = backend.enroll_instance_user(colliding).await;
    assert!(
        result.is_err(),
        "enrolling a device key id that already exists under another tenant must fail closed"
    );

    cleanup_tenant(&backend, tenant_a).await;
    cleanup_tenant(&backend, tenant_b).await;
}

#[tokio::test]
async fn instance_ledger_rls_ready_true_on_migrated_db() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");
    assert!(
        backend
            .instance_ledger_rls_ready()
            .await
            .expect("query instance ledger RLS readiness"),
        "trace_instance_enrollments must have forced RLS + trace_instance_isolation policy"
    );
}

#[tokio::test]
async fn chunk_vector_entries_insert_atomically_and_list_by_submission() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_alpha = format!("pg-chunk-vec-alpha-{}", Uuid::new_v4());
    let tenant_beta = format!("pg-chunk-vec-beta-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();

    backend
        .upsert_trace_submission(sample_submission(&tenant_alpha, submission_id))
        .await
        .expect("insert scoped submission");

    let decision = sample_gate_decision(submission_id);
    let decision_id = decision.decision_id;
    let entries = vec![
        TraceGateChunkVectorEntryRow {
            decision_id,
            submission_id,
            chunk_index: 0,
            vector_entry_id: Uuid::new_v4(),
        },
        TraceGateChunkVectorEntryRow {
            decision_id,
            submission_id,
            chunk_index: 1,
            vector_entry_id: Uuid::new_v4(),
        },
    ];

    backend
        .insert_trace_gate_decision_with_chunk_entries(&tenant_alpha, decision, entries.clone())
        .await
        .expect("atomic insert of decision + chunk entries");

    let listed = backend
        .list_trace_gate_chunk_vector_entries(&tenant_alpha, submission_id)
        .await
        .expect("list chunk entries for tenant_alpha");
    assert_eq!(listed, entries);

    // Tenant isolation: a different tenant must see nothing (RLS).
    let cross = backend
        .list_trace_gate_chunk_vector_entries(&tenant_beta, submission_id)
        .await
        .expect("list chunk entries for tenant_beta");
    assert!(cross.is_empty());

    cleanup_tenant(&backend, &tenant_alpha).await;
    cleanup_tenant(&backend, &tenant_beta).await;
}

/// The scoped attestation's read path, against a real database.
///
/// This exists because the defect it pins is invisible to an in-memory double:
/// the old attestation query INNER JOINed gate decisions, so a submission the
/// contributor owns but the server has not scored yet simply vanished from the
/// result, indistinguishable from one that was never submitted. The fix drives
/// a LEFT join from `trace_submissions`, and "an absent row means unscored, not
/// unknown" is a claim about SQL, not about Rust.
///
/// Requires a gate-driver pool, and it used to skip when
/// `TRACE_COMMONS_GATE_DRIVER_DATABASE_URL` was unset -- which no run set, so
/// it never ran. That connection matters, exactly as this comment already
/// said: the query relies on the `trace_gate_driver` role's permissive
/// cross-tenant SELECT policies, and a superuser connection would authorize
/// the read for the wrong reason and hide a policy regression. It takes
/// `gate_driver_backend` now, which provisions that role and refuses a
/// privileged one. See #751.
#[tokio::test]
async fn pg_store_scoped_scores_distinguish_unscored_from_unowned() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let tenant = format!("pg-scoped-attest-{}", Uuid::new_v4());
    let mine = "principal:test-user";

    // Three submissions under one tenant: one scored, one submitted but never
    // scored, and one belonging to a different principal.
    let scored_id = Uuid::new_v4();
    let unscored_id = Uuid::new_v4();
    let other_principal_id = Uuid::new_v4();
    let never_existed_id = Uuid::new_v4();

    for id in [scored_id, unscored_id] {
        backend
            .upsert_trace_submission(sample_submission(&tenant, id))
            .await
            .expect("insert own submission");
    }
    let mut other = sample_submission(&tenant, other_principal_id);
    other.auth_principal_ref = "principal:somebody-else".to_string();
    backend
        .upsert_trace_submission(other)
        .await
        .expect("insert other principal's submission");

    backend
        .insert_trace_gate_decision(&tenant, sample_gate_decision(scored_id))
        .await
        .expect("score one of them");
    backend
        .insert_trace_gate_decision(&tenant, sample_gate_decision(other_principal_id))
        .await
        .expect("score the other principal's too");

    let rows = backend
        .list_own_gate_decision_scores_for_submissions(
            &tenant,
            mine,
            &[scored_id, unscored_id, other_principal_id, never_existed_id],
        )
        .await
        .expect("scoped score read");

    let by_id: std::collections::BTreeMap<Uuid, bool> = rows
        .iter()
        .map(|r| (r.submission_id, r.score.is_some()))
        .collect();

    // The whole point: owned-and-scored and owned-but-unscored are BOTH
    // returned, and are told apart by `score`, not by presence.
    assert_eq!(
        by_id.get(&scored_id),
        Some(&true),
        "a scored submission must come back with its score"
    );
    assert_eq!(
        by_id.get(&unscored_id),
        Some(&false),
        "an owned but unscored submission must come back with score: None, \
         not vanish -- that absence is the defect this method exists to fix"
    );

    // Not ours, and not real, are both simply absent. The handler turns that
    // absence into `unknown`, which is why the two must be indistinguishable
    // here: telling them apart would let the route probe for submission ids.
    assert!(
        !by_id.contains_key(&other_principal_id),
        "another principal's submission must not be returned, even scored, \
         even under the same tenant"
    );
    assert!(
        !by_id.contains_key(&never_existed_id),
        "an id that does not exist must be absent, exactly like one we do not own"
    );
}

/// The contributor status surface's credit read, against a real database.
///
/// Four claims about SQL that an in-memory double cannot pin: the latest of
/// two decisions wins, not the first written; a skipped-duplicate cost-control
/// row comes back with its `credit_withheld_reason` and a NULL credit quality,
/// so the handler can tell "duplicate" from "not scored yet"; a submission
/// with no decision is absent rather than a row of NULLs; and forced RLS keeps
/// another tenant's decision out even when its id is asked about by name.
#[tokio::test]
async fn pg_store_latest_gate_credit_decisions_are_tenant_scoped_and_latest_wins() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant = format!("pg-gate-credit-{}", Uuid::new_v4());
    let other_tenant = format!("pg-gate-credit-other-{}", Uuid::new_v4());

    let scored_id = Uuid::new_v4();
    let duplicate_id = Uuid::new_v4();
    let unscored_id = Uuid::new_v4();
    let foreign_id = Uuid::new_v4();

    for id in [scored_id, duplicate_id, unscored_id] {
        backend
            .upsert_trace_submission(sample_submission(&tenant, id))
            .await
            .expect("insert own submission");
    }
    backend
        .upsert_trace_submission(sample_submission(&other_tenant, foreign_id))
        .await
        .expect("insert the other tenant's submission");

    // Two decisions on the scored submission, an hour apart. Only the newer
    // one gets a credit quality, so a reader that picked the older row would
    // surface a NULL where the contributor has a real figure.
    let mut older = sample_gate_decision(scored_id);
    older.decided_at = Utc::now() - chrono::Duration::hours(1);
    backend
        .insert_trace_gate_decision(&tenant, older)
        .await
        .expect("insert the older decision");
    let newer = sample_gate_decision(scored_id);
    let newer_decision_id = newer.decision_id;
    backend
        .insert_trace_gate_decision(&tenant, newer)
        .await
        .expect("insert the newer decision");
    backend
        .update_trace_gate_decision_credit_quality(
            &tenant,
            newer_decision_id,
            300_000,
            1_000_000,
            3,
        )
        .await
        .expect("score the newer decision");

    // The skip-duplicate branch of the perplexity driver writes exactly this
    // shape: perplexity 0, no chunks, a withheld reason, and no credit quality
    // ever follows because no scoring ran.
    let mut duplicate = sample_gate_decision(duplicate_id);
    duplicate.gate_policy_version = "skip_duplicate".to_string();
    duplicate.perplexity_micros = 0;
    duplicate.credit_withheld_reason = Some("skipped_duplicate".to_string());
    backend
        .insert_trace_gate_decision(&tenant, duplicate)
        .await
        .expect("insert the skipped-duplicate decision");

    let mut foreign = sample_gate_decision(foreign_id);
    foreign.decided_at = Utc::now();
    let foreign_decision_id = foreign.decision_id;
    backend
        .insert_trace_gate_decision(&other_tenant, foreign)
        .await
        .expect("insert the other tenant's decision");
    backend
        .update_trace_gate_decision_credit_quality(
            &other_tenant,
            foreign_decision_id,
            900_000,
            1_000_000,
            3,
        )
        .await
        .expect("score the other tenant's decision");

    let rows = backend
        .list_latest_gate_credit_decisions(
            &tenant,
            &[scored_id, duplicate_id, unscored_id, foreign_id],
        )
        .await
        .expect("tenant-scoped gate credit read");
    let by_id: BTreeMap<Uuid, _> = rows.into_iter().map(|r| (r.submission_id, r)).collect();

    let scored = by_id
        .get(&scored_id)
        .expect("the scored submission must come back");
    assert_eq!(
        scored.credit_quality_micros,
        Some(300_000),
        "the LATEST decision's credit quality must win, not the older NULL"
    );
    assert_eq!(scored.credit_quality_calibration_version, Some(3));
    assert_eq!(scored.credit_withheld_reason, None);

    let duplicate = by_id
        .get(&duplicate_id)
        .expect("the skipped-duplicate submission must come back");
    assert_eq!(duplicate.credit_quality_micros, None);
    assert_eq!(
        duplicate.credit_withheld_reason.as_deref(),
        Some("skipped_duplicate"),
        "the withheld reason is what tells a duplicate from an unscored trace"
    );

    assert!(
        !by_id.contains_key(&unscored_id),
        "a submission with no decision must be absent, not a row of NULLs"
    );
    assert!(
        !by_id.contains_key(&foreign_id),
        "another tenant's decision must not be returned under this tenant's context"
    );

    cleanup_tenant(&backend, &tenant).await;
    cleanup_tenant(&backend, &other_tenant).await;
}

/// An invite's use limit must bind across derived tenants.
///
/// V29's counter is keyed `(tenant_id, invite_subject_hash)`. Under
/// `InviteTenantMode::Derived` the tenant is computed from the redeemer's own
/// device key, so before V50 each redeemer opened a fresh counter at zero and
/// a `max_uses = 1` invite admitted as many devices as presented it. The limit
/// lived on the tenant-less grant row and the counter lived per tenant, and in
/// derived mode the two never met.
///
/// Two devices, two derived tenants, one single-use invite. The second must be
/// refused.
#[tokio::test]
async fn pg_store_invite_max_uses_binds_across_derived_tenants() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let invite_hash = format!("sha256:{}", "b".repeat(64));

    // The DB-authoritative grant row is what carries the limit. Written
    // directly: this test is about consumption, not about the admin path that
    // creates invites.
    {
        let client = backend
            .raw_pool_for_tests_and_diagnostics()
            .get()
            .await
            .expect("get grant-provisioning connection");
        client
            .execute(
                "INSERT INTO onboarding_invite_grants
                     (invite_subject_hash, policy_label, tenant_mode,
                      tenant_template_id, policy_version, max_uses,
                      issuance_source)
                 VALUES ($1, 'test-pool', 'derived', 'tpl', '2026-08-27', 1, 'test')
                 ON CONFLICT (invite_subject_hash) DO NOTHING",
                &[&invite_hash],
            )
            .await
            .expect("insert invite grant");
    }

    let mut outcomes = Vec::new();
    for n in 0..2 {
        let tenant_id = format!("pg-derived-bind-{}-{}", n, Uuid::new_v4());
        {
            let client = backend
                .raw_pool_for_tests_and_diagnostics()
                .get()
                .await
                .expect("get tenant-provisioning connection");
            client
                .execute(
                    "INSERT INTO trace_tenants (tenant_id) VALUES ($1) ON CONFLICT DO NOTHING",
                    &[&tenant_id],
                )
                .await
                .expect("provision derived tenant");
        }
        let device = trace_commons_server::db::DeviceKeyWrite {
            device_key_id: format!(
                "sha256:{}{}",
                Uuid::new_v4().simple(),
                Uuid::new_v4().simple()
            ),
            tenant_id,
            public_key: format!("pk-bind-{n}"),
            invite_subject_hash: invite_hash.clone(),
            client_info: serde_json::json!({}),
            allowed_consent_scopes: None,
            allowed_uses: None,
        };
        outcomes.push(backend.onboard_device_key(device, 1).await);
    }

    assert!(
        outcomes[0].is_ok(),
        "the first redemption must succeed: {:?}",
        outcomes[0].as_ref().err()
    );
    assert!(
        matches!(
            outcomes[1],
            Err(trace_commons_server::db::OnboardDeviceKeyError::InviteAlreadyConsumed)
        ),
        "a single-use invite must refuse a second device even though that \
         device derives a different tenant id, got {:?}",
        outcomes[1]
    );
}

/// The backlog count and the work enumeration must agree on real rows.
///
/// They are two copies of one predicate, and the whole value of logging a
/// backlog is that it describes the queue the driver is actually draining. If
/// they drift, an operator tunes concurrency against a number that means
/// something else -- worse than logging nothing, because it looks like data.
///
/// Also pins the two exclusions the count inherits, because both make a zero
/// mean less than it appears: a submission in backoff is absent until its
/// next attempt is due, and one at `max_attempts` is absent for good.
#[tokio::test]
async fn pg_store_backlog_count_agrees_with_the_work_enumeration() {
    let Some(backend) = gate_driver_backend().await else {
        return;
    };

    let now = chrono::Utc::now();
    let max_attempts = 5;
    let backoff = 30_i64;

    // Give the predicate something to find, or both sides return zero and the
    // comparison passes without comparing anything. One submission carrying a
    // submitted_envelope object ref and no gate decision is the exact shape
    // the driver picks up.
    let tenant_id = format!("pg-backlog-{}", Uuid::new_v4());
    {
        let client = backend
            .raw_pool_for_tests_and_diagnostics()
            .get()
            .await
            .expect("get provisioning connection");
        client
            .execute(
                "INSERT INTO trace_tenants (tenant_id) VALUES ($1) ON CONFLICT DO NOTHING",
                &[&tenant_id],
            )
            .await
            .expect("provision tenant");
    }
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert submission");
    // Written directly: no trait method writes a single object ref -- they are
    // produced as part of larger operations -- and the predicate only cares
    // that a live submitted_envelope row exists.
    {
        let client = backend
            .raw_pool_for_tests_and_diagnostics()
            .get()
            .await
            .expect("get provisioning connection");
        client
            .execute(
                "INSERT INTO trace_object_refs
                   (tenant_id, submission_id, object_ref_id, artifact_kind,
                    object_store, object_key, content_sha256, encryption_key_ref,
                    size_bytes)
                 VALUES ($1, $2, $3, 'submitted_envelope',
                         'trace_commons_file_store', $4, 'sha256:envelope',
                         $5, 64)",
                &[
                    &tenant_id,
                    &submission_id,
                    &Uuid::new_v4(),
                    &format!("{tenant_id}/{submission_id}/envelope.json"),
                    &format!("tenant:{tenant_id}"),
                ],
            )
            .await
            .expect("record submitted envelope ref");
    }

    // A large limit, so the enumeration is not the thing truncating.
    let listed = backend
        .list_submissions_needing_gate_decision(now, max_attempts, backoff, 100_000)
        .await
        .expect("enumeration");
    let counted = backend
        .count_submissions_needing_gate_decision(now, max_attempts, backoff)
        .await
        .expect("count");

    assert_eq!(
        counted,
        listed.len() as i64,
        "count and enumeration disagree: the logged backlog would not describe \
         the queue the driver drains"
    );
    assert!(
        counted >= 1,
        "the fixture submission must be counted, or this test compares two zeroes"
    );

    // max_attempts = 0 admits nothing, whatever else is true of the rows.
    let none = backend
        .count_submissions_needing_gate_decision(now, 0, backoff)
        .await
        .expect("count with no attempts allowed");
    assert_eq!(
        none, 0,
        "a submission at or past max_attempts must be excluded -- this is why \
         a backlog of zero can coexist with traces that will never be scored"
    );
}

/// V51 round trip (#474 proposal 4). The column exists so the quarantine
/// queue can be split into privacy findings and outage artifacts; three
/// distinct states have to survive storage for that to be possible.
///
/// CI never runs this suite. It is here to be run by hand against
/// `trace_commons_test`.
#[tokio::test]
async fn residual_risk_basis_round_trips_and_distinguishes_unrecorded_from_empty() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");
    let tenant_id = "tenant-residual-basis";
    cleanup_tenant(&backend, tenant_id).await;

    // 1. Not recorded. Every row written before V51 is this, and it must
    //    never read back as a claim that no condition held.
    let unrecorded_id = Uuid::new_v4();
    let record = backend
        .upsert_trace_submission(sample_submission(tenant_id, unrecorded_id))
        .await
        .expect("insert unrecorded");
    assert!(
        record.residual_risk_basis.is_none(),
        "a write that recorded no basis must read back as NULL"
    );

    // 2. Recorded, and nothing held. A different claim, and it must survive
    //    as one.
    let empty_id = Uuid::new_v4();
    let mut write = sample_submission(tenant_id, empty_id);
    write.residual_risk_basis = Some(Vec::new());
    let record = backend
        .upsert_trace_submission(write)
        .await
        .expect("insert empty basis");
    assert_eq!(record.residual_risk_basis, Some(Vec::new()));

    // 3. Recorded conditions, including the pair that a first-wins label
    //    could never carry together.
    let recorded_id = Uuid::new_v4();
    let mut write = sample_submission(tenant_id, recorded_id);
    write.privacy_risk = "high".to_string();
    write.residual_risk_basis = Some(vec![
        "key_finding".to_string(),
        "coverage_incomplete".to_string(),
    ]);
    let record = backend
        .upsert_trace_submission(write)
        .await
        .expect("insert recorded basis");
    assert_eq!(
        record.residual_risk_basis,
        Some(vec![
            "key_finding".to_string(),
            "coverage_incomplete".to_string()
        ])
    );
    let reread = backend
        .get_trace_submission(tenant_id, recorded_id)
        .await
        .expect("read back")
        .expect("row exists");
    assert_eq!(reread.residual_risk_basis, record.residual_risk_basis);
    assert_eq!(reread.privacy_risk, "high");

    // A re-scrub overwrites the risk, so it must overwrite the basis in the
    // same statement. A stale basis beside a fresh risk is the failure this
    // column exists to prevent.
    let mut rescrubbed = sample_submission(tenant_id, recorded_id);
    rescrubbed.privacy_risk = "medium".to_string();
    rescrubbed.residual_risk_basis = Some(vec!["found_and_removed".to_string()]);
    let record = backend
        .upsert_trace_submission(rescrubbed)
        .await
        .expect("re-scrub upsert");
    assert_eq!(record.privacy_risk, "medium");
    assert_eq!(
        record.residual_risk_basis,
        Some(vec!["found_and_removed".to_string()]),
        "the basis must be rewritten beside the risk, never left stale"
    );

    cleanup_tenant(&backend, tenant_id).await;
}

/// `trace_credit_holds.released_at` is a `timestamptz`, which holds microseconds
/// and nothing finer. The file mirror keeps whatever it was handed. So the two
/// sinks in `append_credit_hold_with_db_mirror` only agree when the value they
/// are handed is already microsecond-truncated, and `reconcile_db_mirror`
/// compares them for exact equality.
///
/// macOS clocks are microsecond-granular, so `Utc::now()` there can never expose
/// this; the nanoseconds below are supplied by the fixture so the loss is
/// reproducible off Linux. See #754.
#[tokio::test]
async fn pg_store_credit_hold_release_holds_only_microsecond_precision() {
    let Some(backend) = postgres_backend().await else {
        return;
    };
    backend.run_migrations().await.expect("run migrations");

    let tenant_id = format!("pg-hold-precision-{}", Uuid::new_v4());
    let submission_id = Uuid::new_v4();
    backend
        .upsert_trace_submission(sample_submission(&tenant_id, submission_id))
        .await
        .expect("insert precision source submission");

    let hold_id = Uuid::new_v4();
    let hold_write = |released_at: Option<chrono::DateTime<Utc>>| TraceCreditHoldWrite {
        tenant_id: tenant_id.clone(),
        hold_id,
        credit_account_ref: "principal:hold-precision-account".to_string(),
        credit_account_hash: "sha256:hold-precision-account".to_string(),
        reason: TraceCreditHoldReason::AttestationDispute,
        reason_hash: "sha256:hold-precision-reason".to_string(),
        actor_principal_ref: "principal:admin".to_string(),
        released_at,
    };

    let nanosecond_bearing = Utc::now().trunc_subsecs(6) + chrono::Duration::nanoseconds(760);
    assert_ne!(
        nanosecond_bearing.trunc_subsecs(6),
        nanosecond_bearing,
        "fixture must carry sub-microsecond digits for this test to mean anything"
    );
    let stored = backend
        .upsert_trace_credit_hold(hold_write(Some(nanosecond_bearing)))
        .await
        .expect("upsert nanosecond-bearing credit hold release");
    assert_eq!(
        stored.released_at,
        Some(nanosecond_bearing.trunc_subsecs(6)),
        "PostgreSQL truncates a released_at to microseconds; a file mirror handed \
         the untruncated value therefore disagrees with the row forever"
    );
    assert_ne!(
        stored.released_at,
        Some(nanosecond_bearing),
        "an untruncated released_at cannot round-trip, so the reconciliation's \
         equality check reports drift that is not there"
    );

    let microsecond_only = nanosecond_bearing.trunc_subsecs(6);
    let stored = backend
        .upsert_trace_credit_hold(hold_write(Some(microsecond_only)))
        .await
        .expect("upsert microsecond-truncated credit hold release");
    assert_eq!(
        stored.released_at,
        Some(microsecond_only),
        "a microsecond-truncated released_at must round-trip exactly; that is what \
         lets credit_hold_release_mismatch_ids stay an exact-equality check"
    );

    cleanup_tenant(&backend, &tenant_id).await;
}

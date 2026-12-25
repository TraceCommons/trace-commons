// Copyright (C) 2026 K&Z Partners LLC
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fit and evaluate a local credit estimate table from label-only rows.
//!
//! The contributor app estimates a waiting session's credit on the device,
//! from content-free features (`lef1`, in
//! [`trace_commons_protocol::local_credit_estimate`]) looked up in a published
//! table. This module is the server half: given one label-only row per scored
//! decision, it fits the table's weights and tiers on the earlier part of the
//! corpus, measures them on the later part against the go/no-go bar
//! (OWNER DECISION E9), and emits a candidate table. A candidate that misses
//! the bar is a one-tier table whose band is the held-out p10-p90: still
//! true, and with no ranking effect.
//!
//! It also fits the v2 settlement table ([`fit_settlement_table`]): the same
//! tiers, each priced as the mean settled `trace_credit` award, and a ratio
//! band measured on random batches of the held-out part.
//!
//! Pure: no storage, no network, no clock, and no randomness the caller
//! does not seed. Rows carry features and labels only, never an id or
//! content. Scores are computed with the protocol's own [`estimate_score`]
//! so the fit and the device cannot differ.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use rand::SeedableRng as _;
use rand::rngs::StdRng;
use serde::Serialize;
use trace_commons_protocol::local_credit_estimate::{
    BUILT_IN_ESTIMATE_BYTES_PER_TOKEN, BUILT_IN_ESTIMATE_CHUNK_CAP,
    BUILT_IN_ESTIMATE_CHUNK_TARGET_TOKENS, ESTIMATE_DISPLAY_STEP, ESTIMATE_MAX_ABS_WEIGHT,
    ESTIMATE_MAX_DISPLAYED_CREDIT, ESTIMATE_MAX_TIERS, ESTIMATE_TABLE_SCHEMA_VERSION, EstimateBand,
    EstimateTerm, EstimateWeight, LOCAL_ESTIMATE_FEATURES_VERSION, LocalEstimateFeatures,
    LocalEstimateTable, estimate_score,
};
use trace_commons_protocol::settlement_estimate::{
    AggregateBand, SETTLEMENT_INSTRUMENT_ID, SETTLEMENT_TABLE_SCHEMA_VERSION,
    SettlementEstimateTable, SettlementTier,
};

use crate::rescore_distribution::MIN_ROWS_FOR_PERCENTILES;

/// Share of the corpus, oldest first by `decided_at`, the table is fit on;
/// the rest is held out. A time split, because the deployment question is
/// whether last month's table predicts this month.
/// OWNER DECISION E9.
pub const ESTIMATE_FIT_TRAIN_SHARE: f64 = 0.70;

/// Minimum held-out Spearman correlation between the score and displayed
/// credit. OWNER DECISION E9.
pub const ESTIMATE_MIN_SPEARMAN: f64 = 0.30;

/// Minimum Spearman gain over ranking by `user_messages` alone, the
/// server-computable stand-in for the incumbent order. OWNER DECISION E9.
pub const ESTIMATE_MIN_SPEARMAN_GAIN: f64 = 0.10;

/// Minimum held-out tier agreement above the majority-class baseline.
/// OWNER DECISION E9.
pub const ESTIMATE_MIN_TIER_GAIN: f64 = 0.10;

/// Minimum share of held-out displayed credit inside its predicted tier's
/// band (nominal 0.80 for a p10-p90 band). OWNER DECISION E9.
pub const ESTIMATE_MIN_BAND_COVERAGE: f64 = 0.75;

/// A published tier must rest on at least this many decisions; a tier under
/// it merges into its neighbour. OWNER DECISION E10.
pub const ESTIMATE_MIN_TIER_ROWS: usize = 50;

/// A published tier must rest on decisions from at least this many tenants;
/// a tier under it merges into its neighbour. OWNER DECISION E10.
pub const ESTIMATE_MIN_TIER_TENANTS: usize = 5;

/// Band ends: p10 and p90 of displayed credit. OWNER DECISION E3.
pub const ESTIMATE_BAND_LOW_QUANTILE: f64 = 0.10;
/// See [`ESTIMATE_BAND_LOW_QUANTILE`]. OWNER DECISION E3.
pub const ESTIMATE_BAND_HIGH_QUANTILE: f64 = 0.90;

/// Only decisions scored under this credit-quality calibration train a
/// table, and the table is labelled `cq<version>`. Spec section 4.3, item 1:
/// "Only calibration-version-3 rows train a V3 table". OWNER DECISION E9.
pub const ESTIMATE_FIT_CALIBRATION_VERSION: i32 = 3;

/// The terms a fit may weight, in a fixed order.
pub const ESTIMATE_FIT_TERMS: [EstimateTerm; 8] = [
    EstimateTerm::LnContentBytes,
    EstimateTerm::Capped,
    EstimateTerm::ToolResultShare,
    EstimateTerm::AgentProseShare,
    EstimateTerm::ByteEntropy,
    EstimateTerm::DeflateRatio,
    EstimateTerm::UserMessagesCapped,
    EstimateTerm::LnDistinctTools,
];

/// Ridge term added to the standardized normal equations so a collinear
/// pair of features still solves. Small enough not to move a well-posed fit.
const RIDGE_LAMBDA: f64 = 1.0e-6;

/// The `credit_withheld_reason` labels the gate stamps on a decision it
/// recorded without scoring because the content already had one. Mirrors
/// the ingest binary's list, which the contributor status read uses.
pub const ESTIMATE_DUPLICATE_WITHHELD_REASONS: [&str; 2] = ["skipped_duplicate", "cached"];

/// Why a decision displays as 0 rather than as a scored figure. Bands
/// exclude these (OWNER DECISION E6); the table publishes their share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EstimateWithheldLabel {
    /// `skipped_duplicate` or `cached`.
    Duplicate,
    /// Scored, with credit quality 0 (the anomaly hard-withhold).
    ZeroQuality,
    /// Any other withheld reason the gate recorded.
    Other,
}

/// Label a decision for the eval, or `None` when it carries no label yet
/// (no credit quality and no withheld reason: still being scored).
#[must_use]
pub fn eval_label(
    credit_quality_micros: Option<i64>,
    credit_withheld_reason: Option<&str>,
) -> Option<Option<EstimateWithheldLabel>> {
    match (credit_quality_micros, credit_withheld_reason) {
        (Some(q), _) if q > 0 => Some(None),
        (Some(_), _) => Some(Some(EstimateWithheldLabel::ZeroQuality)),
        (None, Some(reason)) if ESTIMATE_DUPLICATE_WITHHELD_REASONS.contains(&reason) => {
            Some(Some(EstimateWithheldLabel::Duplicate))
        }
        (None, Some(_)) => Some(Some(EstimateWithheldLabel::Other)),
        (None, None) => None,
    }
}

/// One label-only row, as the eval route returns it. No submission id, no
/// trace id, no decision time, no content, and no value stored beside a
/// submission id that would join the row back to it: the label is the
/// displayed credit, not the exact credit quality, and the tenant is a
/// per-run tag, not a hash anyone holding the tenant id could recompute.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EstimateEvalRow {
    pub features: LocalEstimateFeatures,
    /// [`displayed_credit`] of the decision's credit quality: rounded to 2
    /// decimals, which is all the fit uses. `None` on a withheld decision.
    pub displayed_credit: Option<f64>,
    pub credit_quality_calibration_version: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub withheld: Option<EstimateWithheldLabel>,
    /// The row's tenant, as a tag assigned in a random order for this one
    /// run: rows sharing a tenant share a tag, for the per-tier tenant
    /// floor, and the tag means nothing outside the run.
    pub tenant_tag: String,
}

/// A row plus the decision time the split needs. The time never leaves the
/// server.
#[derive(Debug, Clone, PartialEq)]
pub struct EstimateFitInput {
    pub row: EstimateEvalRow,
    pub decided_at: DateTime<Utc>,
}

/// What a fit reports. Aggregates only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EstimateFitReport {
    /// Rows in the fit window / held out, scored under the trained
    /// calibration with every fitted feature known.
    pub fit_rows: usize,
    pub held_out_rows: usize,
    /// Withheld rows in the fit window, and their share of the window's
    /// labelled rows.
    pub fit_withheld_rows: usize,
    pub withheld_share: Option<f64>,
    /// Tiers placed before and after the E10 merge.
    pub tiers_before_merge: usize,
    pub tiers: usize,
    pub spearman: Option<f64>,
    pub baseline_spearman: Option<f64>,
    pub tier_agreement: Option<f64>,
    pub majority_baseline: Option<f64>,
    pub band_coverage: Option<f64>,
    /// Every E9 check passed and the candidate has more than one tier.
    pub passed: bool,
    /// Names of the checks that did not pass.
    pub failed_checks: Vec<&'static str>,
    /// The candidate table, validated. Absent with `no_table_reason`.
    pub table: Option<LocalEstimateTable>,
    pub no_table_reason: Option<&'static str>,
}

struct Scored<'a> {
    features: &'a LocalEstimateFeatures,
    displayed: f64,
    tenant: &'a str,
}

/// Displayed credit for a credit quality: `round(10 * q, 2)`, as the
/// contributor status read presents it.
#[must_use]
pub fn displayed_credit(credit_quality_micros: i64) -> f64 {
    let q = credit_quality_micros.clamp(0, 1_000_000) as f64 / 1_000_000.0;
    (10.0 * q * 100.0).round() / 100.0
}

fn base_table(version: String) -> LocalEstimateTable {
    LocalEstimateTable {
        schema_version: ESTIMATE_TABLE_SCHEMA_VERSION,
        features_version: LOCAL_ESTIMATE_FEATURES_VERSION.to_string(),
        version,
        credit_quality_calibration: format!("cq{ESTIMATE_FIT_CALIBRATION_VERSION}"),
        bytes_per_token: BUILT_IN_ESTIMATE_BYTES_PER_TOKEN,
        chunk_target_tokens: BUILT_IN_ESTIMATE_CHUNK_TARGET_TOKENS,
        chunk_cap: BUILT_IN_ESTIMATE_CHUNK_CAP,
        weights: Vec::new(),
        cut_offs: Vec::new(),
        bands: Vec::new(),
        withheld_share: None,
    }
}

/// Fit, evaluate and emit a candidate table. See the module docs.
#[must_use]
pub fn fit_estimate_table(inputs: &[EstimateFitInput]) -> EstimateFitReport {
    let mut report = EstimateFitReport {
        fit_rows: 0,
        held_out_rows: 0,
        fit_withheld_rows: 0,
        withheld_share: None,
        tiers_before_merge: 0,
        tiers: 0,
        spearman: None,
        baseline_spearman: None,
        tier_agreement: None,
        majority_baseline: None,
        band_coverage: None,
        passed: false,
        failed_checks: Vec::new(),
        table: None,
        no_table_reason: None,
    };

    // Labelled rows only: scored under the trained calibration, or withheld.
    let mut labelled: Vec<&EstimateFitInput> = inputs
        .iter()
        .filter(|input| {
            input.row.withheld.is_some()
                || input.row.credit_quality_calibration_version
                    == Some(ESTIMATE_FIT_CALIBRATION_VERSION)
        })
        .collect();
    labelled.sort_by_key(|input| input.decided_at);
    let Some(last) = labelled.last() else {
        report.no_table_reason = Some("no_labelled_rows");
        return report;
    };
    let version = format!("f{}", last.decided_at.format("%Y%m%d"));
    let split = ((labelled.len() as f64) * ESTIMATE_FIT_TRAIN_SHARE).floor() as usize;
    let (fit_window, held_window) = labelled.split_at(split);

    let reference = base_table(version.clone());
    let fit: Vec<Scored<'_>> = fit_window
        .iter()
        .filter_map(|input| usable(input, &reference))
        .collect();
    let held: Vec<Scored<'_>> = held_window
        .iter()
        .filter_map(|input| usable(input, &reference))
        .collect();
    report.fit_rows = fit.len();
    report.held_out_rows = held.len();
    report.fit_withheld_rows = fit_window
        .iter()
        .filter(|input| input.row.withheld.is_some())
        .count();
    let fit_labelled = report.fit_withheld_rows + fit.len();
    report.withheld_share =
        (fit_labelled > 0).then_some(report.fit_withheld_rows as f64 / fit_labelled as f64);

    if held.len() < MIN_ROWS_FOR_PERCENTILES {
        report.no_table_reason = Some("insufficient_held_out_rows");
        return report;
    }

    let candidate = fitted_candidate(&fit, &reference, &mut report);
    if let Some(table) = candidate {
        evaluate(&table, &fit, &held, &mut report);
        if report.passed {
            report.table = finish(table, report.withheld_share, &mut report);
            // A pass always carries its table: one validation refused is
            // not a pass, whatever the checks said.
            if report.table.is_none() {
                report.passed = false;
                report.failed_checks.push("table_validation");
            }
            return report;
        }
    } else if report.failed_checks.is_empty() {
        report.failed_checks.push("fit");
    }

    // The bar was missed: one tier, the held-out band, no weights.
    report.passed = false;
    let tenants: BTreeSet<&str> = held.iter().map(|s| s.tenant).collect();
    if held.len() < ESTIMATE_MIN_TIER_ROWS || tenants.len() < ESTIMATE_MIN_TIER_TENANTS {
        report.no_table_reason = Some("below_non_personal_floor");
        return report;
    }
    let mut ys: Vec<f64> = held.iter().map(|s| s.displayed).collect();
    ys.sort_by(f64::total_cmp);
    let mut table = base_table(version);
    table.bands = vec![display_band(&ys)];
    report.table = finish(table, report.withheld_share, &mut report);
    report
}

/// A scored row the fit can use: trained calibration, not withheld, known
/// features for every fitted term (or the device could not score it).
fn usable<'a>(input: &'a EstimateFitInput, reference: &LocalEstimateTable) -> Option<Scored<'a>> {
    if input.row.withheld.is_some() {
        return None;
    }
    let displayed = input.row.displayed_credit?;
    let features = &input.row.features;
    fit_terms_known(features, reference).then(|| Scored {
        features,
        displayed,
        tenant: &input.row.tenant_tag,
    })
}

/// Features the device could score under a fitted table: this features
/// version, some content, and every fitted term known.
fn fit_terms_known(features: &LocalEstimateFeatures, reference: &LocalEstimateTable) -> bool {
    features.version == LOCAL_ESTIMATE_FEATURES_VERSION
        && features.content_bytes > 0
        && ESTIMATE_FIT_TERMS
            .iter()
            .all(|term| features.term_value(*term, reference).is_some())
}

/// The p10-p90 band of an ascending, non-empty slice of displayed credit,
/// clamped to what the device can show: no lower than one display step
/// (the device never shows "about 0") and no higher than the most credit a
/// trace displays. Without the clamp a low-credit tier's p10 falls under
/// the step and validation refuses the whole table.
fn display_band(sorted: &[f64]) -> EstimateBand {
    let low = quantile(sorted, ESTIMATE_BAND_LOW_QUANTILE)
        .clamp(ESTIMATE_DISPLAY_STEP, ESTIMATE_MAX_DISPLAYED_CREDIT);
    let high =
        quantile(sorted, ESTIMATE_BAND_HIGH_QUANTILE).clamp(low, ESTIMATE_MAX_DISPLAYED_CREDIT);
    EstimateBand { low, high }
}

fn finish(
    mut table: LocalEstimateTable,
    withheld_share: Option<f64>,
    report: &mut EstimateFitReport,
) -> Option<LocalEstimateTable> {
    table.withheld_share = withheld_share;
    match table.validate() {
        Ok(()) => Some(table),
        Err(_) => {
            report.no_table_reason = Some("candidate_refused_by_validation");
            None
        }
    }
}

/// Weights, cut-offs and bands from the fit window, or `None` when no
/// multi-tier table can be built.
fn fitted_candidate(
    fit: &[Scored<'_>],
    reference: &LocalEstimateTable,
    report: &mut EstimateFitReport,
) -> Option<LocalEstimateTable> {
    let placement = match place_tiers(fit, reference) {
        Ok(placement) => placement,
        Err(PlacementFailure::Check(check)) => {
            report.failed_checks.push(check);
            return None;
        }
        Err(PlacementFailure::Unsolved) => return None,
        Err(PlacementFailure::OneTier { tiers_before_merge }) => {
            report.tiers_before_merge = tiers_before_merge;
            report.tiers = 1;
            report.failed_checks.push("one_tier_after_floor");
            return None;
        }
    };
    report.tiers_before_merge = placement.tiers_before_merge;
    let Placement {
        mut table, scores, ..
    } = placement;
    report.tiers = table.cut_offs.len() + 1;
    let ys: Vec<f64> = fit.iter().map(|s| s.displayed).collect();
    let mut bands = Vec::with_capacity(table.cut_offs.len() + 1);
    for tier in 0..=table.cut_offs.len() {
        let mut in_tier: Vec<f64> = scores
            .iter()
            .zip(&ys)
            .filter(|(score, _)| tier_of(**score, &table.cut_offs) == tier)
            .map(|(_, y)| *y)
            .collect();
        in_tier.sort_by(f64::total_cmp);
        bands.push(display_band(&in_tier));
    }
    table.bands = bands;
    Some(table)
}

/// Weights and cut-offs placed on a fit window, before any band or mean is
/// attached: `table` is the reference with `weights` and `cut_offs` set and
/// no bands, and `scores` is each fit row's score under it, in order.
struct Placement {
    table: LocalEstimateTable,
    scores: Vec<f64>,
    tiers_before_merge: usize,
}

/// Why no multi-tier placement exists.
enum PlacementFailure {
    /// A named check failed (`fit_rows`, `weights_out_of_range`, `fit`).
    Check(&'static str),
    /// The normal equations did not solve.
    Unsolved,
    /// Every cut-off merged away under the E10 floor.
    OneTier { tiers_before_merge: usize },
}

/// Fit weights by least squares of each row's `displayed` value on
/// [`ESTIMATE_FIT_TERMS`], then cut tiers at the score quantiles and merge
/// any tier under the E10 floor. Shared by the display fit and the
/// settlement fit, so both place tiers the same way.
fn place_tiers(
    fit: &[Scored<'_>],
    reference: &LocalEstimateTable,
) -> Result<Placement, PlacementFailure> {
    if fit.len() < ESTIMATE_MIN_TIER_ROWS * 2 {
        return Err(PlacementFailure::Check("fit_rows"));
    }
    let ys: Vec<f64> = fit.iter().map(|s| s.displayed).collect();
    let xs: Vec<Vec<f64>> = fit
        .iter()
        .map(|s| {
            ESTIMATE_FIT_TERMS
                .iter()
                .map(|term| s.features.term_value(*term, reference).unwrap_or(0.0))
                .collect()
        })
        .collect();
    let weights = least_squares(&xs, &ys).ok_or(PlacementFailure::Unsolved)?;
    if weights
        .iter()
        .any(|w| !w.is_finite() || w.abs() > ESTIMATE_MAX_ABS_WEIGHT)
    {
        return Err(PlacementFailure::Check("weights_out_of_range"));
    }
    let mut table = reference.clone();
    table.weights = ESTIMATE_FIT_TERMS
        .iter()
        .zip(&weights)
        .filter(|(_, w)| **w != 0.0)
        .map(|(term, w)| EstimateWeight {
            term: *term,
            weight: *w,
        })
        .collect();

    let scores: Vec<f64> = fit
        .iter()
        .map(|s| estimate_score(s.features, &table).unwrap_or(f64::NAN))
        .collect();
    if scores.iter().any(|s| !s.is_finite()) {
        return Err(PlacementFailure::Check("fit"));
    }
    let mut sorted = scores.clone();
    sorted.sort_by(f64::total_cmp);
    let mut cut_offs: Vec<f64> = (1..ESTIMATE_MAX_TIERS)
        .map(|k| quantile(&sorted, k as f64 / ESTIMATE_MAX_TIERS as f64))
        .collect();
    cut_offs.dedup_by(|a, b| a <= b);
    cut_offs.retain(|cut| *cut > sorted[0]);
    let tiers_before_merge = cut_offs.len() + 1;
    merge_under_floor(&mut cut_offs, &scores, fit);
    if cut_offs.is_empty() {
        return Err(PlacementFailure::OneTier { tiers_before_merge });
    }
    table.cut_offs = cut_offs;
    Ok(Placement {
        table,
        scores,
        tiers_before_merge,
    })
}

/// Remove cut-offs until every tier has [`ESTIMATE_MIN_TIER_ROWS`] rows from
/// [`ESTIMATE_MIN_TIER_TENANTS`] tenants. The smallest failing tier merges
/// into its smaller neighbour.
fn merge_under_floor(cut_offs: &mut Vec<f64>, scores: &[f64], fit: &[Scored<'_>]) {
    while !cut_offs.is_empty() {
        let tiers = cut_offs.len() + 1;
        let mut rows = vec![0usize; tiers];
        let mut tenants: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); tiers];
        for (score, scored) in scores.iter().zip(fit) {
            let tier = tier_of(*score, cut_offs);
            rows[tier] += 1;
            tenants[tier].insert(scored.tenant);
        }
        let failing = (0..tiers)
            .filter(|t| {
                rows[*t] < ESTIMATE_MIN_TIER_ROWS || tenants[*t].len() < ESTIMATE_MIN_TIER_TENANTS
            })
            .min_by_key(|t| rows[*t]);
        let Some(tier) = failing else {
            return;
        };
        // Cut-off `i` separates tier `i` from tier `i + 1`.
        let remove = if tier == 0 {
            0
        } else if tier == tiers - 1 || rows[tier - 1] <= rows[tier + 1] {
            tier - 1
        } else {
            tier
        };
        cut_offs.remove(remove);
    }
}

fn tier_of(score: f64, cut_offs: &[f64]) -> usize {
    cut_offs.iter().filter(|cut| score >= **cut).count()
}

fn evaluate(
    table: &LocalEstimateTable,
    fit: &[Scored<'_>],
    held: &[Scored<'_>],
    report: &mut EstimateFitReport,
) {
    let held_scores: Vec<f64> = held
        .iter()
        .map(|s| estimate_score(s.features, table).unwrap_or(f64::NAN))
        .collect();
    let ys: Vec<f64> = held.iter().map(|s| s.displayed).collect();
    let users: Vec<f64> = held
        .iter()
        .map(|s| f64::from(s.features.user_messages))
        .collect();
    report.spearman = spearman(&held_scores, &ys);
    report.baseline_spearman = spearman(&users, &ys);

    // The actual tier of a held-out row: its displayed credit cut at the fit
    // window's displayed-credit quantiles matching each score cut-off.
    let fit_scores: Vec<f64> = fit
        .iter()
        .map(|s| estimate_score(s.features, table).unwrap_or(f64::NAN))
        .collect();
    let mut fit_ys: Vec<f64> = fit.iter().map(|s| s.displayed).collect();
    fit_ys.sort_by(f64::total_cmp);
    let y_cuts: Vec<f64> = table
        .cut_offs
        .iter()
        .map(|cut| {
            let below = fit_scores.iter().filter(|s| **s < *cut).count();
            quantile(&fit_ys, below as f64 / fit_scores.len() as f64)
        })
        .collect();
    let tiers = table.cut_offs.len() + 1;
    let mut actual_counts = vec![0usize; tiers];
    let mut agree = 0usize;
    let mut covered = 0usize;
    for (score, y) in held_scores.iter().zip(&ys) {
        let predicted = tier_of(*score, &table.cut_offs);
        let actual = tier_of(*y, &y_cuts);
        actual_counts[actual] += 1;
        agree += usize::from(predicted == actual);
        let band = &table.bands[predicted];
        covered += usize::from(*y >= band.low && *y <= band.high);
    }
    let n = held.len() as f64;
    let agreement = agree as f64 / n;
    let majority = actual_counts.iter().copied().max().unwrap_or(0) as f64 / n;
    let coverage = covered as f64 / n;
    report.tier_agreement = Some(agreement);
    report.majority_baseline = Some(majority);
    report.band_coverage = Some(coverage);

    let mut failed = Vec::new();
    match (report.spearman, report.baseline_spearman) {
        (Some(rho), baseline) => {
            if rho < ESTIMATE_MIN_SPEARMAN {
                failed.push("spearman");
            }
            // An undefined baseline (every row the same user count) ranks
            // nothing, so it counts as 0 for the gain.
            if rho - baseline.unwrap_or(0.0) < ESTIMATE_MIN_SPEARMAN_GAIN {
                failed.push("spearman_gain");
            }
        }
        (None, _) => failed.push("spearman"),
    }
    if agreement - majority < ESTIMATE_MIN_TIER_GAIN {
        failed.push("tier_gain");
    }
    if coverage < ESTIMATE_MIN_BAND_COVERAGE {
        failed.push("band_coverage");
    }
    report.passed = failed.is_empty();
    report.failed_checks.extend(failed);
}

/// Linear-interpolated quantile of an ascending, non-empty slice.
fn quantile(sorted: &[f64], p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    let position = p * (sorted.len() - 1) as f64;
    let below = position.floor() as usize;
    let above = position.ceil() as usize;
    let fraction = position - below as f64;
    sorted[below] + (sorted[above] - sorted[below]) * fraction
}

/// Average ranks, ties sharing the mean of their positions.
fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let mut ranks = vec![0.0; values.len()];
    let mut start = 0;
    while start < order.len() {
        let mut end = start;
        while end + 1 < order.len() && values[order[end + 1]] == values[order[start]] {
            end += 1;
        }
        let rank = (start + end) as f64 / 2.0;
        for index in &order[start..=end] {
            ranks[*index] = rank;
        }
        start = end + 1;
    }
    ranks
}

/// Spearman's rho, or `None` when either side has no variance or a value is
/// not finite.
fn spearman(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.len() != b.len() || a.len() < 2 || a.iter().chain(b).any(|v| !v.is_finite()) {
        return None;
    }
    let (ra, rb) = (ranks(a), ranks(b));
    let n = ra.len() as f64;
    let (ma, mb) = (ra.iter().sum::<f64>() / n, rb.iter().sum::<f64>() / n);
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (x, y) in ra.iter().zip(&rb) {
        cov += (x - ma) * (y - mb);
        va += (x - ma) * (x - ma);
        vb += (y - mb) * (y - mb);
    }
    (va > 0.0 && vb > 0.0).then(|| cov / (va * vb).sqrt())
}

/// Ordinary least squares with an intercept, on standardized columns, with
/// a tiny ridge. Returns one weight per column on the original scale; a
/// constant column gets weight 0. The intercept is dropped: tiers are cut on
/// the score, so a constant shift moves nothing.
fn least_squares(xs: &[Vec<f64>], ys: &[f64]) -> Option<Vec<f64>> {
    let n = xs.len();
    let k = xs.first()?.len();
    let mean = |j: usize| xs.iter().map(|row| row[j]).sum::<f64>() / n as f64;
    let means: Vec<f64> = (0..k).map(mean).collect();
    let sds: Vec<f64> = (0..k)
        .map(|j| {
            let var = xs
                .iter()
                .map(|row| (row[j] - means[j]).powi(2))
                .sum::<f64>()
                / n as f64;
            var.sqrt()
        })
        .collect();
    let live: Vec<usize> = (0..k).filter(|j| sds[*j] > 1.0e-12).collect();
    let y_mean = ys.iter().sum::<f64>() / n as f64;
    let m = live.len();
    // Normal equations on centred, standardized columns: (Z'Z + lambda I) b = Z'y.
    let mut a = vec![vec![0.0; m + 1]; m];
    for (row, y) in xs.iter().zip(ys) {
        let z: Vec<f64> = live
            .iter()
            .map(|j| (row[*j] - means[*j]) / sds[*j])
            .collect();
        for i in 0..m {
            for jj in 0..m {
                a[i][jj] += z[i] * z[jj];
            }
            a[i][m] += z[i] * (y - y_mean);
        }
    }
    for (i, row) in a.iter_mut().enumerate() {
        row[i] += RIDGE_LAMBDA * n as f64;
    }
    let beta = solve(a)?;
    let mut weights = vec![0.0; k];
    for (slot, j) in live.iter().enumerate() {
        weights[*j] = beta[slot] / sds[*j];
    }
    Some(weights)
}

/// Gaussian elimination with partial pivoting on an augmented matrix.
fn solve(mut a: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let m = a.len();
    for col in 0..m {
        let pivot = (col..m).max_by(|x, y| a[*x][col].abs().total_cmp(&a[*y][col].abs()))?;
        if a[pivot][col].abs() < 1.0e-12 {
            return None;
        }
        a.swap(col, pivot);
        let (upper, lower) = a.split_at_mut(col + 1);
        let pivot_row = &upper[col];
        for row in lower.iter_mut() {
            let factor = row[col] / pivot_row[col];
            for (cell, pivot_cell) in row.iter_mut().zip(pivot_row).skip(col) {
                *cell -= factor * pivot_cell;
            }
        }
    }
    let mut x = vec![0.0; m];
    for row in (0..m).rev() {
        let tail: f64 = ((row + 1)..m).map(|c| a[row][c] * x[c]).sum();
        x[row] = (a[row][m] - tail) / a[row][row];
    }
    Some(x)
}

/// Random batches drawn from the evaluation split to measure how far a
/// batch's settled total strays from its sum of tier means. Spec section 2.
pub const SETTLEMENT_FIT_BATCHES: usize = 200;

/// Traces per batch, or every evaluation row when there are fewer.
pub const SETTLEMENT_FIT_BATCH_SIZE: usize = 20;

/// Atomic units of `trace_credit` per credit in a fitted candidate: the
/// pipeline's microcredit unit.
pub const SETTLEMENT_FIT_ATOMIC_UNITS_PER_CREDIT: u64 = 1_000_000;

/// `version` of every fitted candidate. The operator relabels the table
/// when installing it.
const SETTLEMENT_FIT_VERSION: &str = "fit";

const MICROS: f64 = 1_000_000.0;

/// One label-only settlement row, as the eval route returns it under
/// `target=settlement`. Like [`EstimateEvalRow`]: no submission id, trace
/// id, decision time or content, and a per-run tenant tag. The label is the
/// run's settled `trace_credit` award in atomic units, 0 for a run settled
/// with no award.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettlementEvalRow {
    pub features: LocalEstimateFeatures,
    pub settled_atomic_units: u64,
    pub tenant_tag: String,
}

/// A settlement row plus the decision time the split needs. The time never
/// leaves the server.
#[derive(Debug, Clone, PartialEq)]
pub struct SettlementFitInput {
    pub row: SettlementEvalRow,
    pub decided_at: DateTime<Utc>,
}

/// What a settlement fit reports. Aggregates only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettlementFitReport {
    /// Rows in the fit window / held out whose features the device could
    /// score.
    pub fit_rows: usize,
    pub held_out_rows: usize,
    /// Tiers after the E10 merge.
    pub tiers: usize,
    /// Batches drawn and traces per batch; 0 when none were drawn.
    pub batches: usize,
    pub batch_size: usize,
    /// The seed the batch draw used, so a run can be repeated.
    pub seed: u64,
    /// `sum(actual) / sum(predicted)` over every held-out row.
    pub bias_ratio: Option<f64>,
    /// The candidate table, validated, with no dollar rate and no pricing
    /// version: the operator adds both. Absent with `no_table_reason`.
    pub table: Option<SettlementEstimateTable>,
    pub no_table_reason: Option<&'static str>,
}

/// The rows of `window` the device could score, as [`Scored`] rows whose
/// `displayed` value is the award in credits, beside the award in atomic
/// units.
fn scored_settlement<'a>(
    window: &[&'a SettlementFitInput],
    reference: &LocalEstimateTable,
) -> (Vec<Scored<'a>>, Vec<u64>) {
    window
        .iter()
        .filter(|input| fit_terms_known(&input.row.features, reference))
        .map(|input| {
            let award = input.row.settled_atomic_units;
            (
                Scored {
                    features: &input.row.features,
                    displayed: award as f64 / SETTLEMENT_FIT_ATOMIC_UNITS_PER_CREDIT as f64,
                    tenant: &input.row.tenant_tag,
                },
                award,
            )
        })
        .unzip()
}

/// Fit a settlement table: tiers placed as [`fit_estimate_table`] places
/// them on the earlier part of the corpus, each tier's mean settled award
/// (zeros included) and zero share from that part, and the aggregate band
/// from seeded random batches of the later part. Spec section 2.
#[must_use]
pub fn fit_settlement_table(
    inputs: &[SettlementFitInput],
    seed: u64,
    published_at: DateTime<Utc>,
) -> SettlementFitReport {
    let mut report = SettlementFitReport {
        fit_rows: 0,
        held_out_rows: 0,
        tiers: 0,
        batches: 0,
        batch_size: 0,
        seed,
        bias_ratio: None,
        table: None,
        no_table_reason: None,
    };
    let mut ordered: Vec<&SettlementFitInput> = inputs.iter().collect();
    ordered.sort_by_key(|input| input.decided_at);
    if ordered.is_empty() {
        report.no_table_reason = Some("no_labelled_rows");
        return report;
    }
    let split = ((ordered.len() as f64) * ESTIMATE_FIT_TRAIN_SHARE).floor() as usize;
    let (fit_window, held_window) = ordered.split_at(split);

    // Least squares runs on credits, not atomic units: tiers are cut on the
    // score, which scales with the labels, so the scale moves no row across
    // a tier, and in credits the weights stay inside the validator's bound.
    let reference = base_table(SETTLEMENT_FIT_VERSION.to_string());
    let (fit, fit_awards) = scored_settlement(fit_window, &reference);
    let (held, held_awards) = scored_settlement(held_window, &reference);
    report.fit_rows = fit.len();
    report.held_out_rows = held.len();
    if held.len() < MIN_ROWS_FOR_PERCENTILES {
        report.no_table_reason = Some("insufficient_held_out_rows");
        return report;
    }

    let placement = match place_tiers(&fit, &reference) {
        Ok(placement) => placement,
        Err(failure) => {
            report.no_table_reason = Some(match failure {
                PlacementFailure::Check(check) => check,
                PlacementFailure::Unsolved => "fit",
                PlacementFailure::OneTier { .. } => {
                    report.tiers = 1;
                    "one_tier_after_floor"
                }
            });
            return report;
        }
    };
    let cut_offs = placement.table.cut_offs.clone();
    let tier_count = cut_offs.len() + 1;
    report.tiers = tier_count;

    // Tier means count a run settled at zero as 0 (S5); the zero share is
    // explanatory only.
    let mut sums = vec![0u128; tier_count];
    let mut rows = vec![0u128; tier_count];
    let mut zeros = vec![0u128; tier_count];
    for (score, award) in placement.scores.iter().zip(&fit_awards) {
        let tier = tier_of(*score, &cut_offs);
        sums[tier] += u128::from(*award);
        rows[tier] += 1;
        zeros[tier] += u128::from(*award == 0);
    }
    let mut tiers = Vec::with_capacity(tier_count);
    for tier in 0..tier_count {
        let count = rows[tier];
        // An empty tier (none survives the E10 floor) has no mean: refused
        // as not positive.
        let mean = (sums[tier] + count / 2)
            .checked_div(count)
            .map_or(0, |mean| u64::try_from(mean).unwrap_or(u64::MAX));
        if mean == 0 {
            report.no_table_reason = Some("tier_mean_not_positive");
            return report;
        }
        let share = (zeros[tier] * 1_000_000 + count / 2) / count;
        tiers.push(SettlementTier {
            mean_atomic_units: mean,
            withheld_share_micros: u32::try_from(share).unwrap_or(u32::MAX),
        });
    }
    let mut table = SettlementEstimateTable {
        schema_version: SETTLEMENT_TABLE_SCHEMA_VERSION,
        features_version: LOCAL_ESTIMATE_FEATURES_VERSION.to_string(),
        version: SETTLEMENT_FIT_VERSION.to_string(),
        pricing_version: None,
        instrument_id: SETTLEMENT_INSTRUMENT_ID.to_string(),
        atomic_units_per_credit: SETTLEMENT_FIT_ATOMIC_UNITS_PER_CREDIT,
        usd_micros_per_credit: None,
        published_at,
        bytes_per_token: reference.bytes_per_token,
        chunk_target_tokens: reference.chunk_target_tokens,
        chunk_cap: reference.chunk_cap,
        weights: placement.table.weights,
        cut_offs,
        tiers,
        // Replaced below, once the batches are drawn.
        aggregate_band: AggregateBand {
            low_ratio_micros: 1,
            high_ratio_micros: 1,
        },
        fit_rows: fit.len() as u64,
    };

    // Each held-out row's prediction is its tier mean, looked up the way
    // the device looks it up.
    let pairs: Vec<(u128, u128)> = held
        .iter()
        .zip(&held_awards)
        .filter_map(|(scored, award)| {
            table
                .expected_atomic_units(scored.features)
                .map(|predicted| (u128::from(*award), u128::from(predicted)))
        })
        .collect();
    if pairs.len() < MIN_ROWS_FOR_PERCENTILES {
        report.no_table_reason = Some("insufficient_held_out_rows");
        return report;
    }
    let ratio = |(actual, predicted): (u128, u128)| actual as f64 / predicted as f64;
    let total = pairs
        .iter()
        .fold((0u128, 0u128), |(a, p), (actual, predicted)| {
            (a + actual, p + predicted)
        });
    report.bias_ratio = Some(ratio(total));

    // Means are positive, so no batch has a predicted total of 0.
    let batch_size = SETTLEMENT_FIT_BATCH_SIZE.min(pairs.len());
    report.batches = SETTLEMENT_FIT_BATCHES;
    report.batch_size = batch_size;
    let mut rng = StdRng::seed_from_u64(seed);
    let mut ratios: Vec<f64> = (0..SETTLEMENT_FIT_BATCHES)
        .map(|_| {
            let batch = rand::seq::index::sample(&mut rng, pairs.len(), batch_size);
            ratio(batch.iter().fold((0u128, 0u128), |(a, p), index| {
                (a + pairs[index].0, p + pairs[index].1)
            }))
        })
        .collect();
    ratios.sort_by(f64::total_cmp);
    let micros = |r: f64| (r * MICROS).round().clamp(0.0, u64::MAX as f64) as u64;
    let low = micros(quantile(&ratios, ESTIMATE_BAND_LOW_QUANTILE));
    let high = micros(quantile(&ratios, ESTIMATE_BAND_HIGH_QUANTILE)).max(low);
    if low == 0 {
        report.no_table_reason = Some("aggregate_band_low_zero");
        return report;
    }
    table.aggregate_band = AggregateBand {
        low_ratio_micros: low,
        high_ratio_micros: high,
    };
    match table.validate() {
        Ok(()) => report.table = Some(table),
        Err(_) => report.no_table_reason = Some("candidate_refused"),
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use trace_commons_protocol::local_credit_estimate::{
        EstimateRole, LocalEstimateAccumulator, estimate,
    };

    /// A deterministic pseudo-random stream, so every outcome is fixed.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn features(content_bytes: usize, user_messages: usize, tools: usize) -> LocalEstimateFeatures {
        let user = "u".repeat(8);
        let body = "abcdefghij".repeat(content_bytes / 10 + 1);
        let names: Vec<String> = (0..tools).map(|i| format!("tool{i}")).collect();
        let mut acc = LocalEstimateAccumulator::new();
        for _ in 0..user_messages {
            acc.accumulate(EstimateRole::User, Some(&user), None);
        }
        acc.accumulate(
            EstimateRole::Assistant,
            Some(&body[..content_bytes / 2]),
            None,
        );
        for name in &names {
            acc.accumulate(EstimateRole::Other, Some("call"), Some(name));
        }
        acc.accumulate(
            EstimateRole::ToolResult,
            Some(&body[..content_bytes / 2]),
            None,
        );
        acc.finish()
    }

    fn at(i: usize) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 1, 0, 0, 0).unwrap() + chrono::Duration::minutes(i as i64)
    }

    /// `n` scored rows over `tenants` tenants. With `signal`, displayed
    /// credit rises with content size; without, it ignores the features.
    fn rows(n: usize, tenants: usize, signal: bool, seed: u64) -> Vec<EstimateFitInput> {
        rows_shaped(n, tenants, signal, seed, false)
    }

    /// With `fixed_shape`, every row has the same user and tool counts, so
    /// the score orders rows by content size alone.
    fn rows_shaped(
        n: usize,
        tenants: usize,
        signal: bool,
        seed: u64,
        fixed_shape: bool,
    ) -> Vec<EstimateFitInput> {
        let mut rng = Lcg(seed);
        (0..n)
            .map(|i| {
                let size = (200.0 * (8.0f64).powf(rng.next() * 3.0)) as usize;
                let users = 1 + (rng.next() * 15.0) as usize;
                let noise = rng.next();
                let displayed = if signal {
                    0.35 * (size as f64).ln() - 0.6 + 0.3 * noise
                } else {
                    1.3 + 1.6 * noise
                };
                EstimateFitInput {
                    row: EstimateEvalRow {
                        features: if fixed_shape {
                            features(size, 3, 1)
                        } else {
                            features(size, users, 1 + i % 3)
                        },
                        displayed_credit: Some(displayed_credit(
                            (displayed * 100_000.0).round() as i64
                        )),
                        credit_quality_calibration_version: Some(3),
                        withheld: None,
                        tenant_tag: format!("t{}", i % tenants),
                    },
                    decided_at: at(i),
                }
            })
            .collect()
    }

    #[test]
    fn eval_label_tells_scored_withheld_and_unlabelled_apart() {
        assert_eq!(eval_label(Some(150_000), None), Some(None));
        assert_eq!(
            eval_label(Some(0), None),
            Some(Some(EstimateWithheldLabel::ZeroQuality))
        );
        assert_eq!(
            eval_label(None, Some("skipped_duplicate")),
            Some(Some(EstimateWithheldLabel::Duplicate))
        );
        assert_eq!(
            eval_label(None, Some("cached")),
            Some(Some(EstimateWithheldLabel::Duplicate))
        );
        assert_eq!(
            eval_label(None, Some("policy_mismatch")),
            Some(Some(EstimateWithheldLabel::Other))
        );
        assert_eq!(eval_label(None, None), None, "unscored is not labelled 0");
    }

    #[test]
    fn a_row_serializes_labels_only() {
        let row = rows(1, 1, true, 7).remove(0).row;
        let value = serde_json::to_value(&row).unwrap();
        let keys: BTreeSet<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            BTreeSet::from([
                "features",
                "displayed_credit",
                "credit_quality_calibration_version",
                "tenant_tag",
            ])
        );
    }

    #[test]
    fn a_predictive_corpus_passes_and_emits_three_valid_tiers() {
        let inputs = rows(600, 12, true, 1);
        let report = fit_estimate_table(&inputs);
        assert!(report.passed, "{report:#?}");
        assert!(report.failed_checks.is_empty(), "{report:#?}");
        assert_eq!(report.fit_rows, 420);
        assert_eq!(report.held_out_rows, 180);
        assert!(report.spearman.unwrap() >= ESTIMATE_MIN_SPEARMAN);
        assert!(
            report.spearman.unwrap() - report.baseline_spearman.unwrap()
                >= ESTIMATE_MIN_SPEARMAN_GAIN
        );
        let table = report.table.expect("a table");
        table.validate().expect("emitted tables validate");
        LocalEstimateTable::from_value(&serde_json::to_value(&table).unwrap())
            .expect("and round-trip through the client's parser");
        assert_eq!(table.tier_count(), 3);
        assert_eq!(table.credit_quality_calibration, "cq3");
        assert_eq!(table.version, format!("f{}", at(599).format("%Y%m%d")));
        // Higher tiers carry higher bands.
        assert!(table.bands[0].high <= table.bands[2].high);
        // The device places a large session above a small one.
        let small = estimate(&features(300, 2, 1), &table).unwrap();
        let large = estimate(&features(90_000, 2, 1), &table).unwrap();
        assert!(small.tier < large.tier, "{small:?} {large:?}");
    }

    #[test]
    fn an_unpredictive_corpus_fails_the_bar_and_emits_one_tier_on_the_held_out_band() {
        let inputs = rows(600, 12, false, 2);
        let report = fit_estimate_table(&inputs);
        assert!(!report.passed);
        assert!(report.failed_checks.contains(&"spearman"), "{report:#?}");
        let table = report.table.expect("a one-tier table");
        table.validate().unwrap();
        assert_eq!(table.tier_count(), 1);
        assert!(table.weights.is_empty() && table.cut_offs.is_empty());
        let mut held: Vec<f64> = inputs[420..]
            .iter()
            .map(|i| i.row.displayed_credit.unwrap())
            .collect();
        held.sort_by(f64::total_cmp);
        assert_eq!(table.bands[0].low, quantile(&held, 0.10));
        assert_eq!(table.bands[0].high, quantile(&held, 0.90));
        // One tier, so the device reports no tier at all.
        assert_eq!(estimate(&features(5_000, 3, 1), &table).unwrap().tier, None);
    }

    #[test]
    fn a_tier_under_the_tenant_floor_merges_into_its_neighbour() {
        let mut inputs = rows_shaped(600, 12, true, 3, true);
        // The top third of the fit window by size, and everything above it,
        // comes from two tenants: that tier fails the tenant floor.
        let mut sizes: Vec<u64> = inputs[..420]
            .iter()
            .map(|i| i.row.features.content_bytes)
            .collect();
        sizes.sort_unstable();
        let top = sizes[280];
        for (i, input) in inputs.iter_mut().enumerate() {
            if input.row.features.content_bytes >= top {
                input.row.tenant_tag = format!("big-{}", i % 2);
            }
        }
        let report = fit_estimate_table(&inputs);
        assert_eq!(report.tiers_before_merge, 3, "{report:#?}");
        assert_eq!(report.tiers, 2, "{report:#?}");
        if let Some(table) = &report.table {
            table.validate().unwrap();
            assert!(table.tier_count() <= 2);
        }
    }

    #[test]
    fn rows_under_another_calibration_do_not_train() {
        let mut inputs = rows(600, 12, true, 4);
        for input in &mut inputs {
            input.row.credit_quality_calibration_version = Some(2);
        }
        let report = fit_estimate_table(&inputs);
        assert_eq!(report.fit_rows, 0);
        assert_eq!(report.no_table_reason, Some("no_labelled_rows"));
        assert!(report.table.is_none());
    }

    #[test]
    fn withheld_rows_feed_the_share_and_never_the_band() {
        let mut inputs = rows(600, 12, true, 5);
        // Every fifth row is a duplicate with no credit quality.
        for (i, input) in inputs.iter_mut().enumerate() {
            if i % 5 == 0 {
                input.row.displayed_credit = None;
                input.row.credit_quality_calibration_version = None;
                input.row.withheld = Some(EstimateWithheldLabel::Duplicate);
            }
        }
        let report = fit_estimate_table(&inputs);
        assert_eq!(report.fit_rows + report.fit_withheld_rows, 420);
        assert_eq!(report.fit_withheld_rows, 84);
        let share = report.withheld_share.unwrap();
        assert!((share - 0.2).abs() < 1e-12, "{share}");
        let table = report.table.expect("a table");
        assert_eq!(table.withheld_share, Some(share));
        assert!(table.bands.iter().all(|band| band.low > 0.0));
    }

    #[test]
    fn too_few_held_out_rows_gives_no_table_rather_than_a_guess() {
        let report = fit_estimate_table(&rows(40, 12, true, 6));
        assert_eq!(report.no_table_reason, Some("insufficient_held_out_rows"));
        assert!(report.table.is_none());
        assert!(!report.passed);
    }

    #[test]
    fn a_fallback_below_the_tenant_floor_gives_no_table() {
        let report = fit_estimate_table(&rows(600, 3, false, 8));
        assert!(!report.passed);
        assert_eq!(report.no_table_reason, Some("below_non_personal_floor"));
        assert!(report.table.is_none());
    }

    #[test]
    fn the_fit_is_deterministic() {
        let inputs = rows(600, 12, true, 9);
        assert_eq!(fit_estimate_table(&inputs), fit_estimate_table(&inputs));
    }

    #[test]
    fn spearman_handles_ties_and_constant_input() {
        assert_eq!(spearman(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]), None);
        let rho = spearman(&[1.0, 2.0, 2.0, 4.0], &[10.0, 20.0, 20.0, 40.0]).unwrap();
        assert!((rho - 1.0).abs() < 1e-12);
        let rho = spearman(&[1.0, 2.0, 3.0], &[3.0, 2.0, 1.0]).unwrap();
        assert!((rho + 1.0).abs() < 1e-12);
    }

    /// Lower every row's displayed credit by `by`, floored at 0.05 so each
    /// row stays scored rather than becoming a zero-quality withhold.
    fn lowered(mut inputs: Vec<EstimateFitInput>, by: f64) -> Vec<EstimateFitInput> {
        for input in &mut inputs {
            let shown = input.row.displayed_credit.unwrap();
            let lower = ((shown - by).max(0.05) * 100.0).round() / 100.0;
            input.row.displayed_credit = Some(lower);
        }
        inputs
    }

    /// Kristi's #1285 review, finding 2: a corpus whose lowest tier
    /// displays under the 0.5 step still emits a table. Its p10 band end is
    /// clamped up to the step the device shows rather than refused by
    /// validation, and a fit that passes always carries a table.
    #[test]
    fn a_low_credit_tier_is_clamped_to_the_display_step() {
        let report = fit_estimate_table(&lowered(rows(600, 12, true, 1), 1.0));
        assert!(!report.passed || report.table.is_some(), "{report:#?}");
        let table = report.table.expect("a table");
        table.validate().expect("emitted tables validate");
        assert_eq!(table.bands[0].low, ESTIMATE_DISPLAY_STEP, "{table:#?}");
        assert!(table.bands.iter().all(|b| b.low <= b.high));
    }

    /// The same for the one-tier fallback: a held-out p10 under the step
    /// is clamped, not refused.
    #[test]
    fn a_low_credit_fallback_band_is_clamped_to_the_display_step() {
        let report = fit_estimate_table(&lowered(rows(600, 12, false, 2), 1.2));
        assert!(!report.passed);
        let table = report.table.expect("a one-tier table");
        table.validate().expect("emitted tables validate");
        assert_eq!(table.tier_count(), 1);
        assert_eq!(table.bands[0].low, ESTIMATE_DISPLAY_STEP);
    }

    /// Rows a settlement fit splits at: the same expression the fit uses.
    fn settlement_split(n: usize) -> usize {
        ((n as f64) * ESTIMATE_FIT_TRAIN_SHARE).floor() as usize
    }

    /// `n` settled rows, alternating by decision time between two
    /// well-separated groups: small traces (a few hundred bytes) and large
    /// ones (tens of thousands). Rows in a group share their features, so
    /// the fitted weights cannot move a row across tiers. `award(i, large,
    /// in_fit)` is the row's synthetic settled award in atomic units.
    fn settlement_inputs(
        n: usize,
        award: impl Fn(usize, bool, bool) -> u64,
    ) -> Vec<SettlementFitInput> {
        let small = features(300, 3, 1);
        let large = features(30_000, 3, 1);
        let split = settlement_split(n);
        (0..n)
            .map(|i| {
                let is_large = i % 2 == 1;
                SettlementFitInput {
                    row: SettlementEvalRow {
                        features: if is_large {
                            large.clone()
                        } else {
                            small.clone()
                        },
                        settled_atomic_units: award(i, is_large, i < split),
                        tenant_tag: format!("t{}", i % 7),
                    },
                    decided_at: at(i),
                }
            })
            .collect()
    }

    fn published() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 20, 0, 0, 0).unwrap()
    }

    /// Awards that vary within each group, so batches differ by draw.
    fn varied_award(i: usize, large: bool, _in_fit: bool) -> u64 {
        if large {
            600_000 + (i as u64 * 104_729 % 17) * 30_000
        } else {
            100_000 + (i as u64 * 7_919 % 13) * 20_000
        }
    }

    #[test]
    fn settlement_fit_is_reproducible_from_a_seed() {
        let inputs = settlement_inputs(200, varied_award);
        let first = fit_settlement_table(&inputs, 7, published());
        assert_eq!(first, fit_settlement_table(&inputs, 7, published()));
        let table = first.table.clone().expect("a candidate");
        assert_eq!(first.seed, 7);
        assert_eq!(first.batches, SETTLEMENT_FIT_BATCHES);
        assert_eq!(first.batch_size, SETTLEMENT_FIT_BATCH_SIZE);
        assert_eq!(first.tiers, 2, "{first:#?}");
        let other = fit_settlement_table(&inputs, 8, published());
        assert_eq!(other.seed, 8);
        let other_table = other.table.expect("a candidate");
        assert_eq!(other_table.tiers, table.tiers);
        assert_eq!(other_table.cut_offs, table.cut_offs);
    }

    #[test]
    fn withheld_rows_count_zero_in_tier_means() {
        // Half the small rows in the fit split settled at zero.
        let inputs = settlement_inputs(200, |i, large, in_fit| match (large, in_fit) {
            (true, _) => 800_000,
            (false, true) if (i / 2) % 2 == 0 => 0,
            (false, _) => 200_000,
        });
        let report = fit_settlement_table(&inputs, 0, published());
        let table = report.table.expect("a candidate");
        let small = &inputs[0].row.features;
        let large = &inputs[1].row.features;
        assert_eq!(table.tier_index(small), Some(0), "{table:#?}");
        assert_eq!(table.tier_index(large), Some(1));
        let fit_small: Vec<u64> = inputs[..settlement_split(200)]
            .iter()
            .filter(|input| input.row.features == *small)
            .map(|input| input.row.settled_atomic_units)
            .collect();
        let zeros = fit_small.iter().filter(|award| **award == 0).count();
        assert_eq!(zeros * 2, fit_small.len());
        assert_eq!(
            table.tiers[0].mean_atomic_units,
            fit_small.iter().sum::<u64>() / fit_small.len() as u64
        );
        assert_eq!(table.tiers[0].mean_atomic_units, 100_000);
        assert_eq!(table.tiers[0].withheld_share_micros, 500_000);
        assert_eq!(table.tiers[1].mean_atomic_units, 800_000);
        assert_eq!(table.tiers[1].withheld_share_micros, 0);
    }

    #[test]
    fn the_bias_check_is_reported() {
        // The evaluation split settles at three times the fit split.
        let inputs = settlement_inputs(200, |_, large, in_fit| {
            let base = if large { 800_000 } else { 200_000 };
            if in_fit { base } else { base * 3 }
        });
        let report = fit_settlement_table(&inputs, 0, published());
        let bias = report.bias_ratio.expect("a bias check");
        assert!((bias - 3.0).abs() < 1e-9, "{bias}");
        let table = report.table.expect("a candidate");
        assert_eq!(table.aggregate_band.low_ratio_micros, 3_000_000);
        assert_eq!(table.aggregate_band.high_ratio_micros, 3_000_000);
    }

    #[test]
    fn the_candidate_has_no_rate_and_no_pricing_version_and_parses() {
        let inputs = settlement_inputs(200, varied_award);
        let report = fit_settlement_table(&inputs, 3, published());
        let table = report.table.expect("a candidate");
        assert_eq!(table.usd_micros_per_credit, None);
        assert_eq!(table.pricing_version, None);
        assert_eq!(
            table.atomic_units_per_credit,
            SETTLEMENT_FIT_ATOMIC_UNITS_PER_CREDIT
        );
        assert_eq!(table.published_at, published());
        assert_eq!(table.fit_rows, report.fit_rows as u64);
        assert!(!table.drawable_at(published()), "no rate, so not drawable");
        let value = serde_json::to_value(&table).expect("serializes");
        assert!(value.get("usd_micros_per_credit").is_none());
        assert!(value.get("pricing_version").is_none());
        assert_eq!(
            SettlementEstimateTable::from_value(&value).expect("the client parser accepts it"),
            table
        );
    }

    #[test]
    fn an_all_zero_eval_split_returns_no_table() {
        let inputs = settlement_inputs(200, |_, large, in_fit| match (large, in_fit) {
            (_, false) => 0,
            (true, true) => 800_000,
            (false, true) => 200_000,
        });
        let report = fit_settlement_table(&inputs, 0, published());
        assert_eq!(report.table, None);
        assert_eq!(report.no_table_reason, Some("aggregate_band_low_zero"));
        assert_eq!(report.bias_ratio, Some(0.0));
    }
}

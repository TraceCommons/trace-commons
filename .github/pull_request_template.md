<!-- Short imperative subject, no feat:/fix: prefix, no emojis. -->

## What this changes



## Verification

<!-- Paste actual command output. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `RUSTFLAGS="-D warnings" cargo check -p trace-commons-server -p trace-commons-ingest --bins`
- [ ] `RUSTFLAGS="-D warnings" cargo test -p trace-commons-server -p trace-commons-ingest`
- [ ] `cargo clippy` with the repo allow-list

## Design

<!-- Only if this changes how an app looks or behaves. Otherwise delete it.
     The rules are in design/FOUNDATIONS.md and design/CONVENTIONS.md. -->

- [ ] Before and after screenshots, in Light and in Dark, with no accounts,
      traces or folder names in them
- [ ] `python3 scripts/design-tokens/audit.py`
- [ ] Decisions logged in `design/DECISIONS.md`
- [ ] No new font, type size, color, spacing step or button kind, or Ron
      (`rdisandro`) agreed to it: link

## Licensing

- [ ] I license this contribution under **MIT OR Apache-2.0**, per
      [CONTRIBUTING.md](../CONTRIBUTING.md) — including for the AGPL-licensed
      server crates, which are distributed under AGPL-3.0-or-later regardless.
- [ ] Any new `.rs` file in `trace-commons-server`, `trace-commons-ingest`,
      `trace-commons-ingest-contributor-tests`, `trace-commons-gate-api`, or
      `trace-commons-gate-enclave` carries the copyright + SPDX header.
- [ ] No permissive crate gained a dependency on an AGPL crate.

# Contributing to TraceCommons

## Licensing of your contribution

**You license your contribution under `MIT OR Apache-2.0`, whichever crate you
are contributing to — including the AGPL-licensed server crates.**

This is deliberate and it is not the usual default, so it is worth stating
plainly rather than leaving to inference.

Opening a pull request against this repository means you agree that your
contribution is offered under **both** the MIT license (`LICENSE-MIT`) and the
Apache License 2.0 (`LICENSE-APACHE`), at the recipient's option. You keep the
copyright in your own work. You are not assigning it to anyone.

### Why, when half the repo is AGPL

The usual open-source convention is "inbound = outbound": your contribution is
licensed under whatever the project is licensed under. TraceCommons deviates,
in one direction only.

`trace-commons-server`, `trace-commons-gate-api`, `trace-commons-gate-enclave`,
`trace-commons-ingest`, and the unpublished test package
`trace-commons-ingest-contributor-tests` are distributed under AGPL-3.0-or-later. Anyone who
*receives* those crates gets them under the AGPL and owes the obligations that
come with it — including the section 13 duty to offer source to network users.

Contributions arrive under MIT/Apache instead. MIT and Apache-2.0 code can be
combined into an AGPL work, so this changes nothing about what downstream
recipients get: the server crates ship AGPL either way.

What it does change is that the project retains the ability to relicense the
code it distributes. Without this, the first outside contribution to a crate
would freeze that crate's license permanently, because relicensing would require
tracking down every past contributor. That is a real failure mode and it is
easier to avoid than to fix.

Concretely, this means the copyright holder may distribute your contribution
under other terms, including proprietary ones, without asking you again. If you
are not comfortable with that, do not open a pull request — that is a legitimate
position, and it is better to know before you have written the code.

### What this is not

This is **not** a copyright assignment. You retain the copyright in your
contribution and may use, relicense, or redistribute your own work however you
like, without restriction.

There is **no CLA to sign** and no bot to click through. Opening the pull request
is the whole of it.

### Sign-off

Please sign your commits off:

```bash
git commit -s -m "Your commit message"
```

That adds a `Signed-off-by:` line, certifying the
[Developer Certificate of Origin](https://developercertificate.org/) — in
substance, that you wrote the contribution or otherwise have the right to submit
it under these terms. It is not a copyright transfer.

## The license boundary

Which license a *file* carries depends on which crate it lives in.

- **AGPL-3.0-or-later:** `trace-commons-server`, `trace-commons-gate-api`,
  `trace-commons-gate-enclave`, `trace-commons-ingest`,
  `trace-commons-ingest-contributor-tests`. Every `.rs` file in these
  carries a copyright + SPDX header; new files need one.
- **MIT OR Apache-2.0:** everything else. These crates are meant to be embedded
  in proprietary agent harnesses.

**Permissive crates must never depend on an AGPL crate.** Not even to reuse a
single trait — it would silently make a shipped client copyleft. If you need a
type on both sides, put it in `trace-commons-protocol`.
`crates/trace-commons-server/tests/license_boundary.rs` enforces this; if it
fails, remove the dependency rather than editing the test's expected sets.

See `LICENSE` for the full statement and `AGENTS.md` for the working rules.

## Changing how an app looks

Fonts, the type ramp, color, themes, styling, spacing and layout are governed.
You do not need any particular editor or AI tool to follow the rules:

1. Read `design/FOUNDATIONS.md` (which value to use for what) and
   `design/CONVENTIONS.md` (taste rules), and search `design/DECISIONS.md` for
   the screen you are changing: what you have in mind may already have been
   tried.
2. Build it from the components in `macos/Sources/TCDesign`.
   `swift run TCDesignGallery` in `macos/` shows them all.
3. Run `python3 scripts/design-tokens/audit.py`. It needs only Python 3.
4. Log your decisions, and put before and after screenshots in the pull
   request.

Ron (`rdisandro`) owns the design. Ask in the pull request before adding a
font, a size, a color or a new kind of control; "When nothing fits" in
`design/FOUNDATIONS.md` says what to include. Wording has its own guide,
`docs/ui-copy-guide.md`.

## Process

Branch protection on `main` requires:

- Thirteen required status checks green, on a branch that is up to date with
  `main`. `README.md` lists them. `.github/workflows/ci.yml` runs more jobs
  than that — the rest still run on your PR, they just do not block the
  merge.
- A pull request (no direct pushes).
- Linear history (squash or rebase, no merge commits).
- Any review conversations resolved before merge.

`main` is behind a **merge queue**. Your PR merges by entering the queue,
which re-runs the required checks against `main` as it stands at that
moment — so a check that passed on your branch can still fail in the queue.

Before pushing:

```bash
cargo fmt --all
RUSTFLAGS="-D warnings" cargo check -p trace-commons-server --bins
RUSTFLAGS="-D warnings" cargo test -p trace-commons-server --no-run
cargo clippy -p trace-commons-server --all-targets -- \
  -A clippy::type_complexity -A clippy::collapsible_if \
  -A clippy::manual_option_as_slice -A clippy::useless_vec \
  -A clippy::redundant_pattern_matching
```

CI applies `RUSTFLAGS=-D warnings`, so a plain `cargo check` will not catch what
CI catches.

If you work in more than one checkout or worktree, a shared compile cache
saves rebuilding every third-party crate in each one: install sccache and
set `rustc-wrapper = "sccache"` under `[build]` in your own
`~/.cargo/config.toml`. It is a local tool, not a project dependency, and
does not belong in the repository's cargo config. `CLAUDE.md` ("Shared
compile cache") has the details.

New dependencies need explicit approval before you add them, and must be
combinable into an AGPL-3.0 work (`cargo deny check licenses`, run under the
default, `near-ai-scorer`, and `local-gpu-models` feature sets). CI runs
`check licenses` and `check sources` under `--all-features`, a superset of
all three, and `check advisories` under `--all-features` as well, on every
push and pull request -- so this local run is a pre-flight rather than the only
enforcement.

Dependency security checks run on pull requests, pushes to `main`, merge
queue entries, daily, and on manual dispatch. All three Cargo workspaces
(root, GTK, and Tauri) are covered. Install the local tools with:

```bash
RUSTFLAGS="-D warnings" CARGO_INCREMENTAL=0 cargo install cargo-audit --version 0.22.1 --locked
RUSTFLAGS="-D warnings" CARGO_INCREMENTAL=0 cargo install cargo-deny --version 0.20.2 --locked
```

Run the same advisory policy locally (Python 3.11+):

```bash
python3 scripts/ci/cargo-audit.py --file Cargo.lock
python3 scripts/ci/cargo-audit.py --file crates/trace-commons-contributor-gtk/Cargo.lock
python3 scripts/ci/cargo-audit.py --file tauri-desktop/Cargo.lock
cargo deny --all-features --locked check licenses sources advisories
cargo deny --manifest-path crates/trace-commons-contributor-gtk/Cargo.toml --all-features --locked --config deny.toml check licenses sources advisories
python3 scripts/ci/dependency_policy.py --output target/deny-tauri.toml
cargo deny --manifest-path tauri-desktop/Cargo.toml --all-features --locked --config target/deny-tauri.toml check licenses sources advisories
```

The audit helper reads the documented advisory exceptions from `deny.toml`;
there is no second general ignore list to maintain. Unsoundness findings also
fail the audit. Tauri uses a backport for GLib 0.18.5: the helper verifies its
complete source digest, patch declaration, and lockfile before allowing that
one advisory. The generated Tauri deny policy applies the same guarded
exception. A changed or removed backport fails closed; see
`tauri-desktop/vendor/glib/TRACE_COMMONS_BACKPORT.md` for maintenance details. Plain `cargo audit` gives an
unfiltered report, including accepted exceptions. Cargo-audit scans the
entire committed lockfile, including unused optional dependencies; cargo-deny
checks the resolved graph with all features. New findings fail CI and require
review; do not add exceptions just to make a check pass.

Commit style: short imperative subjects, no `feat:` / `fix:` prefixes, no
emojis.

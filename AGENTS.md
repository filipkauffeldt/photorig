# Agent rules

## Scope
- Keep changes narrow: work in the crate that owns the behaviour, and list what you noticed
  elsewhere in the PR instead of fixing it along the way.
- Add dependencies to the crate's own `Cargo.toml`, not to the workspace root.
- `crates/core` is shared. Avoid changing it. If you must, keep the change additive (new fields
  with defaults, new variants, new functions), and list it under "Core changes" in the PR.

## Building on a shared machine
- Several agents build at once, each in its own worktree with its own `target/` (cargo's
  default). Don't share a target dir between worktrees: cargo names workspace-crate artifacts
  relative to the workspace root, so worktrees overwrite each other's `photorig-*` libraries.
- `.cargo/config.toml` caps jobs. Build and test only the crates you touch: `cargo build -p
  <crate>`, `cargo test -p <crate>`. Never `--workspace` and never `cargo clean`.
- Your local build and tests are the gate before you push. CI then runs fmt, clippy and the
  tests on Linux, Windows and macOS for every PR that touches the Rust build.

## Test data
- What you build is PhotoRig Local: it keeps its data in `photorig-local/<branch>`, never the
  released app's. Leave `PHOTORIG_CHANNEL` unset.
- Sample photos are found through environment variables, never through paths in the repo:
  `PHOTORIG_SAMPLES` (Nikon Z 6 NEFs) and `PHOTORIG_RAW_SAMPLES` (other raw formats). Tests that
  need them skip when unset. Treat them as read-only; copy before writing.
- Put temporary output under your crate's `target`-free temp dirs (e.g. `tempfile`), never in
  the repo.

## Rune
- Pinned rev is in the root `Cargo.toml`. Its source is at
  `~/.cargo/git/checkouts/rune-c9b805e9ed8a3730/<first 7 characters of the rev>/`: start from `examples/`, the examples
  `README.md` and `crates/rune/README.md`.
- Rune apps render headless to PNG (`-- --snap out.png`); use that to check UI work.
- `photorig-app` starts on the last opened folder, or empty. For made-up sample photos pass
  `--synthetic N` (`--scene` and `--bench` bring 10,000 themselves). Give snapshots a temp
  `--config <dir>`, so they don't pick up your own settings.
- Rune does not accept external pull requests. Before working around a limitation, check whether
  a newer Rune already solves it. Never patch the checkout or vendor a fork.

## Code style (the owner's C# taste, adapted to Rust; reviewed on every PR)

- **Comments are rare and must earn their place.** They drift, so prefer code that cannot
  drift: a name, a type, or a `debug_assert!` that fails hard in development. Three kinds are
  allowed:
  1. **Invariants** a reader must keep, next to the code that relies on them. State it as a
     `debug_assert!` where possible; comment only what an assertion cannot express.
  2. **Magic numbers and byte offsets**, always as named constants, with a one-line comment
     citing where the value comes from (spec and section, observed camera behaviour, platform
     quirk) when the name alone cannot.
  3. **A one-line `// why`** for a surprising decision forced by something outside the code
     (a file-format quirk, a platform bug).
  Never narrate what the code does; if a block needs that, extract a function whose name says
  it. No `///` or `//!` docs on crate-private items. `crates/app` allows only kind 3.
- **Public functions read like orchestration.** A reader scans the steps without seeing the
  details:
  ```rust
  pub fn ingest_card(card: &Card, destinations: &Destinations) -> Result<CardSummary, IngestError> {
      let files_in_copy_order = list_files_in_filename_order(card)?;
      let pending_files = skip_files_already_in_ledger(files_in_copy_order, &ledger)?;
      let copied_files = copy_and_verify_each(pending_files, destinations)?;
      Ok(summarize(copied_files))
  }
  ```
  Extract private functions when they name a real step, even if used once. Don't extract a
  trivial expression. Step names reveal side effects (`write_sidecar`, `rename_part_file`,
  `emit_file_copied`), never vague verbs (`handle`, `process`, `do_work`, `update_state`).
- **Descriptive names.** No single-letter or abbreviated names outside tiny closures
  (`|byte| …` is fine, `s`, `e`, `img`, `buf`, `tmp`, `cfg`, `res` are not). Long names are
  fine when exact: `capture_time_with_subseconds`, `largest_embedded_jpeg`.
- **Errors as values.** Expected failures return `Result` with a per-crate `thiserror` enum
  whose variants name the failure. Use `?` and `let … else` guards for failures, keep the happy
  path flat, one successful return at the end. No `unwrap()` outside tests; `expect("…")` only
  for a real invariant, the message stating it. Panics are for programmer errors only.
- **Control flow:** `match` over `if`/`else if` chains when cases are states; avoid nested
  matches and dense patterns, use a named predicate function instead. Iterator chains when they
  read as a sentence; plain loops when there are side effects, early exits or error collection.
- **Values over objects.** Plain structs and enums, owned and immutable by default; local `mut`
  is fine inside a function. Newtypes for primitives with real meaning or mix-up risk
  (`ImageId`, `CardId`, `Rating`), validated in their constructor, with private fields when they
  hold an invariant. No implicit conversions (`From`) for domain newtypes unless lossless and
  obvious.
- **No speculative abstraction.** Traits only for a real seam (two implementations, or a test
  double that needs it). No `Manager` / `Service` / `Handler` types that only forward calls.
  Free functions and small modules over impl-heavy types.
- **IO at the edges.** Parsing and decisions are pure functions over `&[u8]`, `&str` and plain
  values; file, network and thread code wraps them.
- **Narrow parameters, honest returns:** take `&[T]`, `&str`, `&Path`, `impl IntoIterator`;
  return owned values. Minimal visibility: `pub(crate)` unless another crate needs it.
- **Organize by concept,** one module per idea, private helpers next to the public function
  that uses them. Split by concept, not by line count.
- **Keep the app decoupled.** `State` only composes parts, and a new field on it needs a reason.
  Behaviour lives on the part that owns the data, and functions borrow only the parts they read.
- **Performance where it matters:** borrow slices instead of copying in parsers, avoid
  per-file allocations in hot loops, but clear code first.
- **Tests** are named as sentences about behavior (`skips_files_already_in_the_ledger`) and
  assert outcomes, not internals.
- Gate before the PR: `cargo fmt`, `cargo clippy -p <crate> --all-targets -- -D warnings`,
  `cargo test -p <crate>`.
- Library crates expose plain Rust APIs (threads and channels); no async runtime in public APIs.

## Git and PRs
- Branch: `feature/<short-slug>`, `fix/<...>` or `chore/<...>`. No issue numbers.
- Commit as you go. When done, push and open a PR to `main` with `gh pr create`.
- To bring your branch up to date, rebase onto `origin/main` and `git push --force-with-lease`.
  Never merge `main` into your branch. PRs are merged with a merge commit (no squash, no
  rebase merge), so keep commits tidy.
- PR title: plain description. PR body sections:
  - **Summary**: what it does.
  - **How to try it**: exact commands.
  - **Measurements**: timings, memory, whatever the change warrants.
  - **Known gaps**.
  - **Core changes** (if any).
- Screenshots: `gh pr edit <n> --attach '/abs/path.png#Alt text'`. Don't commit images.
- Don't merge your own PR. Stop after opening it and report the PR URL.

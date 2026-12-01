# Agent rules

Read `PLAN.md` first, then your work package section in it. Several agents work on this repo at
once in separate worktrees; a coordinator agent reviews and merges every PR.

## Scope
- Work only in your package's crate, plus your module in `crates/cli/src/<package>.rs`.
- Add dependencies to your own crate's `Cargo.toml`, not to the workspace root.
- `crates/core` is shared and coordinator-owned. Avoid changing it. If you must, keep the change
  additive (new fields with defaults, new variants, new functions), and list it under
  "Core changes" in the PR.
- Don't touch other packages' crates. If you need something from one, stub it locally and say so
  in the PR.

## Building on a shared machine
- Several agents build at once. `.cargo/config.toml` points every worktree at one shared target
  dir and caps jobs. "Blocking waiting for file lock" means another agent is building: wait.
- Build and test only your crate: `cargo build -p <crate>`, `cargo test -p <crate>`,
  `cargo run -p cull-cli -- <subcommand>`. Never `--workspace` and never `cargo clean`.
  Only the app package builds `cull-app` (it compiles Rune and is heavy).
- No CI exists. Your local build and tests are the gate.

## Test data
- Sample NEFs (Nikon Z 6): `~/ee-samples/nef/`. Treat as read-only; copy before writing.
- Put temporary output under your crate's `target`-free temp dirs (e.g. `tempfile`), never in
  the repo.

## Rune
- Pinned rev is in the root `Cargo.toml`. Its source is at
  `~/.cargo/git/checkouts/rune-c9b805e9ed8a3730/502c90e/`: start from `examples/`, the examples
  `README.md` and `crates/rune/README.md`.
- Rune apps render headless to PNG (`-- --snap out.png`); use that to check UI work.

## Code
- Rust 2024, `cargo fmt`. Plain, readable code; tests for parsing and pipeline behavior.
- Library crates expose plain Rust APIs (threads and channels); no async runtime in public APIs.

## Git and PRs
- Branch: `feature/<short-slug>`, `fix/<...>` or `chore/<...>`. No issue numbers.
- Commit as you go. When done, push and open a PR to `main` with `gh pr create`.
- PR title: plain description. PR body sections:
  - **Summary**: what it does.
  - **How to try it**: exact commands.
  - **Measurements**: timings, memory, whatever the package asks for.
  - **Known gaps**.
  - **Core changes** (if any).
- Screenshots: `gh pr edit <n> --attach '/abs/path.png#Alt text'`. Don't commit images.
- Don't merge your own PR. Stop after opening it and report the PR URL.

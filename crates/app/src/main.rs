//! The Rune desktop UI: package D's grid and loupe spike.
//!
//! ```sh
//! cargo run -p cull-app --release                       # 10,000 synthetic images
//! cargo run -p cull-app --release -- --folder <dir>     # NEFs and JPEGs
//! cargo run -p cull-app --release -- --bench            # headless measurements
//! cargo run -p cull-app -- --scene marked --settle --snap grid.png   # debug builds only
//! ```
//!
//! App flags: `--folder <dir>`, `--synthetic <count>`, `--keymap <file>`, `--prefetch <n>`,
//! `--bench`, `--bench-scale <device pixels per point>`. Scenes for `--scene`: `marked`, `single`, `zoom`, `tab`. Add `--settle` so snapshots are
//! taken after layout has been measured.

mod app;
mod bench;
mod decode;
mod embedded;
mod keys;
mod loader;
mod sample;
mod state;
mod theme;
mod view;

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::app::Options;

fn options(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let mut options = Options::default();
    // Flags that aren't ours are Rune's (`--snap`, `--scene`, ...), which it reads itself.
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--folder" => options.folder = Some(PathBuf::from(value()?)),
            "--synthetic" => options.synthetic = value()?.parse().context("--synthetic")?,
            "--keymap" => options.keymap = Some(PathBuf::from(value()?)),
            "--prefetch" => options.prefetch = value()?.parse().context("--prefetch")?,
            "--bench" => options.bench = true,
            "--bench-scale" => options.bench_scale = value()?.parse().context("--bench-scale")?,
            _ => {}
        }
    }
    Ok(options)
}

fn main() -> Result<()> {
    let options = options(std::env::args().skip(1))?;
    if options.bench {
        return bench::run(&options);
    }
    app::build(&options)?.run();
    Ok(())
}

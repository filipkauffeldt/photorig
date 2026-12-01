//! `cull`: exercise each crate from the terminal. Each work package fills in its own module.

mod ingest;
mod meta;
mod preview;
mod upload;

use clap::Parser;

#[derive(Parser)]
#[command(name = "cull", about = "Culling experiment CLI")]
enum Cmd {
    /// Extract and decode embedded previews from RAW files.
    Preview(preview::Args),
    /// Read and write XMP / IPTC metadata, templates and code replacements.
    Meta(meta::Args),
    /// Ingest cards (or folders standing in for cards).
    Ingest(ingest::Args),
    /// Upload files over FTP, FTPS or SFTP.
    Upload(upload::Args),
}

fn main() -> anyhow::Result<()> {
    match Cmd::parse() {
        Cmd::Preview(a) => preview::run(a),
        Cmd::Meta(a) => meta::run(a),
        Cmd::Ingest(a) => ingest::run(a),
        Cmd::Upload(a) => upload::run(a),
    }
}

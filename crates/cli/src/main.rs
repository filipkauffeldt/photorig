mod ingest;
mod meta;
mod preview;
mod upload;

use clap::Parser;

#[derive(Parser)]
#[command(name = "cull", about = "Culling experiment CLI")]
enum Cmd {
    Preview(preview::Args),
    Meta(meta::Args),
    Ingest(ingest::Args),
    Upload(upload::Args),
}

fn main() -> anyhow::Result<()> {
    reset_sigpipe_to_default();
    match Cmd::parse() {
        Cmd::Preview(a) => preview::run(a),
        Cmd::Meta(a) => meta::run(a),
        Cmd::Ingest(a) => ingest::run(a),
        Cmd::Upload(a) => upload::run(a),
    }
}

fn reset_sigpipe_to_default() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

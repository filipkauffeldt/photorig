mod ingest;
mod meta;
mod preview;
mod upload;

use clap::Parser;

#[derive(Parser)]
#[command(name = "photorig-cli", about = "PhotoRig CLI")]
enum Cmd {
    Preview(preview::Args),
    Meta(meta::Args),
    Ingest(ingest::Args),
    Upload(upload::Args),
}

fn main() -> anyhow::Result<()> {
    #[cfg(unix)]
    reset_sigpipe_to_default();
    match Cmd::parse() {
        Cmd::Preview(a) => preview::run(a),
        Cmd::Meta(a) => meta::run(a),
        Cmd::Ingest(a) => ingest::run(a),
        Cmd::Upload(a) => upload::run(a),
    }
}

#[cfg(unix)]
fn reset_sigpipe_to_default() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

use clap::Parser;
use std::process::Command;

/// TODO
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Source path
    src: String,

    /// Destination path
    dest: String,
}

fn main() {
    let args = Args::parse();

    let status = Command::new("rsync")
        .args([
            "--recursive",
            "--links",
            "--perms",
            "--times",
            "--delete",
            "--",
            &args.src,
            &args.dest,
        ])
        .status()
        .expect("failed to execute rsync");

    if !status.success() {
        eprintln!("rsync failed with status: {}", status);
        std::process::exit(status.code().unwrap_or(1));
    }
}

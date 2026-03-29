//! This is the `syncbeaver_wait` binary, which waits until a running SyncBeaver instance reports
//! an idle synchronization state.

use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use env_logger::Env;
use syncbeaver::driver::wait::{
    PROTOCOL_VERSION, abstract_socket_path, socket_address, socket_key,
};
use tokio::io::AsyncReadExt;
use tokio::net::UnixStream;

/// Wait until SyncBeaver is idle
///
/// This binary is intended to be used in scripts that need to wait for SyncBeaver to finish syncing
/// before proceeding. It connects to the SyncBeaver instance associated with the current working
/// directory and waits for an idle notification. Simply start this binary in the same directory as
/// the local directory being synced, and it will exit with code 0 once SyncBeaver reports that it
/// is idle.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Args {}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    env_logger::init_from_env(Env::default().default_filter_or("info"));
    Args::parse();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{:#}", error);
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let cwd = std::env::current_dir().context("failed to get current directory")?;
    let key = socket_key(&cwd)?;
    let address = socket_address(&key);
    let path = abstract_socket_path(&address);

    log::debug!("connecting to wait socket {}", address);
    let mut socket = UnixStream::connect(path)
        .await
        .with_context(|| format!("failed to connect to wait socket {}", address))?;

    let version = socket
        .read_u16_le()
        .await
        .context("reading protocol version failed")?;
    if version != PROTOCOL_VERSION {
        bail!(
            "unexpected protocol version {} (expected {})",
            version,
            PROTOCOL_VERSION
        );
    }

    let idle = socket
        .read_u8()
        .await
        .context("reading idle notification failed")?;
    if idle != 1 {
        bail!("unexpected idle notification byte {}", idle);
    }

    log::debug!("received idle notification");
    Ok(())
}

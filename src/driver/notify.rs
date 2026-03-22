//! This module defines the communication protocol between `syncbeaver` and `syncbeaver_notify`, as
//! well as utilities for bootstrapping the communication and accumulating messages from
//! `syncbeaver_notify`.

use std::pin::pin;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::driver::Accumulator;

/// Protocol version must match between _syncbeaver_ and _syncbeaver\_notify_
pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Serialize, Deserialize)]
pub struct Args {
    /// Directory to watch
    pub dir: String,
    // Filter rules to exclude directories from watching
    pub filters: Vec<String>,
}

/// Bootstrap the communication with _syncbeaver\_notify_
///
/// Validate the protocol version, send the arguments, and return an accumulator to receive events
/// from the notify process.
pub async fn bootstrap_communication<R, W>(
    args: &Args,
    mut reader: R,
    writer: W,
) -> Result<Accumulator<R>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite,
{
    log::debug!(
        "bootstrapping communication dir={} filters={:?}",
        args.dir,
        args.filters
    );
    let version = reader
        .read_u16_le()
        .await
        .context("reading version number failed")?;
    log::trace!(
        "received protocol version={} expected={}",
        version,
        PROTOCOL_VERSION
    );
    if version != PROTOCOL_VERSION {
        bail!(
            "unexpected protocol version {} (expected {})",
            version,
            PROTOCOL_VERSION
        );
    }

    let args = postcard::to_stdvec(args).context("argument serialization failed")?;
    let mut writer = pin!(writer);
    writer
        .write_all(&args)
        .await
        .context("failed to send arguments")?;
    writer.flush().await.context("failed to flush arguments")?;
    log::trace!("sent serialized args bytes={} and flushed", args.len());

    Ok(Accumulator::new(reader))
}

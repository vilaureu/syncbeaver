//! This module defines the communication protocol between `syncbeaver` and `syncbeaver_notify`, as
//! well as utilities for bootstrapping the communication and accumulating messages from
//! `syncbeaver_notify`.

use std::pin::pin;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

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

/// Accumulate bytes read from the notify process
#[derive(Default)]
pub struct Accumulator<R> {
    reader: R,
    buf: Vec<u8>,
    cursor: usize,
}

impl<R> Accumulator<R>
where
    R: AsyncRead + Unpin,
{
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            buf: Default::default(),
            cursor: 0,
        }
    }

    /// Read the next value of type `T` from the accumulated bytes
    ///
    /// Reads more bytes from the reader if necessary.
    pub async fn next<T>(&mut self) -> Result<T>
    where
        T: for<'de> Deserialize<'de>,
    {
        loop {
            let unread = &self.buf[self.cursor..];
            log::trace!(
                "attempting to decode message unread_bytes={} buffered_bytes={} cursor={}",
                unread.len(),
                self.buf.len(),
                self.cursor
            );
            match postcard::take_from_bytes(unread) {
                Ok((t, remaining)) => {
                    self.cursor += unread.len() - remaining.len();
                    log::trace!(
                        "decoded message consumed={} remaining={} new_cursor={}",
                        unread.len() - remaining.len(),
                        remaining.len(),
                        self.cursor
                    );
                    return Ok(t);
                }
                Err(postcard::Error::DeserializeUnexpectedEnd) => {}
                Err(e) => return Err(e.into()),
            }

            self.buf.drain(0..self.cursor);
            self.cursor = 0;

            let read = self
                .reader
                .read_buf(&mut self.buf)
                .await
                .context("read failed")?;
            log::trace!("read {} bytes into accumulator", read);
            if read == 0 {
                bail!("EOF reached");
            }
        }
    }
}

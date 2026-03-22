pub mod notify;
pub mod wait;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};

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

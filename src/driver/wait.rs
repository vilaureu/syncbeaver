use anyhow::{Context, Result};
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

/// Protocol version must match between _syncbeaver_ and _syncbeaver\_wait_
pub const PROTOCOL_VERSION: u16 = 1;

/// Compute the socket key from a filesystem path by canonicalizing it.
pub fn socket_key(path: impl AsRef<Path>) -> Result<OsString> {
    let path = path.as_ref();
    let real = path
        .canonicalize()
        .with_context(|| format!("failed to canonicalize path “{}”", path.display()))?;
    Ok(real.into_os_string())
}

/// Build the abstract socket address name from a key.
pub fn socket_address(key: &OsStr) -> String {
    let id = fxhash::hash64(key);
    format!("syncbeaver.{id:x}")
}

/// Build the abstract socket path for Linux UDS APIs.
pub fn abstract_socket_path(address: &str) -> String {
    format!("\0{}", address)
}

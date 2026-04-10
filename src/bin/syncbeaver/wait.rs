use anyhow::{Context, Result, bail};
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::time::Duration;
use syncbeaver::driver::wait::{PROTOCOL_VERSION, abstract_socket_path, socket_address};
use tokio::io::AsyncWriteExt;
use tokio::net::unix::SocketAddr;
use tokio::net::{UnixListener, UnixStream};
use tokio::select;
use tokio::sync::watch::Receiver;
use tokio::task::{JoinError, JoinSet};
use tokio::time::sleep;

const IDLE_WAIT: Duration = Duration::from_millis(200);

pub struct WaitHandler {
    listener: UnixListener,
    /// Tasks spawned to handle incoming connections.
    ///
    /// They are kept here to abort them when WaitHandler is dropped.
    tasks: JoinSet<()>,
    idle_receivers: Vec<Receiver<bool>>,
}

impl WaitHandler {
    pub fn new(id: &OsStr, idle_receivers: Vec<Receiver<bool>>) -> Result<Self> {
        let address = socket_address(id);
        // We use an abstract socket (indicated by the leading null byte) to avoid issues with
        // cleaning up socket files. Abstract sockets are only supported on Linux, but that's the
        // only platform we support for now.
        let path = abstract_socket_path(&address);
        // We do not do any permissions checks on the socket peers. This is fine because the socket
        // is only used to signal idleness, which is not a security-sensitive operation.
        let listener = UnixListener::bind(&path)
            .with_context(|| format!("failed to bind to wait handler socket path “{}”", address))?;
        log::debug!("wait handler listening on “{}”", address);

        Ok(Self {
            listener,
            tasks: Default::default(),
            idle_receivers,
        })
    }

    pub async fn accept_loop(&mut self) -> ! {
        loop {
            select!(
                r = self.listener.accept() => self.handle_accept(r),
                r = self.tasks.join_next(), if !self.tasks.is_empty() => {
                    self.handle_join(r.expect("join set unexpectedly empty"))
                }
            );
        }
    }

    fn handle_accept(&mut self, result: std::io::Result<(UnixStream, SocketAddr)>) {
        match result {
            Ok((socket, _addr)) => {
                let idle_receivers = self.idle_receivers.clone();
                self.tasks.spawn(async move {
                    if let Err(e) = handle_connection(idle_receivers, socket).await {
                        log::error!("wait handler connection error: {}", e);
                    }
                });
            }
            Err(e) => log::error!("error accepting connection: {}", e),
        }
    }

    fn handle_join(&mut self, result: std::result::Result<(), JoinError>) {
        if let Err(e) = result {
            log::error!("error in wait handler task: {}", e);
        }
    }
}

const WRITING_FAILED: &str = "writing to socket failed";

async fn handle_connection(
    idle_receivers: Vec<Receiver<bool>>,
    mut socket: UnixStream,
) -> Result<()> {
    log::debug!("wait handler accepted connection");
    verify_peer_user(&socket)?;

    socket
        .write_all(&PROTOCOL_VERSION.to_le_bytes())
        .await
        .context(WRITING_FAILED)?;

    let mut sem_tasks = JoinSet::new();
    for sem in &idle_receivers {
        let sem = sem.clone();
        sem_tasks.spawn(async move { wait_idle(sem).await });
    }
    while let Some(result) = sem_tasks.join_next().await {
        let _ = result.context("wait handler semaphore task panicked")?;
    }

    // We signal idleness by sending a byte to the socket.
    socket.write_all(&[1]).await.context(WRITING_FAILED)?;
    log::debug!("wait handler signaled idle");
    Ok(())
}

/// Verify that the peer of the given Unix domain socket is running under the same user ID as us.
fn verify_peer_user(socket: &UnixStream) -> Result<()> {
    // We compare against the process effective user ID, since that determines under which user we
    // are running.
    let expected_uid = unsafe { libc::geteuid() };

    let mut peer_cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let expected_len = std::mem::size_of::<libc::ucred>().try_into().unwrap();
    let mut peer_cred_len = expected_len;

    // Query kernel-provided credentials for the connected Unix domain socket peer.
    let ret = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::from_mut(&mut peer_cred).cast(),
            &mut peer_cred_len,
        )
    };
    if ret == -1 {
        return Err(std::io::Error::last_os_error())
            .context("failed to read socket peer credentials");
    }

    if peer_cred_len != expected_len {
        bail!(
            "unexpected peer credentials size {} (expected {})",
            peer_cred_len,
            expected_len
        );
    }

    if peer_cred.uid != expected_uid {
        bail!(
            "connection rejected: peer uid {} does not match our uid {}",
            peer_cred.uid,
            expected_uid
        );
    }

    log::debug!(
        "wait handler verified peer credentials (pid={}, uid={}, gid={})",
        peer_cred.pid,
        peer_cred.uid,
        peer_cred.gid
    );
    Ok(())
}

/// Wait for the syncing logic to be idle for a short duration
///
/// This is done by waiting for the idle receiver to receive `true`, then waiting for a short
/// duration, and then waiting for the idle receiver again. This ensures that outstanding
/// synchronizations have enough time to be triggered by file system events and finish before we
/// return from this function.
async fn wait_idle(mut rx: Receiver<bool>) -> Result<()> {
    // Wait until the value is true (idle). If already true, proceed immediately.
    await_true(&mut rx).await?;
    sleep(IDLE_WAIT).await;
    // Confirm still idle; if not, wait until it becomes true again.
    await_true(&mut rx).await?;
    Ok(())
}

async fn await_true(rx: &mut Receiver<bool>) -> Result<(), anyhow::Error> {
    rx.wait_for(|&idle| idle)
        .await
        .context("idle channel closed")?;
    Ok(())
}

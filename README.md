# SyncBeaver

Lightweight file synchronizer that watches a directory (local and/or remote) and synchronizes
changes in a timely manner.

**Warning**: This project is in early development and may be unstable. Use with caution.
Specifically, **files may be deleted without confirmation** if the filters are not set up correctly.

## Features

- Recursive filesystem watching and incremental syncing.
- Supports one-way sync “to” remote, “from” remote, or “both” directions.
- SyncBeaver is **not** a bidirectional synchronization tool and has no conflict resolution. Paths
  that are synced “to” the remote must be excluded from the “from” direction and vice versa.

## Primary Use Case

This tool was initially developed to sync source files in a local code repository to a build server
and automatically retrieve generated binaries. SyncBeaver is thus an alternative to remote
development that keeps the source code and the language server local.

## Working Principle

```
                               LOCAL                      REMOTE        
┌───────────────────────────────────────┐         ┌────────────────────┐
│                 idleness              │ events  │                    │
│ syncbeaver_wait──────────►syncbeaver◄─│─────────│──syncbeaver_notify │
│                             │         │         │    │               │
│                             │watch    │         │    │watch          │
│                             ▼         │         │    ▼               │
│                           DIRECTORY◄──│─────────│─►DIRECTORY         │
│                                       │  rsync  │                    │
└───────────────────────────────────────┘         └────────────────────┘
```
 
- SyncBeaver monitors local and remote directories for file change events using _inotify_ watchers.
- For local changes (“to” direction), it directly watches the local directory and spawns rsync to
  sync only the changed files to the remote host.
- For remote changes (“from” direction), it spawns the `syncbeaver_notify` binary on the remote host
  via SSH, which streams filesystem events back to SyncBeaver.
- SyncBeaver uses inotify events as input for rsync to selectively sync only the modified files,
  minimizing data transfer and reducing the time rsync spends on comparing the local and remote
  directory trees.
- `syncbeaver` opens an abstract Unix socket to provide the `syncbeaver_wait` helper with a way to
  wait for idleness. When `syncbeaver_wait` connects to this socket, `syncbeaver` delays its reply
  until all outstanding sync operations are complete and SyncBeaver seems idle. After receiving the
  reply, `syncbeaver_wait` exits with code 0. Thus `syncbeaver_wait` can be used in automation
  scripts to wait for the synchronization to complete before starting any action on the remote that
  depends on the synchronized files.
- `syncbeaver` creates the socket using the real path of the local directory as a key.
- `syncbeaver_wait` finds this socket by using its current working directory as the key. So, simply
  start `syncbeaver_wait` in the local directory that is being synced, and it will find the
  appropriate socket.
- **SyncBeaver does not do any permission checks on the `syncbeaver_wait` socket peers.** We do not
  consider this a security concern because the socket is only used to signal idleness, which is not
  a security-sensitive operation. However, your threat model may vary.

## Requirements

- Linux
- Rust toolchain (_cargo_)
- _rsync_
- You need to make the `syncbeaver_notify` binary available in the _PATH_ of the remote host.

## Quick start

Build and install:

```bash
cargo install --path .
```

Remember to add cargo’s _bin_ directory to your _PATH_.
Repeat the process on the remote host to make the `syncbeaver_notify` binary available on its
_PATH_.

Alternatively, you can use the _Nix_ _flake_ of this repository to install SyncBeaver.

## Binaries

- `syncbeaver` — main sync program
- `syncbeaver_notify` — helper that watches a directory and writes events to stdout

## Example

- Run sync “to” remote:
```bash
syncbeaver to /path/to/local/ remotehost:/path/to/remote/
```

- Run bidirectional sync:
  **You need to use rsync-style filters to avoid paths synced in both directions.**
```bash
syncbeaver both -t="- /back/***" -f="+ /back/***" -f="- *" \
  /path/to/local/ remotehost:/path/to/remote/
```

## License

MIT License — see LICENSE file

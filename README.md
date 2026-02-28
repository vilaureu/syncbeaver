# SyncBeaver

Lightweight file synchronizer that watches a directory (local and/or remote) and synchronizes
changes in a timely manner.

**Warning**: This project is in early development and may be unstable. Use with caution.
Specifically, **files may be deleted without confirmation** if the filters are not set up correctly.

## Features

- Recursive filesystem watching and incremental syncing.
- Supports one-way sync “to” remote, “from” remote, or “both” directions.
- Small helper binary intended to be spawned remotely over SSH to stream filesystem events for the
  “from” direction.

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

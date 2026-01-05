# SyncBeaver

Lightweight file synchronizer that watches a directory (local and/or remote) and synchronizes
changes in a timely manner.

## Features

- Recursive filesystem watching and incremental syncing.
- Supports one-way sync “to” remote, “from” remote, or both directions.
- Small helper binary intended to be spawned remotely over SSH to stream filesystem events for the
  “from” direction.

## Requirements

- Linux
- Rust toolchain (cargo)
- rsync
- xargs
- You need to make the `syncbeaver_notify` binary available in the _PATH_ of the remote host.

## Quick start

Build:

```bash
cargo build --release
```

Now copy the `syncbeaver_notify` binary to the remote host and make it available on the _PATH_.

## Binaries

- `syncbeaver` — main sync program
- `syncbeaver_notify` — helper that watches a directory and writes events to stdout

## Example

- Run bidirectional sync:
```bash
syncbeaver both /path/to/local/ remotehost:/path/to/remote/
```

## License

MIT License — see LICENSE file

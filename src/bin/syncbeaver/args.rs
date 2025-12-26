use clap::{
    Parser, ValueEnum,
    builder::{StringValueParser, TypedValueParser},
};

/// Keep two directories continuously in sync
///
/// In its simple form, the program synchronizes a local directory to a remote directory
/// continuously using rsync and inotify.
///
/// The program can also spawn a remote watching process to synchronize remote changes back
/// to the local directory.
/// This requires the filter rules for both directions to specify non-overlapping sets of files;
/// else, files might get synced to and from endlessly.
#[derive(Parser, Debug)]
#[command(version, about)]
pub(crate) struct Args {
    /// Synchronization direction
    pub(crate) dir: Direction,

    /// Local path
    #[arg(value_parser = StringValueParser::new().try_map(is_dir_path))]
    pub(crate) local: String,

    /// Destination path
    #[arg(value_parser = StringValueParser::new().try_map(is_dir_path))]
    pub(crate) remote: String,

    /// Filter rules (local -> remote) to pass to rsync
    #[arg(long, short = 't')]
    pub(crate) filter_to: Vec<String>,

    /// Filter rules (remote -> local) to pass to rsync
    #[arg(long, short = 'f')]
    pub(crate) filter_from: Vec<String>,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
pub(crate) enum Direction {
    /// Synchronize from local to remote
    To,
    /// Synchronize from remote to local
    From,
    /// Synchronize in both directions
    Both,
}

fn is_dir_path(s: String) -> Result<String, &'static str> {
    if !s.ends_with('/') {
        return Err("synchronization paths must end with a '/' to match rsync syntax");
    }
    Ok(s)
}

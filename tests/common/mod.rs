use std::{env, thread::sleep, time::Duration};

pub const WAIT_DURATION: Duration = Duration::from_millis(300);

#[allow(dead_code)]
pub fn wait() {
    sleep(WAIT_DURATION);
}

/// Get the `RUST_LOG` environment variable or `"warn"` if it is not already set.
///
/// The warning level avoids spamming the test output with info logs.
pub fn rust_log() -> String {
    env::var("RUST_LOG").unwrap_or_else(|_| "warn".into())
}

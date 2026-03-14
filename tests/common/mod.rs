use std::{env, thread::sleep, time::Duration};

pub const WAIT_DURATION: Duration = Duration::from_millis(300);

#[allow(dead_code)]
pub fn wait() {
    sleep(WAIT_DURATION);
}

pub fn rust_log() -> String {
    env::var("RUST_LOG").unwrap_or_else(|_| "warn".into())
}

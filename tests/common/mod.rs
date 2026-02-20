use std::{thread::sleep, time::Duration};

pub const WAIT_DURATION: Duration = Duration::from_millis(300);

#[allow(dead_code)]
pub fn wait() {
    sleep(WAIT_DURATION);
}

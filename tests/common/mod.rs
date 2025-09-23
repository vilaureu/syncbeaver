use std::{thread::sleep, time::Duration};

pub const WAIT_DURATION: Duration = Duration::from_millis(200);

pub fn wait() {
    sleep(WAIT_DURATION);
}

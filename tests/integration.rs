use std::{fs, path::Path, process::{Child, Command}, thread::sleep, time::Duration};

use tempfile::tempdir;

#[test]
fn test() {
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();

    create_file(src.path(), "initial_file");

    let mut src_arg = src.path().as_os_str().to_os_string();
    src_arg.push("/");
    let child = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
        .arg(src_arg)
        .arg(dest.path())
        .spawn()
        .unwrap();
    let child = AutoKill(child);

    sleep(Duration::from_millis(200));
    assert_file(dest.path(), "initial_file");

    create_file(src.path(), "later_file");
    sleep(Duration::from_millis(200));
    assert_file(dest.path(), "later_file");

    drop(child);

    // TODO: Do we need to ensure the killing of the child process?
}

fn create_file(path: &Path, name: &str) {
    fs::write(path.join(name), format!(">>{name}<<")).unwrap();
}

fn assert_file(path: &Path, name: &str) {
    let contents = String::from_utf8(fs::read(path.join(name)).unwrap()).unwrap();
    assert_eq!(contents, format!(">>{name}<<"));
}

struct AutoKill(Child);

impl Drop for AutoKill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

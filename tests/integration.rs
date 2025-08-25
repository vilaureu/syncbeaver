use std::{
    fs,
    path::Path,
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};

use tempfile::tempdir;

#[test]
fn test() {
    // Set CWD to avoid failures changing the user’s data.
    let cwd = tempdir().unwrap();
    let src = tempdir().unwrap();
    let dest = tempdir().unwrap();

    create_file(src.path(), "initial_file");
    fs::create_dir(src.path().join("initial_dir")).unwrap();

    let mut src_arg = src.path().as_os_str().to_os_string();
    src_arg.push("/");
    let child = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
        .current_dir(&cwd)
        .arg(src_arg)
        .arg(dest.path())
        .spawn()
        .unwrap();
    let child = AutoKill(child);

    sleep(Duration::from_millis(200));
    assert_file(dest.path(), "initial_file");

    fs::write(&src.path().join("initial_file"), "modified").unwrap();
    create_file(src.path(), "later_file");
    create_file(src.path(), "initial_dir/nested_file");
    fs::create_dir(src.path().join("later_dir")).unwrap();
    sleep(Duration::from_millis(200));
    assert_eq!(
        &fs::read(&dest.path().join("initial_file")).unwrap(),
        "modified".as_bytes()
    );
    assert_file(dest.path(), "later_file");
    assert_file(dest.path(), "initial_dir/nested_file");

    fs::remove_file(&src.path().join("initial_dir/nested_file")).unwrap();
    create_file(src.path(), "later_dir/other_file");
    fs::rename(src.path().join("later_file"), src.path().join("moved")).unwrap();
    sleep(Duration::from_millis(200));
    assert!(!dest.path().join("later_fiel").exists());
    assert!(dest.path().join("moved").exists());
    assert!(!dest.path().join("initial_dir/nested_file").exists());
    assert_file(dest.path(), "later_dir/other_file");

    drop(child);
    drop(dest);
    drop(src);
    drop(cwd);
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

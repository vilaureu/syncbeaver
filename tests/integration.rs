use std::{
    fs,
    path::PathBuf,
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};

use tempfile::{TempDir, tempdir};

#[test]
fn initial() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.create_file(name);
    harness.spawn();
    harness.assert_file(name);
}

#[test]
fn later() {
    let mut harness = Harness::prepare();
    harness.spawn();

    let name = "later_file";
    harness.create_file(name);
    Harness::wait();
    harness.assert_file(name);
}

#[test]
fn initial_nested() {
    let mut harness = Harness::prepare();
    let dir = "initial_dir";
    harness.create_dir(dir);
    harness.spawn();

    let file = format!("{dir}/nested_file");
    harness.create_file(&file);
    Harness::wait();
    harness.assert_file(&file);
}

#[test]
fn later_nested() {
    let mut harness = Harness::prepare();
    harness.spawn();

    let dir = "later_dir";
    harness.create_dir(dir);
    Harness::wait();
    let file = format!("{dir}/nested_file");
    harness.create_file(&file);
    Harness::wait();
    harness.assert_file(&file);
}

#[test]
fn moved() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.create_file(name);
    harness.spawn();

    let new_name = "moved_file";
    fs::rename(harness.src_path(name), harness.src_path(new_name)).unwrap();
    Harness::wait();
    harness.not_exists(name);
    assert_eq!(harness.read(new_name), Harness::contents(name));
}

#[test]
fn modified() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.create_file(name);
    harness.spawn();

    let contents = "MODIFIED";
    fs::write(harness.src_path(name), contents).unwrap();
    Harness::wait();
    assert_eq!(harness.read(name), contents);
}

#[test]
fn removed() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.create_file(name);
    harness.spawn();
    harness.assert_file(name);

    fs::remove_file(harness.src_path(name)).unwrap();
    Harness::wait();
    harness.not_exists(name);
}

#[test]
fn filter() {
    let mut harness = Harness::prepare();
    let ex = "ex";
    harness.create_file(ex);
    harness.create_dir("in");
    let r#in = "in/in";
    harness.create_file(r#in);
    harness.create_dir("in/exx");
    let exex = "in/exx/ex";
    harness.create_file(exex);

    harness.spawn_with(&["-f=+ /in", "-f=- exx/", "-f=- /*"]);
    harness.assert_file(r#in);
    harness.not_exists(ex);
    harness.not_exists(exex);
}

struct Harness {
    child: Option<AutoKill>,
    cwd: TempDir,
    src: TempDir,
    dest: TempDir,
}

impl Harness {
    fn prepare() -> Self {
        Self {
            child: None,
            cwd: tempdir().unwrap(),
            src: tempdir().unwrap(),
            dest: tempdir().unwrap(),
        }
    }

    fn spawn_with(&mut self, args: &[&str]) {
        assert!(self.child.is_none());
        let mut src_arg = self.src.path().as_os_str().to_os_string();
        src_arg.push("/");
        // Set CWD to avoid failures changing the user’s data.
        let child = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
            .current_dir(&self.cwd)
            .args(args)
            .arg(src_arg)
            .arg(self.dest.path())
            .spawn()
            .unwrap();
        self.child = Some(AutoKill(child));
        Harness::wait();
    }

    fn spawn(&mut self) {
        self.spawn_with(&[]);
    }

    fn create_file(&self, path: &str) {
        fs::write(self.src_path(path), Self::contents(path)).unwrap();
    }

    fn create_dir(&self, path: &str) {
        fs::create_dir(self.src_path(path)).unwrap();
    }

    fn assert_file(&self, path: &str) {
        let contents = self.read(path);
        assert_eq!(contents, Self::contents(path));
    }

    fn not_exists(&self, path: &str) {
        assert!(!self.dest_path(path).exists());
    }

    fn read(&self, path: &str) -> String {
        String::from_utf8(fs::read(self.dest_path(path)).unwrap()).unwrap()
    }

    fn src_path(&self, path: &str) -> PathBuf {
        self.src.path().join(path)
    }

    fn dest_path(&self, path: &str) -> PathBuf {
        self.dest.path().join(path)
    }

    fn contents(path: &str) -> String {
        format!(">>{path}<<")
    }

    fn wait() {
        sleep(Duration::from_millis(200));
    }
}

struct AutoKill(Child);

impl Drop for AutoKill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

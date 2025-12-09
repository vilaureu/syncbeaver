mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command},
};

use tempfile::{TempDir, tempdir};

use crate::common::wait;

#[test]
fn initial() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.local().create_file(name);
    harness.spawn();
    harness.remote().assert_file(name);
}

#[test]
fn later() {
    let mut harness = Harness::prepare();
    harness.spawn();

    let name = "later_file";
    harness.local().create_file(name);
    wait();
    harness.remote().assert_file(name);
}

#[test]
fn initial_nested() {
    let mut harness = Harness::prepare();
    let dir = "initial_dir";
    harness.local().create_dir(dir);
    harness.spawn();

    let file = format!("{dir}/nested_file");
    harness.local().create_file(&file);
    wait();
    harness.remote().assert_file(&file);
}

#[test]
fn later_nested() {
    let mut harness = Harness::prepare();
    harness.spawn();

    let dir = "later_dir";
    harness.local().create_dir(dir);
    wait();
    let file = format!("{dir}/nested_file");
    harness.local().create_file(&file);
    wait();
    harness.remote().assert_file(&file);
}

#[test]
fn moved() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.local().create_file(name);
    harness.spawn();

    let new_name = "moved_file";
    fs::rename(harness.local_path(name), harness.local_path(new_name)).unwrap();
    wait();
    harness.remote().not_exists(name);
    assert_eq!(harness.remote().read(new_name), Manipulator::contents(name));
}

#[test]
fn modified() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.local().create_file(name);
    harness.spawn();

    let contents = "MODIFIED";
    fs::write(harness.local_path(name), contents).unwrap();
    wait();
    assert_eq!(harness.remote().read(name), contents);
}

#[test]
fn removed() {
    let mut harness = Harness::prepare();
    let name = "initial_file";
    harness.local().create_file(name);
    harness.spawn();
    harness.remote().assert_file(name);

    fs::remove_file(harness.local_path(name)).unwrap();
    wait();
    harness.remote().not_exists(name);
}

#[test]
fn filter() {
    let mut harness = Harness::prepare();
    let ex = "ex";
    harness.local().create_file(ex);
    harness.local().create_dir("in");
    let r#in = "in/in";
    harness.local().create_file(r#in);
    harness.local().create_dir("in/exx");
    let exex = "in/exx/ex";
    harness.local().create_file(exex);

    harness.spawn_with(&["-t=+ /in", "-t=- exx/", "-t=- /*", "to"]);
    harness.remote().assert_file(r#in);
    harness.remote().not_exists(ex);
    harness.remote().not_exists(exex);
}

#[test]
fn from() {
    let mut harness = Harness::prepare();
    let ex = "ex";
    harness.remote().create_file(ex);
    harness.remote().create_dir("in");
    let r#in = "in/in";
    harness.remote().create_file(r#in);
    harness.remote().create_dir("in/exx");
    let exex = "in/exx/ex";
    harness.remote().create_file(exex);

    harness.spawn_with(&["-f=+ /in", "-f=- exx/", "-f=- /*", "from"]);
    harness.local().assert_file(r#in);
    harness.local().not_exists(ex);
    harness.local().not_exists(exex);

    let new_name = "in/moved_file";
    fs::rename(harness.remote_path(exex), harness.remote_path(new_name)).unwrap();
    wait();
    harness.local().not_exists(exex);
    assert_eq!(harness.local().read(new_name), Manipulator::contents(exex));
}

#[test]
fn both() {
    let mut harness = Harness::prepare();
    let name_to = "to";
    let name_from = "from";
    harness.local().create_file(name_to);
    harness.remote().create_file(name_from);
    harness.spawn_with(&["-t=- /from", "-f=- /to", "both"]);
    harness.remote().assert_file(name_to);
    harness.local().assert_file(name_from);
}

struct Harness {
    child: Option<AutoKill>,
    cwd: TempDir,
    local: TempDir,
    remote: TempDir,
}

impl Harness {
    fn prepare() -> Self {
        Self {
            child: None,
            cwd: tempdir().unwrap(),
            local: tempdir().unwrap(),
            remote: tempdir().unwrap(),
        }
    }

    fn spawn_with(&mut self, args: &[&str]) {
        assert!(self.child.is_none());

        let mut local_arg = self.local.path().as_os_str().to_os_string();
        local_arg.push("/");
        let mut remote_arg = self.remote.path().as_os_str().to_os_string();
        remote_arg.push("/");

        let path = Path::new(env!("CARGO_BIN_EXE_syncbeaver_notify"))
            .parent()
            .unwrap();
        let mut path = path.as_os_str().to_os_string();
        path.push(":");
        let suffix = std::env::var_os("PATH").unwrap_or_default();
        path.push(suffix);

        // Set CWD to avoid failures changing the user’s data.
        let child = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
            .current_dir(&self.cwd)
            .args(args)
            .arg(local_arg)
            .arg(remote_arg)
            .env("PATH", path)
            .spawn()
            .unwrap();
        self.child = Some(AutoKill(child));
        wait();
    }

    fn spawn(&mut self) {
        self.spawn_with(&["to"]);
    }

    fn local(&self) -> Manipulator<'_> {
        Manipulator::new(self.local.path())
    }

    fn remote(&self) -> Manipulator<'_> {
        Manipulator::new(self.remote.path())
    }

    fn local_path(&self, path: &str) -> PathBuf {
        self.local.path().join(path)
    }

    #[allow(unused)]
    fn remote_path(&self, path: &str) -> PathBuf {
        self.remote.path().join(path)
    }
}

struct Manipulator<'p> {
    root: &'p Path,
}

impl<'p> Manipulator<'p> {
    fn new(root: &'p Path) -> Self {
        Manipulator { root }
    }

    fn create_file(&self, path: &str) {
        fs::write(self.path(path), Self::contents(path)).unwrap();
    }

    fn create_dir(&self, path: &str) {
        fs::create_dir(self.path(path)).unwrap();
    }

    fn read(&self, path: &str) -> String {
        String::from_utf8(fs::read(self.path(path)).unwrap()).unwrap()
    }

    fn assert_file(&self, path: &str) {
        let contents = self.read(path);
        assert_eq!(contents, Self::contents(path));
    }

    fn not_exists(&self, path: &str) {
        assert!(!self.path(path).exists());
    }

    fn contents(path: &str) -> String {
        format!(">>{path}<<")
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }
}

pub struct AutoKill(pub Child);

impl Drop for AutoKill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

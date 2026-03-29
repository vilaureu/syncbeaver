mod common;

use std::{
    ffi::OsString,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};

use tempfile::{TempDir, tempdir};

use crate::common::{rust_log, wait};

#[test]
fn args() {
    let arguments = [
        &["to", "/nonexistent", "/nonexistent/"],
        &["to", "/nonexistent/", "/nonexistent"],
        &["to", "nonexistent:/nonexistent/", "/nonexistent/"],
    ];

    for args in arguments {
        let output = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
            .args(args)
            .env("RUST_LOG", rust_log())
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            str::from_utf8(&output.stderr)
                .unwrap()
                .contains("error: invalid value")
        );
    }
}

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
    harness.spawn_with(&["-t=+ /in", "-t=- exx/", "-t=- /*", "to"]);

    let ex = "ex";
    harness.local().create_file(ex);
    harness.local().create_dir("in");
    let r#in = "in/in";
    harness.local().create_file(r#in);
    harness.local().create_dir("in/exx");
    let exex = "in/exx/ex";
    harness.local().create_file(exex);

    wait();

    harness.remote().assert_file(r#in);
    harness.remote().not_exists(ex);
    harness.remote().not_exists(exex);
}

#[test]
fn from() {
    let mut harness = Harness::prepare();
    harness.spawn_with(&["-f=+ /in", "-f=- exx/", "-f=- /*", "from"]);

    let ex = "ex";
    harness.remote().create_file(ex);
    harness.remote().create_dir("in");
    let r#in = "in/in";
    harness.remote().create_file(r#in);
    harness.remote().create_dir("in/exx");
    let exex = "in/exx/ex";
    harness.remote().create_file(exex);

    wait();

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

#[test]
fn ssh() {
    let sshd = Sshd::spawn();
    let mut harness = Harness::prepare();
    harness.set_remote(sshd.dir().as_os_str().to_os_string());

    let name_to = "to";
    let name_from = "from";
    harness.local().create_file(name_to);
    harness.remote().create_file(name_from);
    harness.spawn_with(&["-t=- /from", "-f=- /to", "both"]);
    sleep(Duration::from_millis(1000));
    harness.remote().assert_file(name_to);
    harness.local().assert_file(name_from);

    let contents = "MODIFIED";
    fs::write(harness.remote_path(name_from), contents).unwrap();
    sleep(Duration::from_millis(1000));
    assert_eq!(harness.local().read(name_from), contents);
}

#[test]
fn wait_success() {
    let mut harness = Harness::prepare();
    harness.spawn();

    let status = Command::new(env!("CARGO_BIN_EXE_syncbeaver_wait"))
        .current_dir(&harness.local.path())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn wait_busy() {
    let mut harness = Harness::prepare();
    harness.spawn();

    harness.local().create_file("busy_file_before");
    let mut child = Command::new(env!("CARGO_BIN_EXE_syncbeaver_wait"))
        .current_dir(&harness.local.path())
        .spawn()
        .unwrap();
    harness.local().create_file("busy_file_after");
    let status = child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn wait_no_socket() {
    let status = Command::new(env!("CARGO_BIN_EXE_syncbeaver_wait"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success());
}

struct Harness {
    child: Option<AutoKill>,
    cwd: TempDir,
    local: TempDir,
    remote: TempDir,
    remote_arg: OsString,
    path_env: OsString,
}

impl Harness {
    fn prepare() -> Self {
        let remote = tempdir().unwrap();
        let mut remote_arg = remote.path().as_os_str().to_os_string();
        remote_arg.push("/");
        Self {
            child: None,
            cwd: tempdir().unwrap(),
            local: tempdir().unwrap(),
            remote,
            remote_arg,
            path_env: extended_path(),
        }
    }

    fn set_remote(&mut self, mut path: OsString) {
        let mut remote_arg = OsString::from("syncbeavertestremote:");
        remote_arg.push(&self.remote_arg);
        self.remote_arg = remote_arg;

        path.push(":");
        path.push(&self.path_env);
        self.path_env = path;
    }

    fn spawn_with(&mut self, args: &[&str]) {
        assert!(self.child.is_none());

        let mut local_arg = self.local.path().as_os_str().to_os_string();
        local_arg.push("/");

        // Set CWD to avoid failures changing the user’s data.
        let child = Command::new(env!("CARGO_BIN_EXE_syncbeaver"))
            .current_dir(&self.cwd)
            .args(args)
            .arg(local_arg)
            .arg(&self.remote_arg)
            .env("PATH", &self.path_env)
            .env("RUST_LOG", rust_log())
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

struct AutoKill(Child);

impl Drop for AutoKill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Sshd {
    dir: TempDir,
}

impl Sshd {
    fn spawn() -> Self {
        let dir = tempdir().unwrap();

        let contents = format!(
            "
                Host syncbeavertestremote
                HostName 127.0.0.115
                Port 2222
                IdentityFile {}/key
            ",
            dir.path().to_str().unwrap()
        );
        let ssh_config_path = dir.path().join("ssh_config");
        fs::write(&ssh_config_path, contents).unwrap();

        let command_output = Command::new("sh")
            .args(["-c", "command -v ssh"])
            .output()
            .unwrap();
        assert!(command_output.status.success());
        let ssh_path_orig = str::from_utf8(&command_output.stdout).unwrap().trim_end();

        let known_hosts_path = dir.path().join("known_hosts");
        let ssh_path = dir.path().join("ssh");
        fs::write(
            &ssh_path,
            format!(
                "#!/bin/sh\nexec {ssh_path_orig} -F {} -o UserKnownHostsFile={} \"$@\"\n",
                ssh_config_path.to_str().unwrap(),
                known_hosts_path.to_str().unwrap()
            ),
        )
        .unwrap();
        fs::set_permissions(ssh_path, Permissions::from_mode(0o700)).unwrap();

        let success = Command::new("ssh-keygen")
            .args(["-f", "key", "-t", "ed25519", "-N", ""])
            .current_dir(&dir)
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(success);

        let contents = format!(
            "
                Port 2222
                ListenAddress 127.0.0.115
                HostKey {dir}/key
                AuthorizedKeysFile {dir}/key.pub
                PasswordAuthentication no
                StrictModes no
                SetEnv PATH={path}
                PidFile sshd.pid
            ",
            dir = dir.path().to_str().unwrap(),
            path = extended_path().to_str().unwrap()
        );
        fs::write(dir.path().join("sshd_config"), contents).unwrap();

        let key_pub = fs::read(dir.path().join("key.pub")).unwrap();
        let known_hosts = format!("[127.0.0.115]:2222 {}", str::from_utf8(&key_pub).unwrap());
        fs::write(known_hosts_path, known_hosts).unwrap();

        let command_output = Command::new("sh")
            .args(["-c", "command -v sshd"])
            .output()
            .unwrap();
        assert!(command_output.status.success());
        let sshd_path = str::from_utf8(&command_output.stdout).unwrap().trim_end();

        let success = Command::new(sshd_path)
            .current_dir(&dir)
            .args(["-ef", "sshd_config"])
            .status()
            .unwrap()
            .success();
        assert!(success);

        // Wait for the SSH demon to spawn and create its PID file.
        let mut tries = 0;
        while !fs::exists(dir.path().join("sshd.pid")).unwrap() {
            assert!(tries < 10);
            wait();
            tries += 1;
        }

        Self { dir }
    }

    fn dir(&self) -> &Path {
        self.dir.path()
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let pid = fs::read(self.dir.path().join("sshd.pid")).unwrap();
        let pid = str::from_utf8(&pid).unwrap().trim_end();
        // Because synbeaver does not gracefully terminate child processes yet, we need to kill the
        // open sshd-sessions manually.
        Command::new("pkill")
            .args(["--parent", pid])
            .status()
            .unwrap();
        Command::new("kill").arg(pid).status().unwrap();
    }
}

fn extended_path() -> OsString {
    let path = Path::new(env!("CARGO_BIN_EXE_syncbeaver_notify"))
        .parent()
        .unwrap();
    let mut path = path.as_os_str().to_os_string();
    path.push(":");
    let suffix = std::env::var_os("PATH").unwrap_or_default();
    path.push(suffix);
    path
}

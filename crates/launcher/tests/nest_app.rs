//! `nest-app` against a stand-in `ssh` that runs the launcher's command here.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const REMOTE: &str = "/media/scratch/.nest-apps/nest-launcher";

/// A stand-in ssh: drops its options and `root@UNIT`, then runs the rest
/// with the launcher in place of the unit's, on folders under `$NEST_TEST_DIR`.
/// `install` and `list` also get the key that signed the packages.
fn stand_in(dir: &Path) -> PathBuf {
    let script = dir.join("ssh");
    let body = format!(
        r#"#!/bin/sh
while [ "$#" -gt 0 ]; do
    case "$1" in
        root@*) shift; break ;;
        *) shift ;;
    esac
done
[ "$1" = "{REMOTE}" ] || {{ echo "unexpected program $1" >&2; exit 97; }}
shift
command="$1"
case "$command" in
    install|list) exec "$NEST_TEST_LAUNCHER" "$@" --trust "$NEST_TEST_KEY.pub" --apps "$NEST_TEST_DIR/apps" --programs "$NEST_TEST_DIR/programs" ;;
    *) exec "$NEST_TEST_LAUNCHER" "$@" --apps "$NEST_TEST_DIR/apps" --programs "$NEST_TEST_DIR/programs" ;;
esac
"#
    );
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

struct Setup {
    dir: tempfile::TempDir,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        stand_in(dir.path());
        Setup { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn app(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nest-app"))
            .args(args)
            .env("NEST_SSH", self.path("ssh"))
            .env("SSH_OPTS", "-i somekey -o StrictHostKeyChecking=no")
            .env("NEST_TEST_LAUNCHER", env!("CARGO_BIN_EXE_nest-launcher"))
            .env("NEST_TEST_KEY", self.path("key"))
            .env("NEST_TEST_DIR", self.path("unit"))
            .output()
            .unwrap()
    }

    /// An app folder holding `app.json` at `version` and a program.
    fn folder(&self, version: &str) -> PathBuf {
        let root = self.path("hello-src");
        std::fs::create_dir_all(root.join("build")).unwrap();
        std::fs::write(
            root.join("app.json"),
            format!(r#"{{"id":"hello","name":"Hello","version":"{version}","exec":"bin/hello"}}"#),
        )
        .unwrap();
        std::fs::write(root.join("build/hello"), b"program").unwrap();
        root
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn s(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn packs_signs_installs_lists_and_removes() {
    let t = Setup::new();
    let key = t.path("key");

    let o = t.app(&["keygen", s(&key)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let public = std::fs::read_to_string(t.path("key.pub")).unwrap();
    assert_eq!(out(&o).trim(), public.trim());
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    let again = t.app(&["keygen", s(&key)]);
    assert_eq!(again.status.code(), Some(1));
    assert!(err(&again).contains("already exists"), "{}", err(&again));

    let folder = t.folder("1.0.0");
    let program = folder.join("build/hello");
    let v1 = t.path("hello-1.nestapp");
    let o = t.app(&["pack", s(&folder), "--program", s(&program), "--sign", s(&key), "-o", s(&v1)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(out(&o), format!("{}\nsigned by {}\n", v1.display(), public.trim()));

    let o = t.app(&["install", "192.0.2.10", s(&v1)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(out(&o).starts_with("installed hello 1.0.0, signed by key"), "{}", out(&o));

    let o = t.app(&["list", "192.0.2.10"]);
    assert_eq!(out(&o), "hello\tHello\t1.0.0\tsigned\t\n", "{}", err(&o));

    // The app writes a file of its own; v2 is unsigned.
    let data = t.path("unit/apps/hello/own");
    std::fs::write(&data, "settings").unwrap();
    let folder = t.folder("2.0.0");
    let v2 = t.path("hello-2.nestapp");
    let o = t.app(&["pack", s(&folder), "--program", s(&folder.join("build/hello")), "-o", s(&v2)]);
    assert_eq!(out(&o), format!("{}\nunsigned\n", v2.display()), "{}", err(&o));
    let o = t.app(&["install", "192.0.2.10", s(&v2)]);
    assert!(out(&o).contains("(was 1.0.0)"), "{}{}", out(&o), err(&o));

    let o = t.app(&["remove", "192.0.2.10", "hello", "--keep-data"]);
    assert_eq!(out(&o), "removed hello\n", "{}", err(&o));
    assert!(!t.path("unit/apps/hello").exists());

    let o = t.app(&["install", "192.0.2.10", s(&v2)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "settings");
}

#[test]
fn a_file_that_is_not_a_package_is_refused_before_connecting() {
    let t = Setup::new();
    let junk = t.path("junk.nestapp");
    std::fs::write(&junk, b"not a package").unwrap();
    // No stand-in ssh: any connection attempt would fail differently.
    let o = Command::new(env!("CARGO_BIN_EXE_nest-app"))
        .args(["install", "192.0.2.10", s(&junk)])
        .env("NEST_SSH", t.path("no-such-ssh"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).starts_with("nest-app: "), "{}", err(&o));
    assert!(!err(&o).contains("no-such-ssh"), "{}", err(&o));
}

#[test]
fn a_bad_id_is_refused_before_connecting() {
    let t = Setup::new();
    let o = Command::new(env!("CARGO_BIN_EXE_nest-app"))
        .args(["remove", "192.0.2.10", "../x"])
        .env("NEST_SSH", t.path("no-such-ssh"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(!err(&o).contains("no-such-ssh"), "{}", err(&o));
}

#[test]
fn ssh_status_passes_through() {
    let t = Setup::new();
    // The stand-in runs the launcher, which refuses to remove what is not there.
    let o = t.app(&["remove", "192.0.2.10", "ghost"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("nest-launcher: "), "{}", err(&o));
}

#[test]
fn a_signed_package_with_a_changed_member_is_refused_before_connecting() {
    use std::io::{Read, Write};
    let t = Setup::new();
    let key = t.path("key");
    assert_eq!(t.app(&["keygen", s(&key)]).status.code(), Some(0));
    let folder = t.folder("1.0.0");
    let program = folder.join("build/hello");
    let file = t.path("hello.nestapp");
    let o = t.app(&["pack", s(&folder), "--program", s(&program), "--sign", s(&key), "-o", s(&file)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));

    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(&std::fs::read(&file).unwrap()[..]).read_to_end(&mut tar).unwrap();
    let at = tar.windows(7).position(|w| w == b"program").unwrap();
    tar[at] = b'P';
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    std::fs::write(&file, gz.finish().unwrap()).unwrap();

    let o = Command::new(env!("CARGO_BIN_EXE_nest-app"))
        .args(["install", "192.0.2.10", s(&file)])
        .env("NEST_SSH", t.path("no-such-ssh"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("not an app package"), "{}", err(&o));
    assert!(!err(&o).contains("no-such-ssh"), "{}", err(&o));
}

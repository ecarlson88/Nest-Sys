//! `nest-launcher install`, `remove` and `list`, run as the unit's shell would.
#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use launcher::package::keys;
use launcher::package::pack::{pack, Input};

fn package(key: Option<&ed25519_dalek::SigningKey>) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("app.json"), r#"{"id":"hello","name":"Hello","version":"1.0.0","exec":"bin/hello"}"#)
        .unwrap();
    std::fs::create_dir(root.join("build")).unwrap();
    std::fs::write(root.join("build/hello"), b"program").unwrap();
    let input = Input { folder: root.to_path_buf(), programs: vec![root.join("build/hello")] };
    let mut out = Vec::new();
    pack(&input, key, &mut out).unwrap();
    out
}

fn run(dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nest-launcher"))
        .args(args)
        .arg("--apps")
        .arg(dir.join("apps"))
        .arg("--programs")
        .arg(dir.join("programs"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn installs_lists_and_removes_an_app() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = package(None);

    let o = run(dir.path(), &["install", "-"], &bytes);
    assert_eq!(out(&o), "installed hello 1.0.0, unsigned\n", "{}", err(&o));
    assert_eq!(o.status.code(), Some(0));

    let o = run(dir.path(), &["list"], b"");
    assert_eq!(out(&o), "hello\tHello\t1.0.0\tunsigned\t\n");

    let o = run(dir.path(), &["install", "-", "--require-signature"], &bytes);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("unsigned"), "{}", err(&o));

    let o = run(dir.path(), &["remove", "hello"], b"");
    assert_eq!(out(&o), "removed hello\n");
    assert_eq!(out(&run(dir.path(), &["list"], b"")), "");

    let o = run(dir.path(), &["remove", "hello"], b"");
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).starts_with("nest-launcher: "), "{}", err(&o));
}

#[test]
fn installs_from_a_file_and_reports_the_old_version() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("hello.nestapp");
    std::fs::write(&file, package(None)).unwrap();
    let path = file.to_str().unwrap();
    assert_eq!(out(&run(dir.path(), &["install", path], b"")), "installed hello 1.0.0, unsigned\n");
    assert_eq!(out(&run(dir.path(), &["install", path], b"")), "installed hello 1.0.0 (was 1.0.0), unsigned\n");
}

#[test]
fn bad_usage_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(run(dir.path(), &["install"], b"").status.code(), Some(2));
    assert_eq!(run(dir.path(), &["remove"], b"").status.code(), Some(2));
    assert_eq!(run(dir.path(), &["list", "--bogus"], b"").status.code(), Some(2));
}

#[test]
fn trust_adds_a_key_for_one_call() {
    let dir = tempfile::tempdir().unwrap();
    let key = keys::signing_key("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=").unwrap();
    let pubfile = dir.path().join("key.pub");
    std::fs::write(&pubfile, keys::public_key_text(&key)).unwrap();
    let pubpath = pubfile.to_str().unwrap();
    let bytes = package(Some(&key));

    let o = run(dir.path(), &["install", "-", "--require-signature"], &bytes);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("does not trust"), "{}", err(&o));

    let o = run(dir.path(), &["install", "-", "--require-signature", "--trust", pubpath], &bytes);
    // Keys given with --trust are numbered after the built-in ones.
    let expected = format!("installed hello 1.0.0, signed by key {}\n", keys::TRUSTED.len());
    assert_eq!(out(&o), expected, "{}", err(&o));

    assert_eq!(out(&run(dir.path(), &["list"], b"")), "hello\tHello\t1.0.0\tunsigned\t\n");
    assert_eq!(out(&run(dir.path(), &["list", "--trust", pubpath], b"")), "hello\tHello\t1.0.0\tsigned\t\n");
}

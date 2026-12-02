//! The host side of app packages: packs, signs and installs `.nestapp`
//! files for a unit.
//!
//!     nest-app pack FOLDER --program PATH [--program PATH]...
//!         [--sign KEYFILE] [-o OUT]
//!     nest-app keygen KEYFILE
//!     nest-app install UNIT FILE
//!     nest-app remove UNIT ID [--keep-data]
//!     nest-app list UNIT
//!
//! `pack` writes `OUT` (default `./<id>-<version>.nestapp`) and prints its
//! path, then `signed by <public key>` or `unsigned`. `keygen` writes the
//! private key (its seed, readable by its owner alone) to KEYFILE and the
//! public key to KEYFILE.pub, and prints the public key.
//!
//! `install`, `remove` and `list` run `nest-launcher` on the unit over
//! `ssh` as root: the program named by `NEST_SSH` (default `ssh`), given
//! the words of `SSH_OPTS` (split on white space, with no quoting) before `root@UNIT`. Its output and exit status
//! are passed on. `install` reads the file here first, so a file that is not
//! a package costs no login.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use launcher::package::pack::{pack, Input};
use launcher::package::read::{self, Signatures};
use launcher::package::{keys, Id};

/// The launcher on the unit.
const REMOTE: &str = "/media/scratch/.nest-apps/nest-launcher";

/// The arguments of the ssh program: its options, the unit, the launcher's
/// path and `remote`.
pub fn ssh_command(unit: &str, ssh_opts: &str, remote: &[&str]) -> Vec<String> {
    let mut words: Vec<String> = ssh_opts.split_whitespace().map(str::to_owned).collect();
    words.push(format!("root@{unit}"));
    words.push(REMOTE.to_owned());
    words.extend(remote.iter().map(|word| (*word).to_owned()));
    words
}

/// The launcher's arguments for `remove`, once the id reads as one.
fn remove_command(id: &str, keep_data: bool) -> Result<Vec<String>, String> {
    Id::parse(id).map_err(|e| format!("{id}: {e}"))?;
    let mut words = vec!["remove".to_owned(), id.to_owned()];
    if keep_data {
        words.push("--keep-data".to_owned());
    }
    Ok(words)
}

fn usage() -> String {
    "usage:\n  nest-app pack FOLDER --program PATH [--program PATH]... [--sign KEYFILE] [-o OUT]\n  \
     nest-app keygen KEYFILE\n  nest-app install UNIT FILE\n  nest-app remove UNIT ID [--keep-data]\n  \
     nest-app list UNIT"
        .to_owned()
}

fn pack_command(args: Vec<String>) -> Result<(), String> {
    let (mut folder, mut programs, mut sign, mut out) = (None, Vec::new(), None, None);
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--program" => programs.push(PathBuf::from(value()?)),
            "--sign" => sign = Some(value()?),
            "-o" => out = Some(PathBuf::from(value()?)),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => return Err(usage()),
        }
    }
    let Some(folder) = folder else { return Err(usage()) };
    let key = match &sign {
        Some(file) => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            Some(keys::signing_key(&text).map_err(|e| format!("{file}: {e}"))?)
        }
        None => None,
    };
    let mut bytes = Vec::new();
    let meta = pack(&Input { folder, programs }, key.as_ref(), &mut bytes).map_err(|e| e.to_string())?;
    let out = out.unwrap_or_else(|| format!("{}-{}.nestapp", meta.id.as_str(), meta.version).into());
    std::fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}", out.display());
    match key {
        Some(key) => println!("signed by {}", keys::public_key_text(&key)),
        None => println!("unsigned"),
    }
    Ok(())
}

fn keygen_command(args: Vec<String>) -> Result<(), String> {
    let [file] = <[String; 1]>::try_from(args).map_err(|_| usage())?;
    let public_file = format!("{file}.pub");
    for path in [&file, &public_file] {
        if Path::new(path).exists() {
            return Err(format!("{path} already exists"));
        }
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("no random numbers: {e}"))?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let create = |path: &str, mode: u32| -> Result<File, String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        #[cfg(not(unix))]
        let _ = mode;
        options.open(path).map_err(|e| format!("{path}: {e}"))
    };
    let private = keys::signing_key_text(&seed);
    let public = keys::public_key_text(&key);
    let result = writeln!(create(&file, 0o600)?, "{private}")
        .map_err(|e| format!("{file}: {e}"))
        .and_then(|()| writeln!(create(&public_file, 0o644)?, "{public}").map_err(|e| format!("{public_file}: {e}")));
    if let Err(e) = result {
        // Neither file is left half made.
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&public_file);
        return Err(e);
    }
    println!("{public}");
    Ok(())
}

/// Runs ssh with `remote` for `unit`, `stdin` as its input, and passes its
/// status on.
fn ssh(unit: &str, remote: &[&str], stdin: Option<File>) -> Result<ExitCode, String> {
    let program = std::env::var_os("NEST_SSH").unwrap_or_else(|| "ssh".into());
    let opts = std::env::var_os("SSH_OPTS").unwrap_or_default().to_string_lossy().into_owned();
    let mut command = Command::new(&program);
    command.args(ssh_command(unit, &opts, remote));
    if let Some(file) = stdin {
        command.stdin(Stdio::from(file));
    }
    let status = command.status().map_err(|e| format!("{}: {e}", Path::new(&program).display()))?;
    Ok(match status.code() {
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(1),
    })
}

/// Whether the file reads as a package: unpacked into a folder that is
/// removed again, every check but the signature's key, which is the unit's
/// to judge.
fn check_package(file: &Path) -> Result<(), String> {
    let source = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    read::unpack_with(source, &scratch.path().join("package"), &[], Signatures::Ignore)
        .map(|_| ())
        .map_err(|e| format!("{}: not an app package: {e}", file.display()))
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let mut it = args.into_iter();
    let command = it.next().ok_or_else(usage)?;
    let rest: Vec<String> = it.collect();
    match command.as_str() {
        "pack" => pack_command(rest).map(|()| ExitCode::SUCCESS),
        "keygen" => keygen_command(rest).map(|()| ExitCode::SUCCESS),
        "install" => {
            let [unit, file] = <[String; 2]>::try_from(rest).map_err(|_| usage())?;
            check_package(Path::new(&file))?;
            let source = File::open(&file).map_err(|e| format!("{file}: {e}"))?;
            ssh(&unit, &["install", "-"], Some(source))
        }
        "remove" => {
            let mut keep_data = false;
            let mut positional = Vec::new();
            for arg in rest {
                match arg.as_str() {
                    "--keep-data" => keep_data = true,
                    s if s.starts_with('-') => return Err(format!("unknown option {s}")),
                    _ => positional.push(arg),
                }
            }
            let [unit, id] = <[String; 2]>::try_from(positional).map_err(|_| usage())?;
            let words = remove_command(&id, keep_data)?;
            ssh(&unit, &words.iter().map(String::as_str).collect::<Vec<_>>(), None)
        }
        "list" => {
            let [unit] = <[String; 1]>::try_from(rest).map_err(|_| usage())?;
            ssh(&unit, &["list"], None)
        }
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("nest-app: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_command_puts_the_options_before_the_unit() {
        assert_eq!(
            ssh_command("192.0.2.10", "-i k -o A=b", &["list"]),
            ["-i", "k", "-o", "A=b", "root@192.0.2.10", "/media/scratch/.nest-apps/nest-launcher", "list"]
        );
    }

    #[test]
    fn remove_refuses_an_id_that_is_not_one() {
        assert!(remove_command("../x", false).is_err());
        assert_eq!(remove_command("hello", true).unwrap(), ["remove", "hello", "--keep-data"]);
    }
}

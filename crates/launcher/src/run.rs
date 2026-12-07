//! Running an app: its program with its arguments, in its folder, with
//! NEST_APP_DIR set to that folder and the launcher's settings in the
//! environment (State::app_env), its output going where the launcher's
//! goes. The launcher waits for it to end, and stops it (SIGTERM, then
//! SIGKILL after a few seconds) if the launcher itself is asked to stop.

use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::catalog::App;
use crate::home::Outcome;

/// How long an app has to stop after SIGTERM before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// How often the launcher looks whether the app has ended.
const POLL: Duration = Duration::from_millis(50);

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub ran_ms: u64,
    pub outcome: Outcome,
}

/// Runs `app` with `env` added until it ends, or until `stop` is set (then
/// stops it).
pub fn run(app: &App, stop: &AtomicBool, env: &[(&'static str, String)]) -> Ended {
    let start = Instant::now();
    let child = Command::new(&app.exec)
        .args(&app.args)
        .current_dir(&app.dir)
        .env("NEST_APP_DIR", &app.dir)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return Ended { ran_ms: 0, outcome: Outcome::Failed(format!("could not start: {e}")) },
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if stop.load(Ordering::SeqCst) => break stop_child(&mut child),
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let ran_ms = start.elapsed().as_millis() as u64;
                return Ended { ran_ms, outcome: Outcome::Failed(format!("lost track of it: {e}")) };
            }
        }
    };
    let ran_ms = start.elapsed().as_millis() as u64;
    Ended { ran_ms, outcome: outcome(status) }
}

/// SIGTERM, then SIGKILL if it has not ended within STOP_GRACE.
fn stop_child(child: &mut Child) -> Option<std::process::ExitStatus> {
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a signal to our own child, which has not been waited for.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let until = Instant::now() + STOP_GRACE;
    while Instant::now() < until {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        std::thread::sleep(POLL);
    }
    let _ = child.kill();
    child.wait().ok()
}

fn outcome(status: Option<std::process::ExitStatus>) -> Outcome {
    use std::os::unix::process::ExitStatusExt;
    match status {
        Some(s) if s.success() => Outcome::Quit,
        Some(s) => match (s.code(), s.signal()) {
            (Some(code), _) => Outcome::Failed(format!("exit status {code}")),
            (_, Some(sig)) => Outcome::Failed(format!("stopped by signal {sig}")),
            _ => Outcome::Failed(format!("{s}")),
        },
        None => Outcome::Failed("could not be waited for".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sh(script: &str, dir: PathBuf) -> App {
        App {
            id: "t".into(),
            name: "T".into(),
            exec: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            dir,
            problem: None,
            icon: None,
            version: None,
        }
    }

    fn tmp() -> PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn a_quit_and_a_failure() {
        let go = AtomicBool::new(false);
        assert_eq!(run(&sh("exit 0", tmp()), &go, &[]).outcome, Outcome::Quit);
        assert_eq!(run(&sh("exit 3", tmp()), &go, &[]).outcome, Outcome::Failed("exit status 3".into()));
        assert_eq!(run(&sh("kill -9 $$", tmp()), &go, &[]).outcome, Outcome::Failed("stopped by signal 9".into()));
    }

    #[test]
    fn runs_in_its_folder_with_nest_app_dir() {
        let dir = std::fs::canonicalize(tmp()).unwrap();
        let script = format!("[ \"$NEST_APP_DIR\" = '{0}' ] && [ \"$(pwd -P)\" = '{0}' ]", dir.display());
        assert_eq!(run(&sh(&script, dir), &AtomicBool::new(false), &[]).outcome, Outcome::Quit);
    }

    #[test]
    fn apps_get_the_env() {
        let env = [("TZ", "JST-9".to_owned()), ("NEST_SCREEN_OFF", "never".to_owned())];
        let script = r#"[ "$TZ" = JST-9 ] && [ "$NEST_SCREEN_OFF" = never ]"#;
        assert_eq!(run(&sh(script, tmp()), &AtomicBool::new(false), &env).outcome, Outcome::Quit);
    }

    #[test]
    fn a_program_that_is_not_there_fails_to_start() {
        let mut app = sh("", tmp());
        app.exec = "/nowhere/app".into();
        let ended = run(&app, &AtomicBool::new(false), &[]);
        assert_eq!(ended.ran_ms, 0);
        assert!(matches!(&ended.outcome, Outcome::Failed(how) if how.starts_with("could not start")), "{ended:?}");
    }

    #[test]
    fn stopping_the_launcher_stops_the_app() {
        let stop = AtomicBool::new(true);
        let start = Instant::now();
        let ended = run(&sh("sleep 30", tmp()), &stop, &[]);
        assert!(start.elapsed() < Duration::from_secs(2), "took {:?}", start.elapsed());
        assert_eq!(ended.outcome, Outcome::Failed(format!("stopped by signal {}", libc::SIGTERM)));
    }
}

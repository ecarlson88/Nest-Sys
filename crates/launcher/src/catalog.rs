//! The installed apps: one folder each in the apps folder
//! (`/media/data/apps` on the unit), holding `app.json`:
//!
//! ```json
//! { "name": "Hello", "exec": "/media/scratch/.nest-apps/hello", "args": [] }
//! ```
//!
//! The folder's name is the app's id (what the launcher remembers as last
//! used). `name` is what the list shows (the id if left out). `exec` is
//! an absolute path, on the unit in `/media/scratch/.nest-apps`
//! (`/media/data` is mounted noexec), or, for an installed package, a
//! path inside `bin/` that runs from the app's folder in the programs
//! folder (`<programs>/<id>/<exec>`). `args` are optional.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::package::exec_inside_bin;
use nest_ui::canvas::Image;
use serde_json::Value;

/// An installed app.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its folder's name.
    pub id: String,
    pub name: String,
    pub exec: PathBuf,
    pub args: Vec<String>,
    /// Its folder: the app's working directory, and NEST_APP_DIR.
    pub dir: PathBuf,
    /// Why it cannot be started, if it cannot (its program is missing).
    pub problem: Option<String>,
    /// Its picture for the list (`icon.png` in its folder, if it can be
    /// read); without one the list shows its initials.
    pub icon: Option<Arc<Image>>,
    /// Its version, as its `app.json` gives it (installed from a package).
    pub version: Option<String>,
}

/// What was found in the apps folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// By name, then id.
    pub apps: Vec<App>,
    /// Folders that are not apps, and why: shown on the Info page and
    /// logged, so a typo in app.json is not a silent absence.
    pub skipped: Vec<(String, String)>,
}

impl Catalog {
    /// Reads every app in `dir`, a relative `exec` running from
    /// `programs/<id>`. A missing folder is an empty catalog.
    /// With `check_exec`, an app whose program is not there is listed with
    /// a problem (the simulator does not check: the programs are the
    /// unit's).
    pub fn load(dir: &Path, programs: &Path, check_exec: bool) -> Catalog {
        let mut c = Catalog::default();
        let Ok(entries) = std::fs::read_dir(dir) else { return c };
        for e in entries.flatten() {
            let path = e.path();
            if !path.is_dir() {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            if id.starts_with('.') {
                continue;
            }
            match read_app(&id, &path, programs, check_exec) {
                Ok(app) => c.apps.push(app),
                Err(why) => c.skipped.push((id, why)),
            }
        }
        c.apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        c.skipped.sort();
        c
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.apps.iter().position(|a| a.id == id)
    }
}

/// An app's `icon.png`; a bad one is logged, and the app is listed without.
fn read_icon(id: &str, dir: &Path) -> Option<Arc<Image>> {
    let data = std::fs::read(dir.join("icon.png")).ok()?;
    match Image::from_png(&data) {
        Ok(image) => Some(Arc::new(image)),
        Err(e) => {
            eprintln!("{id}: icon.png: {e}");
            None
        }
    }
}

fn read_app(id: &str, dir: &Path, programs: &Path, check_exec: bool) -> Result<App, String> {
    let file = dir.join("app.json");
    let text = std::fs::read(&file).map_err(|e| format!("app.json: {e}"))?;
    let v: Value = serde_json::from_slice(&text).map_err(|e| format!("app.json: {e}"))?;
    let name = match v.get("name") {
        None => id.to_owned(),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_owned(),
        Some(other) => return Err(format!("app.json: \"name\" should be text, not {other}")),
    };
    let exec = match v.get("exec") {
        Some(Value::String(s)) if Path::new(s).is_absolute() => PathBuf::from(s),
        Some(Value::String(s)) if exec_inside_bin(s) => programs.join(id).join(s),
        Some(Value::String(s)) => {
            return Err(format!("app.json: \"exec\" should be an absolute path or a path inside bin/, not {s:?}"))
        }
        _ => return Err("app.json: \"exec\" (the program's path) is missing".into()),
    };
    let args = match v.get("args") {
        None => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_str().map(str::to_owned).ok_or_else(|| format!("app.json: \"args\" should be text, not {x}")))
            .collect::<Result<_, _>>()?,
        Some(other) => return Err(format!("app.json: \"args\" should be a list, not {other}")),
    };
    let problem = (check_exec && !exec.is_file()).then(|| format!("{} is not installed", exec.display()));
    let version = v.get("version").and_then(Value::as_str).map(str::to_owned);
    Ok(App { id: id.to_owned(), name, exec, args, dir: dir.to_owned(), problem, icon: read_icon(id, dir), version })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of apps, each (folder, app.json) given.
    pub(crate) fn apps_dir(tag: &str, apps: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("launcher-catalog-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (folder, json) in apps {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join("app.json"), json).unwrap();
        }
        dir
    }

    #[test]
    fn reads_apps_sorted_by_name_and_says_why_others_are_skipped() {
        let dir = apps_dir(
            "read",
            &[
                ("qsys", r#"{"name": "Q-SYS", "exec": "/bin/sh", "args": ["-c", "true"]}"#),
                ("avc", r#"{"name": "OpenAVC", "exec": "/bin/sh"}"#),
                ("bare", r#"{"exec": "/bin/sh"}"#),
                ("broken", "{"),
                ("relative", r#"{"exec": "app"}"#),
                ("noexec", r#"{"name": "X"}"#),
            ],
        );
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("stray.txt"), "").unwrap();
        let c = Catalog::load(&dir, &dir.join("programs"), true);
        let names: Vec<&str> = c.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["bare", "OpenAVC", "Q-SYS"]);
        let q = &c.apps[c.index_of("qsys").unwrap()];
        assert_eq!(q.args, ["-c", "true"]);
        assert_eq!(q.dir, dir.join("qsys"));
        assert_eq!(q.problem, None);
        let skipped: Vec<&str> = c.skipped.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(skipped, ["broken", "empty", "noexec", "relative"]);
        assert!(c.skipped[3].1.contains("absolute"), "{:?}", c.skipped[3]);
    }

    #[test]
    fn an_app_whose_program_is_missing_is_listed_with_why() {
        let dir = apps_dir("missing", &[("gone", r#"{"name": "Gone", "exec": "/nowhere/app"}"#)]);
        let checked = Catalog::load(&dir, &dir.join("programs"), true);
        assert_eq!(checked.apps[0].problem.as_deref(), Some("/nowhere/app is not installed"));
        assert_eq!(Catalog::load(&dir, &dir.join("programs"), false).apps[0].problem, None);
    }

    #[test]
    fn an_icon_is_read_and_a_bad_one_does_not_lose_the_app() {
        let json = &serde_json::json!({ "exec": std::env::current_exe().unwrap() }).to_string();
        let dir = apps_dir("icons", &[("bad", json), ("good", json), ("none", json)]);
        std::fs::write(dir.join("bad/icon.png"), "not a png").unwrap();
        // Canvas::to_png writes RGB, which reading turns into RGBA.
        std::fs::write(dir.join("good/icon.png"), nest_ui::canvas::Canvas::new(8).to_png()).unwrap();
        let c = Catalog::load(&dir, &dir.join("programs"), false);
        let icons: Vec<bool> = c.apps.iter().map(|a| a.icon.is_some()).collect();
        assert_eq!(icons, [false, true, false]);
    }

    #[test]
    fn no_apps_folder_is_no_apps() {
        let c = Catalog::load(Path::new("/nowhere/apps"), Path::new("/nowhere/programs"), true);
        assert!(c.apps.is_empty() && c.skipped.is_empty());
    }

    #[test]
    fn a_relative_exec_runs_from_the_apps_program_folder() {
        let dir = apps_dir("relative", &[("hello", r#"{"id":"hello","version":"1","exec":"bin/hello"}"#)]);
        let programs = dir.join("programs");
        std::fs::create_dir_all(programs.join("hello/bin")).unwrap();
        std::fs::write(programs.join("hello/bin/hello"), "").unwrap();
        let c = Catalog::load(&dir, &programs, true);
        assert_eq!(c.apps[0].exec, programs.join("hello/bin/hello"));
        assert_eq!(c.apps[0].version.as_deref(), Some("1"));
        assert_eq!(c.apps[0].problem, None);
    }

    #[test]
    fn a_relative_exec_outside_bin_is_skipped_with_why() {
        let dir = apps_dir("outside", &[("up", r#"{"exec":"bin/../x"}"#), ("elsewhere", r#"{"exec":"lib/x"}"#)]);
        let c = Catalog::load(&dir, &dir.join("programs"), false);
        assert!(c.apps.is_empty());
        assert_eq!(c.skipped.len(), 2);
        assert!(c.skipped.iter().all(|(_, why)| why.contains("exec")), "{:?}", c.skipped);
    }
}

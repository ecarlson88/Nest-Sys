//! Get apps as state: the catalog last fetched, what the worker is doing,
//! and the rows the page lists, with what each can do. No drawing, no
//! network: the front end runs a [`crate::getapps::Worker`] and passes its
//! reports to [`Shelf::report`].

use crate::catalog::{App, Catalog};
use crate::getapps::{self, Offer, Report};
use crate::package::published::{Entry, Published};
use crate::package::{Channel, Kind, Version, LAUNCHER_VERSION};

/// How soon after the launcher starts the first fetch is made.
pub const FIRST_FETCH_MS: u64 = 60_000;
/// How often the catalog is fetched again.
pub const FETCH_EVERY_MS: u64 = 6 * 3_600_000;
/// Opening Get apps fetches again if the last try is older than this.
pub const FRESH_MS: u64 = 5 * 60_000;
/// The longest name and summary shown, in characters.
const MAX_NAME: usize = 28;
const MAX_SUMMARY: usize = 64;

/// A download, install or remove under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub removing: bool,
    /// Bytes downloaded, of `total`.
    pub done: u64,
    pub total: u64,
    /// Downloaded, and being installed.
    pub installing: bool,
}

/// What a row of Get apps can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Can {
    Install,
    Update,
    Remove,
    /// A newer version needs this launcher version or newer.
    NeedsLauncher(String),
    /// A newer launcher, which goes on over SSH for now.
    LauncherOverSsh,
    Nothing,
}

/// A row of Get apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub summary: Option<String>,
    /// The version here.
    pub installed: Option<String>,
    /// The version in the catalog, if it lists this.
    pub available: Option<String>,
    pub can: Can,
    /// The catalog's entry, for an install or update.
    pub entry: Option<Entry>,
    /// The entry is a beta.
    pub beta: bool,
    /// Installed, and the catalog has only a beta of it, which Beta apps
    /// being off hides.
    pub beta_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    /// The catalog last accepted (kept from before, or fetched).
    pub published: Option<Published>,
    /// A fetch is under way.
    pub checking: bool,
    /// Why the last fetch failed, until one succeeds.
    pub error: Option<String>,
    /// When the last fetch was asked for.
    pub tried_ms: Option<u64>,
    pub job: Option<Job>,
    /// How the last job ended, by its id: what was done, or why not.
    pub said: Option<(String, Result<String, String>)>,
    /// Betas are offered too (the Beta apps setting).
    pub beta: bool,
}

/// `text` with control characters as spaces, cut to `max` characters.
pub fn shown(text: &str, max: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    if clean.chars().count() <= max {
        clean.to_owned()
    } else {
        let cut: String = clean.chars().take(max - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

impl Shelf {
    /// The catalog's entries for this unit.
    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.published.iter().flat_map(|p| p.apps.iter()).filter(|e| e.for_this_device())
    }

    /// What the catalog offers of app `id`: its stable entry, or with
    /// [`Shelf::beta`] the newer of its stable and beta.
    pub fn app_entry(&self, id: &str) -> Option<&Entry> {
        self.published.as_ref()?.offered(id, self.beta).filter(|e| e.kind == Kind::App)
    }

    /// Whether the catalog has a beta of app `id` for this unit that Beta
    /// apps being off hides.
    fn hidden_beta(&self, id: &str) -> bool {
        !self.beta
            && self
                .published
                .as_ref()
                .and_then(|p| p.entry(id, Channel::Beta))
                .is_some_and(|e| e.kind == Kind::App && e.for_this_device())
    }

    /// Whether the catalog has a newer version of `app` that this launcher
    /// can run: the mark on its icon.
    pub fn has_update(&self, app: &App) -> bool {
        let installed = app.version.as_deref().and_then(|v| Version::parse(v).ok());
        self.app_entry(&app.id)
            .is_some_and(|e| installed.is_some() && getapps::offer(e, installed.as_ref()) == Offer::Update)
    }

    /// How many installed apps have an update.
    pub fn updates(&self, catalog: &Catalog) -> usize {
        catalog.apps.iter().filter(|app| self.has_update(app)).count()
    }

    /// The page's rows: the launcher, then the installed apps, then those
    /// in the catalog not installed.
    pub fn rows(&self, catalog: &Catalog) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(entry) = self.entries().find(|e| e.kind == Kind::Launcher) {
            let mine = crate::package::launcher_version();
            let can = match getapps::offer(entry, Some(&mine)) {
                Offer::Update => Can::LauncherOverSsh,
                Offer::NeedsLauncher(min) => Can::NeedsLauncher(min),
                _ => Can::Nothing,
            };
            rows.push(Row {
                id: entry.id.to_string(),
                name: "Launcher".into(),
                summary: entry.summary.as_deref().map(|s| shown(s, MAX_SUMMARY)),
                installed: Some(LAUNCHER_VERSION.into()),
                available: Some(entry.version.to_string()),
                can,
                entry: None,
                beta: entry.channel == Channel::Beta,
                beta_only: false,
            });
        }
        for app in &catalog.apps {
            let entry = self.app_entry(&app.id);
            let installed = app.version.as_deref().and_then(|v| Version::parse(v).ok());
            let can = match entry.map(|e| getapps::offer(e, installed.as_ref())) {
                // Put on by hand, with no version: the catalog's takes it over.
                Some(Offer::Update | Offer::Install) => Can::Update,
                Some(Offer::NeedsLauncher(min)) => Can::NeedsLauncher(min),
                _ => Can::Remove,
            };
            rows.push(Row {
                id: app.id.clone(),
                name: shown(&app.name, MAX_NAME),
                summary: entry.and_then(|e| e.summary.as_deref()).map(|s| shown(s, MAX_SUMMARY)),
                installed: Some(app.version.clone().unwrap_or_else(|| "by hand".into())),
                available: entry.map(|e| e.version.to_string()),
                can,
                entry: entry.cloned(),
                beta: entry.is_some_and(|e| e.channel == Channel::Beta),
                beta_only: entry.is_none() && self.hidden_beta(&app.id),
            });
        }
        let mut ids: Vec<&str> = self
            .entries()
            .filter(|e| e.kind == Kind::App && catalog.index_of(e.id.as_str()).is_none())
            .map(|e| e.id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let mut more: Vec<Row> = ids
            .into_iter()
            .filter_map(|id| self.app_entry(id))
            .map(|e| Row {
                id: e.id.to_string(),
                name: shown(&e.name, MAX_NAME),
                summary: e.summary.as_deref().map(|s| shown(s, MAX_SUMMARY)),
                installed: None,
                available: Some(e.version.to_string()),
                can: match getapps::offer(e, None) {
                    Offer::Install => Can::Install,
                    Offer::NeedsLauncher(min) => Can::NeedsLauncher(min),
                    _ => Can::Nothing,
                },
                entry: Some(e.clone()),
                beta: e.channel == Channel::Beta,
                beta_only: false,
            })
            .collect();
        more.sort_by_key(|row| row.name.to_lowercase());
        rows.extend(more);
        rows
    }

    /// Whether a fetch is due at `now_ms` on the background schedule (a
    /// minute after start, then every 6 hours); if so, it is marked asked.
    pub fn due(&mut self, now_ms: u64) -> bool {
        let due = match self.tried_ms {
            None => now_ms >= FIRST_FETCH_MS,
            Some(at) => now_ms.saturating_sub(at) >= FETCH_EVERY_MS,
        };
        self.ask_if(due, now_ms)
    }

    /// Whether opening the page should fetch: nothing tried in 5 minutes.
    pub fn stale(&mut self, now_ms: u64) -> bool {
        let stale = self.tried_ms.is_none_or(|at| now_ms.saturating_sub(at) >= FRESH_MS);
        self.ask_if(stale, now_ms)
    }

    fn ask_if(&mut self, wanted: bool, now_ms: u64) -> bool {
        if !wanted || self.checking {
            return false;
        }
        self.checking = true;
        self.tried_ms = Some(now_ms);
        true
    }

    /// Starts a job for `row`.
    pub fn start(&mut self, row: &Row, removing: bool) {
        let total = row.entry.as_ref().map_or(0, |e| e.size);
        self.job =
            Some(Job { id: row.id.clone(), name: row.name.clone(), removing, done: 0, total, installing: false });
        self.said = None;
    }

    /// What the worker said.
    pub fn report(&mut self, report: Report) {
        match report {
            Report::Catalog(Ok(published)) => {
                self.published = Some(published);
                self.error = None;
                self.checking = false;
            }
            Report::Catalog(Err(why)) => {
                self.error = Some(why);
                self.checking = false;
            }
            Report::Progress { id, done } => {
                if let Some(job) = self.job.as_mut().filter(|job| job.id == id) {
                    job.done = done;
                }
            }
            Report::Installing(id) => {
                if let Some(job) = self.job.as_mut().filter(|job| job.id == id) {
                    job.installing = true;
                }
            }
            Report::Done { id, result } => {
                if self.job.as_ref().is_some_and(|job| job.id == id) {
                    self.job = None;
                }
                self.said = Some((id, result));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn entry_on(id: &str, version: &str, channel: &str) -> serde_json::Value {
        let kind = if id == "launcher" { "launcher" } else { "app" };
        serde_json::json!({ "id": id, "kind": kind, "channel": channel, "name": id.to_uppercase(), "version": version,
            "url": format!("https://x.test/{id}-{version}.nestapp"), "sha256": HASH, "size": 10 })
    }

    fn entry(id: &str, version: &str) -> serde_json::Value {
        entry_on(id, version, "stable")
    }

    fn shelf_with(entries: Vec<serde_json::Value>, beta: bool) -> Shelf {
        let json = serde_json::json!({ "format": 2, "serial": 1, "apps": entries });
        Shelf { published: Some(Published::parse(json.to_string().as_bytes()).unwrap()), beta, ..Shelf::default() }
    }

    fn shelf(entries: Vec<serde_json::Value>) -> Shelf {
        shelf_with(entries, false)
    }

    /// `hello` stable 0.2.0 and beta 0.2.0.417, and `fresh` beta-only 0.1.0.9.
    fn catalog_both() -> Vec<serde_json::Value> {
        vec![entry("hello", "0.2.0"), entry_on("hello", "0.2.0.417", "beta"), entry_on("fresh", "0.1.0.9", "beta")]
    }

    /// The apps installed, by id and version.
    fn installed(apps: &[(&str, &str)]) -> Catalog {
        Catalog { apps: apps.iter().map(|(id, version)| app(id, Some(version))).collect(), skipped: vec![] }
    }

    fn app(id: &str, version: Option<&str>) -> App {
        App {
            id: id.into(),
            name: id.to_uppercase(),
            exec: PathBuf::from("/bin/true"),
            args: vec![],
            dir: PathBuf::from("/tmp"),
            problem: None,
            icon: None,
            version: version.map(str::to_owned),
        }
    }

    #[test]
    fn rows_are_the_launcher_then_installed_then_the_rest() {
        let mut needs = entry("zed", "1");
        needs["min_launcher"] = "999".into();
        let mut elsewhere = entry("other", "1");
        elsewhere["devices"] = serde_json::json!(["onyx"]);
        let s = shelf(vec![
            entry("timer", "1.0"),
            entry("launcher", "9.0"),
            entry("qsys", "2.0"),
            entry("spotify", "1.0"),
            needs,
            elsewhere,
        ]);
        let catalog = Catalog {
            apps: vec![app("crestron", None), app("qsys", Some("1.5")), app("spotify", Some("1.0"))],
            skipped: vec![],
        };
        let rows = s.rows(&catalog);
        let summary: Vec<(&str, &Can)> = rows.iter().map(|r| (r.id.as_str(), &r.can)).collect();
        assert_eq!(
            summary,
            [
                ("launcher", &Can::LauncherOverSsh),
                ("crestron", &Can::Remove),
                ("qsys", &Can::Update),
                ("spotify", &Can::Remove),
                ("timer", &Can::Install),
                ("zed", &Can::NeedsLauncher("999".into())),
            ]
        );
        assert_eq!(rows[2].installed.as_deref(), Some("1.5"));
        assert_eq!(rows[2].available.as_deref(), Some("2.0"));
        assert!(rows[1].entry.is_none() && rows[2].entry.is_some());
        assert_eq!(s.updates(&catalog), 1);
        assert!(s.has_update(&catalog.apps[1]) && !s.has_update(&catalog.apps[2]));
    }

    #[test]
    fn beta_off_never_offers_a_beta() {
        let s = shelf_with(catalog_both(), false);
        let rows = s.rows(&installed(&[]));
        assert_eq!(
            rows.iter().map(|r| (r.id.as_str(), r.available.as_deref())).collect::<Vec<_>>(),
            [("hello", Some("0.2.0"))]
        );
        assert!(!rows[0].beta);
    }

    #[test]
    fn beta_on_offers_the_newer_of_the_two() {
        let s = shelf_with(catalog_both(), true);
        let rows = s.rows(&installed(&[]));
        let hello = rows.iter().find(|r| r.id == "hello").unwrap();
        assert_eq!((hello.available.as_deref(), hello.beta), (Some("0.2.0.417"), true));
        assert!(rows.iter().any(|r| r.id == "fresh"));
        assert_eq!(rows.len(), 2, "one row per app");
    }

    #[test]
    fn turning_beta_off_never_offers_a_downgrade() {
        let s = shelf_with(catalog_both(), false);
        let catalog = installed(&[("hello", "0.2.0.417")]);
        assert!(!s.has_update(&catalog.apps[0]));
        // Offer::Current, as today, is a row with Remove only.
        assert_eq!(s.rows(&catalog)[0].can, Can::Remove);
    }

    #[test]
    fn an_installed_beta_only_app_with_beta_off_can_be_removed() {
        let s = shelf_with(catalog_both(), false);
        let rows = s.rows(&installed(&[("fresh", "0.1.0.9")]));
        let fresh = rows.iter().find(|r| r.id == "fresh").unwrap();
        assert_eq!((fresh.can.clone(), fresh.available.as_deref(), fresh.beta_only), (Can::Remove, None, true));
        let on = shelf_with(catalog_both(), true);
        let rows = on.rows(&installed(&[("fresh", "0.1.0.9")]));
        assert!(!rows.iter().find(|r| r.id == "fresh").unwrap().beta_only);
    }

    #[test]
    fn update_marks_follow_the_setting() {
        let catalog = installed(&[("hello", "0.2.0")]);
        assert_eq!(shelf_with(catalog_both(), false).updates(&catalog), 0);
        assert_eq!(shelf_with(catalog_both(), true).updates(&catalog), 1);
    }

    #[test]
    fn with_no_catalog_the_installed_apps_can_be_removed() {
        let catalog = Catalog { apps: vec![app("qsys", Some("1"))], skipped: vec![] };
        let rows = Shelf::default().rows(&catalog);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].can.clone(), rows[0].available.clone()), (Can::Remove, None));
    }

    #[test]
    fn fetches_are_due_a_minute_in_then_every_six_hours_and_never_twice_at_once() {
        let mut s = Shelf::default();
        assert!(!s.due(FIRST_FETCH_MS - 1));
        assert!(s.due(FIRST_FETCH_MS));
        assert!(!s.due(FIRST_FETCH_MS + FETCH_EVERY_MS), "one is under way");
        s.report(Report::Catalog(Err("Can't reach the server".into())));
        assert_eq!(s.error.as_deref(), Some("Can't reach the server"));
        assert!(!s.stale(FIRST_FETCH_MS + FRESH_MS - 1));
        assert!(s.stale(FIRST_FETCH_MS + FRESH_MS));
        s.report(Report::Catalog(Ok(Published::default())));
        assert_eq!(s.error, None);
        assert!(!s.due(FIRST_FETCH_MS + FRESH_MS + FETCH_EVERY_MS - 1));
        assert!(s.due(FIRST_FETCH_MS + FRESH_MS + FETCH_EVERY_MS));
    }

    #[test]
    fn a_job_follows_the_workers_reports() {
        let mut s = shelf(vec![entry("timer", "1.0")]);
        let row = s.rows(&Catalog::default()).remove(0);
        s.start(&row, false);
        assert_eq!(s.job.as_ref().map(|j| (j.done, j.total)), Some((0, 10)));
        s.report(Report::Progress { id: "timer".into(), done: 4 });
        s.report(Report::Installing("timer".into()));
        assert_eq!(s.job.as_ref().map(|j| (j.done, j.installing)), Some((4, true)));
        s.report(Report::Done { id: "timer".into(), result: Err("Not enough space on the unit".into()) });
        assert_eq!(s.job, None);
        assert_eq!(s.said, Some(("timer".into(), Err("Not enough space on the unit".into()))));
    }

    #[test]
    fn names_and_summaries_lose_control_characters_and_are_cut() {
        assert_eq!(shown("A\u{1b}[31mB\n", 10), "A [31mB");
        assert_eq!(shown("abcdefghij", 5), "abcd…");
        assert_eq!(shown("abc", 5), "abc");
    }
}

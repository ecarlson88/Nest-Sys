//! Every screen, in the look of the Q-SYS app: a control's name and its
//! page at the top, the control in the middle, the stops as dots below.
//! [`Face`] is all a screen shows; it is drawn again only when that changes
//! or something on it is still moving.

use crate::app::{App, Edit, Stop, View};
use crate::page::{Kind, Page};
use crate::qr::Qr;
use crate::reading::{read, Reading};
use nest_ui::canvas::{mix, Canvas, Weight};
use nest_ui::look::{dots, drum_ends, edge, exit_arc, status, Motion, ACCENT, BG, C, DIM, DIM2, EDIT, FG, RED, TRACK};

const CHANGE_SERVER: &str = "Change server";

/// A control as drawn.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    /// What it is, for the arc and drum that glide.
    key: String,
    page: String,
    kind: Kind,
    r: Reading,
    /// The level now, and where it is on its travel.
    level: Option<(String, f32)>,
    ends: (String, String),
    pressed: bool,
    open: Option<Edit>,
    /// Which of the page's stops this is.
    stop: (usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Screen {
    /// The code to scan, once the phone's page is up.
    Setup(Option<Qr>),
    Status(String, String),
    Waiting {
        code: String,
        space: String,
    },
    List {
        rows: Vec<String>,
        at: usize,
    },
    Control(Box<Shown>),
    /// The stop after a page's last control.
    Pages {
        page: String,
        stop: (usize, usize),
    },
    Volume {
        key: String,
        page: String,
        level: Option<f32>,
        muted: bool,
        mute: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Face {
    screen: Screen,
    message: Option<String>,
    exit: f32,
}

fn volume(app: &App, page: &Page) -> Option<Screen> {
    let (level, mute) = page.volume(app.state())?;
    let Kind::Level(scale) = &page.controls[level].kind else { return None };
    Some(Screen::Volume {
        key: page.id.clone(),
        page: page.title.clone(),
        level: app.level(level).map(|v| scale.fraction(v)),
        muted: mute.is_some_and(|m| read(&page.controls[m], app.state()).on),
        mute: mute.is_some(),
    })
}

fn control(app: &App, page: &Page, i: usize) -> Screen {
    let c = &page.controls[i];
    let shown = page.shown(app.state());
    let r = read(c, app.state());
    let (level, ends) = match &c.kind {
        Kind::Level(s) => (app.level(i).map(|v| (s.text(v), s.fraction(v))), s.ends()),
        Kind::Meter(s) => (r.value.map(|v| (s.text(v), s.fraction(v))), s.ends()),
        _ => (None, Default::default()),
    };
    Screen::Control(Box::new(Shown {
        key: format!("{}.{}", page.id, c.id),
        page: page.title.clone(),
        kind: c.kind.clone(),
        r,
        level,
        ends,
        pressed: app.held() == Some(c.id.as_str()) || (c.kind == Kind::Tap && app.pressing()),
        open: app.open().cloned(),
        stop: (shown.iter().position(|s| *s == i).unwrap_or(0), shown.len() + 1),
    }))
}

fn face(app: &App, setup_url: Option<&str>) -> Face {
    let screen = match app.view() {
        View::Setup => Screen::Setup(setup_url.and_then(Qr::new)),
        View::Connecting => Screen::Status("Connecting…".into(), app.server().unwrap_or("").into()),
        View::Reconnecting => Screen::Status("Reconnecting…".into(), app.server().unwrap_or("").into()),
        View::Waiting { code, space } => Screen::Waiting { code, space },
        View::Problem { title, detail } => Screen::Status(title, detail),
        View::NoPages => {
            Screen::Status("No Nest pages".into(), "Name a page's ID nest_… in OpenAVC's Programmer".into())
        }
        View::List { at } => {
            let rows = app.pages().iter().map(|p| p.title.clone()).chain([CHANGE_SERVER.to_string()]).collect();
            Screen::List { rows, at }
        }
        View::Page { page, stop } => {
            let page = &app.pages()[page];
            let stops = page.shown(app.state()).len() + 1;
            let pages = Screen::Pages { page: page.title.clone(), stop: (stops - 1, stops) };
            match stop {
                Stop::Volume => volume(app, page).unwrap_or(pages),
                Stop::Control(i) => control(app, page, i),
                Stop::Pages => pages,
            }
        }
    };
    Face { screen, message: app.message().map(str::to_string), exit: app.exit_progress() }
}

pub struct Drawer {
    motion: Motion,
    last: Option<Face>,
}

impl Default for Drawer {
    fn default() -> Drawer {
        Drawer::new()
    }
}

impl Drawer {
    pub fn new() -> Drawer {
        Drawer { motion: Motion::new(), last: None }
    }

    /// Whether something drawn last is still on its way.
    pub fn moving(&self) -> bool {
        self.motion.moving
    }

    /// Draws the screen when it differs from the one drawn last: true then.
    /// `setup_url` is the phone's page, while it is up.
    pub fn frame(&mut self, app: &App, setup_url: Option<&str>, canvas: &mut Canvas, now_ms: u64) -> bool {
        let face = face(app, setup_url);
        if !self.motion.moving && self.last.as_ref() == Some(&face) {
            return false;
        }
        self.motion.start(now_ms);
        canvas.clear(BG);
        screen(&face.screen, face.exit > 0.0, canvas, &mut self.motion);
        if let Some(message) = &face.message {
            refusal(message, canvas);
        }
        if face.exit > 0.0 {
            exit_arc(canvas, face.exit, "Keep holding to exit");
        }
        canvas.mask_round();
        self.last = Some(face);
        true
    }
}

fn hint(canvas: &mut Canvas, y: f32, text: &str) {
    canvas.text_centred(C, y, text, 19.0, Weight::Regular, 300.0, DIM);
}

fn header(canvas: &mut Canvas, page: &str, label: &str) {
    canvas.text_centred(C, 80.0, page, 22.0, Weight::Regular, 260.0, DIM);
    canvas.text_centred(C, 128.0, label, 38.0, Weight::Bold, 360.0, FG);
}

/// Why a command did not go through, over the lower part of the screen.
fn refusal(message: &str, canvas: &mut Canvas) {
    canvas.line(100.0, 352.0, 380.0, 352.0, 92.0, mix(BG, RED, 0.3));
    let lines = canvas.fonts.wrap(message, 20.0, Weight::Regular, 300.0, 3);
    let top = 352.0 - 13.0 * (lines.len() as f32 - 1.0);
    for (i, line) in lines.iter().enumerate() {
        canvas.text_centred(C, top + 26.0 * i as f32, line, 20.0, Weight::Regular, 310.0, FG);
    }
}

fn screen(screen: &Screen, leaving: bool, canvas: &mut Canvas, motion: &mut Motion) {
    match screen {
        Screen::Setup(None) => status(canvas, "Set up", "Waiting for the network…"),
        Screen::Setup(Some(qr)) => {
            canvas.text_centred(C, 62.0, "Scan to set up", 28.0, Weight::Bold, 260.0, FG);
            let image = qr.image((250 / (qr.side() + 8)).max(1));
            canvas.image(&image, C, 224.0, image.width() as f32, 1.0);
            if !leaving {
                hint(canvas, 376.0, "with your phone, on the");
                hint(canvas, 402.0, "same network as the Nest");
            }
        }
        Screen::Status(title, detail) => {
            status(canvas, title, detail);
            if !leaving {
                hint(canvas, 400.0, "Hold for more");
            }
        }
        Screen::Waiting { code, space } => {
            canvas.text_centred(C, 92.0, space, 22.0, Weight::Regular, 270.0, DIM);
            canvas.text_centred(C, 142.0, "Approve this panel", 32.0, Weight::Bold, 350.0, FG);
            canvas.text_centred(C, 238.0, code, 76.0, Weight::Light, 400.0, ACCENT);
            hint(canvas, 316.0, "Open the Programmer and");
            hint(canvas, 342.0, "approve this code");
        }
        Screen::List { rows, at } => {
            let pos = motion.slide("pages", rows.len(), *at);
            drum_ends(canvas, rows, pos, mix(BG, ACCENT, 0.22), ACCENT);
            canvas.text_centred(C, 52.0, "Pages", 22.0, Weight::Regular, 200.0, DIM);
            if !leaving {
                hint(canvas, 418.0, "Hold for back · 3 s to exit");
            }
        }
        Screen::Pages { page, stop } => {
            header(canvas, page, "Pages");
            canvas.ring(C, 266.0, 77.0, 6.0, ACCENT);
            // A chevron pointing left.
            canvas.line(C + 10.0, 236.0, C - 18.0, 266.0, 10.0, FG);
            canvas.line(C - 18.0, 266.0, C + 10.0, 296.0, 10.0, FG);
            hint(canvas, 392.0, "Click for all pages");
            dots(stop.0, stop.1, canvas);
        }
        Screen::Volume { key, page, level, muted, mute } => {
            let f = motion.edge(key, level.unwrap_or(0.0));
            edge(canvas, f, if *muted { RED } else { ACCENT }, level.is_some() && !muted);
            canvas.text_centred(C, 150.0, page, 34.0, Weight::Bold, 300.0, FG);
            let text = level.map_or("--".into(), |f| format!("{:.0}%", f * 100.0));
            let rgb = if *muted || level.is_none() { DIM } else { FG };
            canvas.text_centred(C, 246.0, &text, 96.0, Weight::Light, 320.0, rgb);
            if *muted {
                canvas.text_centred(C, 326.0, "Muted", 30.0, Weight::Bold, 200.0, RED);
                hint(canvas, 368.0, "Turn to unmute");
            } else if *mute {
                hint(canvas, 340.0, "Click to mute");
            }
        }
        Screen::Control(s) => one(s, canvas, motion),
    }
}

/// A state's color as drawn on black: one too dark to see is a grey.
fn visible(rgb: u32) -> u32 {
    let most = [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255].into_iter().max().unwrap_or(0);
    if most < 0x40 {
        DIM2
    } else {
        rgb
    }
}

/// Black or white, whichever reads on a color.
fn on_top(rgb: u32) -> u32 {
    let light = (rgb >> 16 & 255) * 3 + (rgb >> 8 & 255) * 6 + (rgb & 255);
    if light > 10 * 150 {
        BG
    } else {
        FG
    }
}

fn one(s: &Shown, canvas: &mut Canvas, motion: &mut Motion) {
    let r = &s.r;
    match &s.kind {
        Kind::Tap | Kind::Held { .. } => {
            header(canvas, &s.page, &r.label);
            let rgb = visible(r.color.unwrap_or(ACCENT));
            let filled = s.pressed || r.on;
            if filled {
                canvas.disc(C, 266.0, 80.0, if s.pressed { mix(rgb, FG, 0.25) } else { rgb });
            } else {
                canvas.ring(C, 266.0, 77.0, 6.0, rgb);
            }
            let held = matches!(s.kind, Kind::Held { .. });
            let word = if held { "Hold" } else { "Press" };
            let text = if filled { on_top(rgb) } else { FG };
            canvas.text_centred(C, 266.0, word, 30.0, Weight::Bold, 140.0, text);
            hint(canvas, 392.0, if held { "On while held" } else { "Click to press" });
        }
        Kind::Nav { .. } => {
            header(canvas, &s.page, &r.label);
            canvas.ring(C, 266.0, 77.0, 6.0, visible(r.color.unwrap_or(ACCENT)));
            // A chevron pointing right.
            canvas.line(C - 10.0, 236.0, C + 18.0, 266.0, 10.0, FG);
            canvas.line(C + 18.0, 266.0, C - 10.0, 296.0, 10.0, FG);
            hint(canvas, 392.0, "Click to open");
        }
        Kind::Toggle => {
            header(canvas, &s.page, &r.label);
            let (x0, x1) = (C - 38.0, C + 38.0);
            let rgb = visible(r.color.unwrap_or(ACCENT));
            canvas.line(x0, 262.0, x1, 262.0, 76.0, if r.on { rgb } else { TRACK });
            canvas.disc(if r.on { x1 } else { x0 }, 262.0, 30.0, if r.on { FG } else { DIM });
            hint(canvas, 360.0, "Click to switch");
        }
        Kind::Level(_) | Kind::Meter(_) => {
            let meter = matches!(s.kind, Kind::Meter(_));
            let open = s.open.is_some();
            let rgb = match (meter, open) {
                (true, _) => FG,
                (_, true) => EDIT,
                _ => ACCENT,
            };
            let f = motion.edge(&s.key, s.level.as_ref().map_or(0.0, |(_, f)| *f));
            edge(canvas, f, rgb, !meter && s.level.is_some());
            canvas.text_centred(C, 108.0, &s.page, 20.0, Weight::Regular, 220.0, DIM);
            canvas.text_centred(C, 150.0, &r.label, 32.0, Weight::Bold, 300.0, FG);
            let text = s.level.as_ref().map_or(r.text.as_str(), |(t, _)| t);
            let color = if s.level.is_none() { DIM } else { [FG, EDIT][usize::from(open)] };
            // A long value is drawn smaller before it is cut short.
            let size = [80.0, 62.0, 46.0, 34.0]
                .into_iter()
                .find(|size| canvas.fonts.width(text, *size, Weight::Light) <= 320.0)
                .unwrap_or(34.0);
            canvas.text_centred(C, 250.0, text, size, Weight::Light, 320.0, color);
            if !meter {
                hint(canvas, 336.0, if open { "Turn to adjust · click when done" } else { "Click to adjust" });
            }
            canvas.text_centred(C - 92.0, 420.0, &s.ends.0, 18.0, Weight::Regular, 90.0, DIM);
            canvas.text_centred(C + 92.0, 420.0, &s.ends.1, 18.0, Weight::Regular, 90.0, DIM);
        }
        Kind::Select | Kind::List { .. } => {
            if let Some(Edit::Choice { at, .. }) = s.open {
                let rows: Vec<String> = r.choices.iter().map(|(label, _)| label.clone()).collect();
                let pos = motion.slide(&s.key, rows.len(), at);
                drum_ends(canvas, &rows, pos, mix(BG, EDIT, 0.22), EDIT);
                canvas.text_centred(C, 52.0, &r.label, 22.0, Weight::Regular, 240.0, DIM);
                canvas.text_centred(C, 430.0, "Click picks · hold cancels", 17.0, Weight::Regular, 260.0, DIM);
                return;
            }
            header(canvas, &s.page, &r.label);
            words(&r.text, 44.0, Weight::Bold, canvas);
            let n = r.choices.len();
            if let Some(at) = r.chosen {
                hint(canvas, 344.0, &format!("{} of {n}", at + 1));
            }
            let read_only = s.kind == Kind::List { read_only: true };
            hint(
                canvas,
                392.0,
                if n == 0 {
                    "Nothing to choose"
                } else if read_only {
                    ""
                } else {
                    "Click to choose"
                },
            );
        }
        Kind::Light => {
            header(canvas, &s.page, &r.label);
            let rgb = visible(r.color.unwrap_or(if r.on { ACCENT } else { DIM2 }));
            if r.on {
                canvas.ring(C, 250.0, 62.0, 10.0, mix(BG, rgb, 0.35));
            }
            canvas.disc(C, 250.0, 48.0, rgb);
            canvas.text_centred(C, 350.0, &r.text, 26.0, Weight::Regular, 300.0, DIM);
        }
        Kind::Label => {
            header(canvas, &s.page, &r.label);
            words(&r.text, 38.0, Weight::Regular, canvas);
        }
    }
    dots(s.stop.0, s.stop.1, canvas);
}

/// Words in the middle, over as many as three lines.
fn words(text: &str, size: f32, weight: Weight, canvas: &mut Canvas) {
    let lines = canvas.fonts.wrap(text, size, weight, 340.0, 3);
    let step = size * 1.2;
    let top = 256.0 - step * (lines.len() as f32 - 1.0) / 2.0;
    for (i, line) in lines.iter().enumerate() {
        canvas.text_centred(C, top + step * i as f32, line, size, weight, 360.0, FG);
    }
}

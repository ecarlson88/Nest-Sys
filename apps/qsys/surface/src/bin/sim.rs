//! The screen against a real Core or Designer's emulation, shown in a
//! browser in place of the unit's display: the mouse wheel or the arrow
//! keys turn the ring, a mouse button or the space bar is the click.
//!
//!     cargo run -p surface --bin sim -- CORE_HOST [--port 1710]
//!         [--user U --password P] [--prefix NEST_] [--listen 127.0.0.1:8480]
//!         [--settings surface-settings.json]
//!
//! Settings chosen on the screen are kept in the --settings file.
//!
//! then open http://127.0.0.1:8480. When the Core goes away (Designer
//! leaving emulation, say), it shows "Connecting…" and tries again every
//! two seconds, discovering the design afresh when it is back.

use std::process::ExitCode;
use std::time::Duration;

use nest_ui::sim::Server;
use surface::runner::{Config, Runner};

struct Args {
    config: Config,
    listen: String,
}

fn parse() -> Result<Args, String> {
    let mut a = Args { config: Config::new("", "surface-settings.json"), listen: "127.0.0.1:8480".into() };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        if a.config.option(&arg, &mut value)? {
            continue;
        }
        match arg.as_str() {
            "--listen" => a.listen = value()?,
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => a.config.host = s.into(),
        }
    }
    Ok(a)
}

fn run(a: Args) -> std::io::Result<()> {
    let mut server = Server::bind(&a.listen)?;
    println!("open http://{}", a.listen);
    let mut runner = Runner::new(a.config);
    loop {
        for input in server.poll() {
            runner.input(input);
        }
        if runner.step() {
            server.show(&runner.canvas);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

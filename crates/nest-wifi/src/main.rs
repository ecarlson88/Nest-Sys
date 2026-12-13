//! nest-wifi: puts a rooted Nest on Wi-Fi from a computer, over the USB
//! root shell unfr0zen sets up (its "USB console", `--usb-shell`), for a
//! unit whose own screens cannot (crates/nest-wifi/README.md).

use nest_wifi::config::Network;
use nest_wifi::unit::Unit;
use nest_wifi::{port, shell, unit};
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
nest-wifi: join a rooted Nest to Wi-Fi over its USB root shell

usage:
  nest-wifi join NAME [--password PASSWORD | --open] [--hidden] [--wait SECONDS] [--restart-connman] [--port PORT]
  nest-wifi status [--port PORT]     what the unit's Wi-Fi is doing, and what it has saved
  nest-wifi scan [--port PORT]       the networks the unit can see
  nest-wifi forget [--port PORT]     remove the network nest-wifi saved
  nest-wifi ports                    the serial ports, the thermostat marked
  nest-wifi script NAME [--password PASSWORD | --open] [--hidden]
                                     print commands to paste into unfr0zen's Serial console instead

Without --password or --open, join asks for the password (NEST_WIFI_PASSWORD
also gives it). The unit must have been set up by unfr0zen with its USB console
(--usb-shell), and unfr0zen's Serial console page must be closed.";

#[derive(Default)]
struct Args {
    command: String,
    name: Option<String>,
    password: Option<String>,
    open: bool,
    hidden: bool,
    wait: u64,
    restart: bool,
    port: Option<String>,
}

fn parse(args: Vec<String>) -> Result<Args, String> {
    let mut a = Args { wait: 60, ..Args::default() };
    let mut it = args.into_iter();
    a.command = it.next().ok_or("no command")?;
    while let Some(arg) = it.next() {
        let mut value = |what: &str| it.next().ok_or(format!("{what} needs a value"));
        match arg.as_str() {
            "--password" => a.password = Some(value("--password")?),
            "--open" => a.open = true,
            "--hidden" => a.hidden = true,
            "--restart-connman" => a.restart = true,
            "--port" => a.port = Some(value("--port")?),
            "--wait" => a.wait = value("--wait")?.parse().map_err(|_| "--wait takes seconds")?,
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if a.name.is_none() => a.name = Some(s.to_string()),
            s => return Err(format!("one network at a time (and {s}?)")),
        }
    }
    if a.open && a.password.is_some() {
        return Err("--open and --password together?".into());
    }
    Ok(a)
}

fn network(a: &Args) -> Result<Network, String> {
    let name = a.name.clone().ok_or("which network? (its name, as phones show it)")?;
    let passphrase = if a.open {
        None
    } else if let Some(p) = a.password.clone().or_else(|| std::env::var("NEST_WIFI_PASSWORD").ok()) {
        Some(p)
    } else {
        Some(
            rpassword::prompt_password(format!("Password for {name}: "))
                .map_err(|e| format!("reading the password: {e}"))?,
        )
    };
    let n = Network { ssid: name.into_bytes(), passphrase, hidden: a.hidden };
    n.check().map_err(|e| e.to_string())?;
    Ok(n)
}

fn connect(a: &Args) -> Result<Unit<Box<dyn serialport::SerialPort>>, String> {
    let name = match &a.port {
        Some(p) => p.clone(),
        None => port::pick(&port::list())?,
    };
    eprintln!("Using {name}");
    let mut unit = Unit { shell: shell::Shell::new(port::open(&name)?), root: String::new() };
    unit.shell
        .wake(Duration::from_secs(5))
        .map_err(|e| format!("{e}\nThe port opened but no shell answered: is this the thermostat's USB console?"))?;
    Ok(unit)
}

fn show_status(s: &unit::Status) {
    match s.address {
        Some(ip) => println!("Wi-Fi:      on, address {ip}"),
        None => println!("Wi-Fi:      no address (link: {})", s.link),
    }
    println!("connman:    {}", if s.connman_running { "running" } else { "NOT running" });
    println!("tools:      {}", if s.tools.is_empty() { "none found".into() } else { s.tools.join(", ") });
    if !s.unfr0zen.is_empty() {
        println!("unfr0zen:   {}", s.unfr0zen);
    }
    println!("nest-wifi's network saved: {}", if s.ours { "yes" } else { "no" });
    if s.nest_networks.is_empty() {
        println!("Nest's saved networks: none");
    } else {
        for (name, secured) in &s.nest_networks {
            println!("Nest's saved network: {name}{}", if *secured { " (with password)" } else { "" });
        }
    }
    println!("storage:\n  {}", s.storage.replace('\n', "\n  "));
}

fn run(args: Vec<String>) -> Result<(), String> {
    let a = parse(args)?;
    match a.command.as_str() {
        "ports" => {
            let found = port::list();
            if found.is_empty() {
                println!("no serial ports");
            }
            for f in found {
                println!("{}{}  {}", if f.unit { "* " } else { "  " }, f.name, f.description);
            }
            println!("(* looks like a thermostat)");
        }
        "script" => print!("{}", unit::script(&network(&a)?)),
        "status" => show_status(&connect(&a)?.status().map_err(|e| e.to_string())?),
        "scan" => {
            let names = connect(&a)?.scan().map_err(|e| e.to_string())?;
            if names.is_empty() {
                println!("no networks found (or no scanner on the unit: try `nest-wifi status`)");
            }
            for n in names {
                println!("{n}");
            }
        }
        "forget" => {
            let had = connect(&a)?.forget().map_err(|e| e.to_string())?;
            println!("{}", if had { "Removed nest-wifi's network." } else { "nest-wifi had saved no network." });
        }
        "join" => {
            let net = network(&a)?;
            let mut unit = connect(&a)?;
            let name = String::from_utf8_lossy(&net.ssid).into_owned();
            eprintln!("Saving {name} on the unit…");
            unit.write(&net)?;
            if a.restart {
                eprintln!("Restarting connman…");
                eprintln!("{}", unit.restart_connman().map_err(|e| e.to_string())?.trim());
            }
            eprintln!("Waiting for an address (up to {} s)…", a.wait);
            let result = unit.join(&net, Duration::from_secs(a.wait), |s| {
                if s > 0 && s % 10 == 0 {
                    eprintln!("  {s} s");
                }
            });
            match result {
                Ok(ip) => {
                    println!("Joined {name}. The thermostat's address: {ip}");
                    println!("Next: ssh root@{ip}  (then crates/launcher/install-unit.sh {ip})");
                }
                Err(e) => {
                    eprintln!("Not joined: {e}.");
                    if let Ok(s) = unit.status() {
                        show_status(&s);
                    }
                    return Err("check the name and password (`nest-wifi scan` lists what the unit sees), then \
                                run join again with --restart-connman, or reboot the unit (`reboot` in its USB \
                                console): the network stays saved"
                        .into());
                }
            }
        }
        other => return Err(format!("unknown command {other}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!("{USAGE}");
        return ExitCode::from(2);
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("nest-wifi: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn reads_options() {
        let a = parse(args("join Home --password secret12 --hidden --wait 90 --port COM4")).unwrap();
        assert_eq!(
            (a.name.as_deref(), a.password.as_deref(), a.hidden, a.wait),
            (Some("Home"), Some("secret12"), true, 90)
        );
        assert_eq!(a.port.as_deref(), Some("COM4"));
        assert!(parse(args("join Home --open --password x")).is_err());
        assert!(parse(args("join A B")).is_err());
        assert!(parse(args("join A --wait soon")).is_err());
        assert!(parse(args("join A --bogus")).is_err());
    }
}

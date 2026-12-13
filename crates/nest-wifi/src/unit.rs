//! What nest-wifi does on the unit, as shell commands over `Shell`.
//! Nothing here reads a password back from the unit: Nest's file is shown
//! with its passphrases masked on the unit before it is sent.

use crate::config::{self, Network};
use crate::shell::{self, Error, Output, Shell};
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const QUICK: Duration = Duration::from_secs(10);
const SCAN: Duration = Duration::from_secs(30);

/// Turns the Wi-Fi radio on in connman (a unit that was never set up may
/// have it off), by whichever of connman's tools the unit has.
const POWER_ON: &str = "connmanctl enable wifi 2>/dev/null || dbus-send --system --print-reply --dest=net.connman /net/connman/technology/wifi net.connman.Technology.SetProperty string:Powered variant:boolean:true >/dev/null 2>&1 || true";
/// Asks connman to look for networks now.
const SCAN_NOW: &str = "connmanctl scan wifi 2>/dev/null || dbus-send --system --print-reply --dest=net.connman /net/connman/technology/wifi net.connman.Technology.Scan >/dev/null 2>&1 || true";
/// The unit's Wi-Fi address, by whichever tool it has.
const ADDRESS: &str = "ip -4 -o addr show dev wlan0 2>/dev/null || ifconfig wlan0 2>/dev/null";

pub struct Unit<L: Read + Write> {
    pub shell: Shell<L>,
    /// Prefixed to every path on the unit: empty, but for the tests.
    pub root: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub address: Option<Ipv4Addr>,
    pub link: String,
    pub tools: Vec<String>,
    /// connman's storage folder, resolved, and what holds it.
    pub storage: String,
    pub nest_networks: Vec<(String, bool)>,
    pub ours: bool,
    pub connman_running: bool,
    pub unfr0zen: String,
}

/// The first usable IPv4 address in `ip -o addr` or `ifconfig` output: not
/// loopback, and not 169.254 (what a unit gives itself when DHCP fails).
pub fn parse_address(text: &str) -> Option<Ipv4Addr> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).find_map(|w| {
        if w[0] != "inet" {
            return None;
        }
        let candidate = w[1].strip_prefix("addr:").unwrap_or(w[1]);
        let ip: Ipv4Addr = candidate.split('/').next()?.parse().ok()?;
        (!ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()).then_some(ip)
    })
}

/// Network names from whichever scanner answered.
pub fn parse_scan(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let name = if let Some(rest) = t.strip_prefix("SSID:") {
            // iw
            Some(rest.trim().to_string())
        } else if let Some(rest) = t.strip_prefix("ESSID:") {
            // iwlist
            Some(rest.trim().trim_matches('"').to_string())
        } else {
            // connmanctl services: a 4-column flags field ("*AO "), the name.
            line.find(" wifi_").map(|at| line[..at].get(4..).unwrap_or("").trim().to_string())
        };
        if let Some(n) = name.filter(|n| !n.is_empty() && !n.starts_with("\\x00")) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

impl<L: Read + Write> Unit<L> {
    fn dir(&self) -> String {
        format!("{}{}", self.root, config::DIR)
    }

    fn run(&mut self, command: &str, timeout: Duration) -> Result<Output, Error> {
        self.shell.run(command, timeout)
    }

    pub fn address(&mut self) -> Result<Option<Ipv4Addr>, Error> {
        Ok(parse_address(&self.run(ADDRESS, QUICK)?.text))
    }

    pub fn status(&mut self) -> Result<Status, Error> {
        let dir = self.dir();
        let address = self.address()?;
        let link = self.run("cat /sys/class/net/wlan0/operstate 2>/dev/null || echo 'no wlan0'", QUICK)?.text;
        let tools = self
            .run(
                "for t in connmanctl dbus-send iw iwlist wpa_cli ip ifconfig; do command -v $t >/dev/null 2>&1 && echo $t; done",
                QUICK,
            )?
            .text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        let storage = self
            .run(
                &format!("readlink -f '{dir}' 2>/dev/null; mount 2>/dev/null | grep -e ' /var' -e connman -e ' / ' | head -4"),
                QUICK,
            )?
            .text;
        // Passphrases are masked on the unit: they never cross the cable.
        let nest = self.run(
            &format!(
                "sed 's/^\\([[:space:]]*Passphrase[[:space:]]*=\\).*/\\1 ***/' '{dir}/{}' 2>/dev/null",
                config::NEST_FILE
            ),
            QUICK,
        )?;
        let ours = self.run(&format!("test -f '{dir}/{}'", config::FILE), QUICK)?.ok();
        let connman_running = self.run("pidof connmand >/dev/null", QUICK)?.ok();
        let unfr0zen = self.run("cat /etc/unfr0zen/version 2>/dev/null", QUICK)?.text.trim().to_string();
        Ok(Status {
            address,
            link: link.trim().to_string(),
            tools,
            storage: storage.trim().to_string(),
            nest_networks: config::networks(&nest.text),
            ours,
            connman_running,
            unfr0zen,
        })
    }

    /// The networks the unit can see, by whichever scanner it has.
    pub fn scan(&mut self) -> Result<Vec<String>, Error> {
        self.run(POWER_ON, QUICK)?;
        let tries = [
            "command -v connmanctl >/dev/null && connmanctl scan wifi >/dev/null 2>&1; command -v connmanctl >/dev/null && connmanctl services",
            "iw dev wlan0 scan 2>/dev/null | grep 'SSID:'",
            "iwlist wlan0 scan 2>/dev/null | grep 'ESSID:'",
        ];
        for t in tries {
            let out = self.run(t, SCAN)?;
            let names = parse_scan(&out.text);
            if !names.is_empty() {
                return Ok(names);
            }
        }
        Ok(Vec::new())
    }

    /// Writes our file (whole, then renamed into place) and checks it.
    pub fn write(&mut self, network: &Network) -> Result<(), String> {
        let dir = self.dir();
        let text = network.file();
        let temp = format!("{dir}/{}", config::TEMP);
        let fail = |what: &str, o: Output| format!("{what} failed on the unit: {}", o.text.trim());
        let o = self.run(&format!("mkdir -p '{dir}' && rm -f '{temp}'"), QUICK).map_err(|e| e.to_string())?;
        if !o.ok() {
            return Err(fail("making connman's folder", o));
        }
        for line in shell::write_file_lines(text.as_bytes(), &temp) {
            let o = self.run(&line, QUICK).map_err(|e| e.to_string())?;
            if !o.ok() {
                return Err(fail("writing the file", o));
            }
        }
        let o = self.run(&format!("wc -c < '{temp}'"), QUICK).map_err(|e| e.to_string())?;
        if o.text.trim().parse::<usize>().ok() != Some(text.len()) {
            let _ = self.run(&format!("rm -f '{temp}'"), QUICK);
            return Err(format!(
                "the file did not arrive whole ({} of {} bytes); nothing changed",
                o.text.trim(),
                text.len()
            ));
        }
        let o = self
            .run(&format!("chmod 600 '{temp}' && mv -f '{temp}' '{dir}/{}' && sync", config::FILE), QUICK)
            .map_err(|e| e.to_string())?;
        if !o.ok() {
            return Err(fail("putting the file in place", o));
        }
        Ok(())
    }

    /// Writes the file, turns the radio on, and waits up to `wait` for an
    /// address. `progress` is told each second waited.
    pub fn join(
        &mut self,
        network: &Network,
        wait: Duration,
        mut progress: impl FnMut(u64),
    ) -> Result<Ipv4Addr, String> {
        network.check().map_err(|e| e.to_string())?;
        self.write(network)?;
        self.run(POWER_ON, QUICK).map_err(|e| e.to_string())?;
        self.run(SCAN_NOW, SCAN).map_err(|e| e.to_string())?;
        let start = Instant::now();
        loop {
            if let Some(ip) = self.address().map_err(|e| e.to_string())? {
                return Ok(ip);
            }
            if start.elapsed() >= wait {
                return Err(format!("no address after {} s", wait.as_secs()));
            }
            progress(start.elapsed().as_secs());
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// Restarts connman by its init script, for a connman that does not
    /// notice a new file by itself.
    pub fn restart_connman(&mut self) -> Result<String, Error> {
        let o = self.run(
            "s=$(ls /etc/init.d 2>/dev/null | grep -i connman | head -1); if [ -n \"$s\" ]; then /etc/init.d/$s restart; else echo 'no connman init script'; exit 1; fi",
            Duration::from_secs(40),
        )?;
        Ok(o.text)
    }

    pub fn forget(&mut self) -> Result<bool, Error> {
        let dir = self.dir();
        let had = self.run(&format!("test -f '{dir}/{}'", config::FILE), QUICK)?.ok();
        self.run(&format!("rm -f '{dir}/{}' '{dir}/{}'; sync", config::FILE, config::TEMP), QUICK)?;
        Ok(had)
    }
}

/// The same as `join`, as lines to paste into a root shell by hand
/// (unfr0zen's Serial console page): no tool needed on the computer.
pub fn script(network: &Network) -> String {
    let dir = config::DIR;
    let temp = format!("{dir}/{}", config::TEMP);
    let mut lines = vec![format!("mkdir -p '{dir}'")];
    lines.extend(shell::write_file_lines(network.file().as_bytes(), &temp));
    lines.push(format!("chmod 600 '{temp}' && mv -f '{temp}' '{dir}/{}' && sync", config::FILE));
    lines.push(POWER_ON.to_string());
    lines.push(SCAN_NOW.to_string());
    lines.push(format!("sleep 20; {ADDRESS}"));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_from_ip_and_ifconfig() {
        let ip = "3: wlan0    inet 192.168.1.37/24 brd 192.168.1.255 scope global wlan0\\       valid_lft forever";
        assert_eq!(parse_address(ip), Some(Ipv4Addr::new(192, 168, 1, 37)));
        let busybox = "wlan0     Link encap:Ethernet  HWaddr 64:16:66:00:00:01\n          inet addr:10.0.0.9  Bcast:10.0.0.255  Mask:255.255.255.0";
        assert_eq!(parse_address(busybox), Some(Ipv4Addr::new(10, 0, 0, 9)));
        let newer = "wlan0: flags=4163<UP>  mtu 1500\n        inet 172.16.4.2  netmask 255.255.0.0";
        assert_eq!(parse_address(newer), Some(Ipv4Addr::new(172, 16, 4, 2)));
        assert_eq!(parse_address("inet 169.254.3.3/16"), None, "no DHCP");
        assert_eq!(parse_address("wlan0: <NO-CARRIER> mtu 1500"), None);
        assert_eq!(parse_address(""), None);
    }

    #[test]
    fn names_from_each_scanner() {
        let connmanctl = "*AO Home Network        wifi_641666000001_486f6d65_managed_psk\n    Cafe Free            wifi_641666000001_43616665_managed_none\n                         wifi_641666000001_hidden_managed_psk";
        assert_eq!(parse_scan(connmanctl), ["Home Network", "Cafe Free"]);
        let iw = "\tSSID: Home\n\tSSID: \n\tSSID: Neighbour 5G\n\tSSID: Home";
        assert_eq!(parse_scan(iw), ["Home", "Neighbour 5G"]);
        assert_eq!(parse_scan("    ESSID:\"Upstairs\"\n    ESSID:\"\""), ["Upstairs"]);
    }

    #[test]
    fn the_script_has_no_password_in_clear() {
        let n = Network { ssid: b"Home".to_vec(), passphrase: Some("hunter2hunter2".into()), hidden: false };
        let s = script(&n);
        assert!(!s.contains("hunter2"));
        assert!(s.contains("/var/lib/connman/nestsys-wifi.config"));
    }
}

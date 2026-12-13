//! The unit's USB serial port: the root shell unfr0zen's `--usb-shell`
//! (the app's "USB console") puts on the application's USB gadget.

use serialport::{SerialPort, SerialPortType};
use std::time::Duration;

/// USB vendors of the unit's gadget: Linux's own gadget ID (Netchip,
/// `g_acm_ms`) and Nest's (unfr0zen's udev rules list both).
pub const VENDORS: [u16; 2] = [0x0525, 0x2464];
pub const BAUD: u32 = 115_200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub description: String,
    pub unit: bool,
}

pub fn list() -> Vec<Found> {
    let ports = serialport::available_ports().unwrap_or_default();
    let mut found: Vec<Found> = ports
        .into_iter()
        .map(|p| {
            let (unit, description) = match &p.port_type {
                SerialPortType::UsbPort(u) => (
                    VENDORS.contains(&u.vid),
                    format!(
                        "USB {:04x}:{:04x} {}",
                        u.vid,
                        u.pid,
                        u.product.clone().or(u.manufacturer.clone()).unwrap_or_default()
                    ),
                ),
                SerialPortType::BluetoothPort => (false, "Bluetooth".into()),
                SerialPortType::PciPort => (false, "PCI".into()),
                SerialPortType::Unknown => (false, String::new()),
            };
            Found { name: p.port_name, description: description.trim().to_string(), unit }
        })
        .collect();
    // macOS lists each port as /dev/tty.* and /dev/cu.*: cu is the one to open.
    let cu: Vec<String> = found.iter().filter(|f| f.name.starts_with("/dev/cu.")).map(|f| f.name.clone()).collect();
    found.retain(|f| !f.name.starts_with("/dev/tty.") || !cu.contains(&f.name.replacen("/dev/tty.", "/dev/cu.", 1)));
    found
}

/// The one port that looks like the unit, if there is exactly one.
pub fn pick(found: &[Found]) -> Result<String, String> {
    let units: Vec<&Found> = found.iter().filter(|f| f.unit).collect();
    match units.as_slice() {
        [one] => Ok(one.name.clone()),
        [] => Err("no thermostat on USB. Is the cable a data cable, and was the unit set up with unfr0zen's \
             USB console (--usb-shell)? Is unfr0zen's Serial console page closed? \
             `nest-wifi ports` lists every serial port; give one with --port."
            .into()),
        _ => Err("more than one thermostat on USB: give one with --port (see `nest-wifi ports`)".into()),
    }
}

pub fn open(name: &str) -> Result<Box<dyn SerialPort>, String> {
    serialport::new(name, BAUD).timeout(Duration::from_millis(100)).open().map_err(|e| {
        format!("can't open {name}: {e} (is another program, such as unfr0zen's Serial console, using it?)")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, unit: bool) -> Found {
        Found { name: name.into(), description: String::new(), unit }
    }

    #[test]
    fn picks_the_only_unit() {
        assert_eq!(pick(&[port("COM3", false), port("COM7", true)]), Ok("COM7".into()));
        assert!(pick(&[port("COM3", false)]).is_err());
        assert!(pick(&[port("a", true), port("b", true)]).is_err());
    }
}

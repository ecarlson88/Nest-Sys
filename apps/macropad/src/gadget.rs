//! Swaps the unit's stock `g_acm_ms` gadget for the macropad's, through
//! configfs, as tools/gadget.sh does by hand (DESIGN.md, "The gadget"). Once
//! `g_acm_ms` is unloaded nothing can be undone: taking the ACM function
//! away hangs the unit, so the way back is a restart.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const CONFIGFS: &str = "/sys/kernel/config";
pub const GADGET: &str = "/sys/kernel/config/usb_gadget/nest";
pub const UDC: &str = "ci_hdrc.0";
pub const HIDG: &str = "/dev/hidg0";
const STOCK: &str = "/sys/module/g_acm_ms/parameters";

pub fn lun() -> PathBuf {
    Path::new(GADGET).join("functions/mass_storage.usb0/lun.0/file")
}

pub fn udc_state() -> PathBuf {
    Path::new("/sys/class/udc").join(UDC).join("state")
}

/// Why the gadget is not up. `broken`: after `g_acm_ms` was unloaded, so
/// the unit has no USB of its own until it restarts.
#[derive(Debug)]
pub struct Failed {
    pub what: String,
    pub broken: bool,
}

impl Failed {
    pub fn message(&self) -> String {
        if self.broken {
            format!("{}. Restart the Nest to get its own USB back.", self.what)
        } else {
            self.what.clone()
        }
    }
}

fn fail(what: impl Into<String>) -> Failed {
    Failed { what: what.into(), broken: false }
}

fn broken(what: impl Into<String>) -> Failed {
    Failed { what: what.into(), broken: true }
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    match Command::new(program).args(args).output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn loaded(module: &str) -> bool {
    std::fs::read_to_string("/proc/modules").is_ok_and(|m| m.lines().any(|l| l.split(' ').next() == Some(module)))
}

/// The stock gadget's identity, as `usb-gadget` gave it to `g_acm_ms`.
fn stock(name: &str) -> Result<String, Failed> {
    std::fs::read_to_string(Path::new(STOCK).join(name))
        .map(|s| s.trim().to_owned())
        .map_err(|e| fail(format!("Could not read the Nest's USB identity ({name}: {e})")))
}

fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// Sets the macropad's gadget up with `image` as its drive, unless it is up
/// already (the app started again since the boot). `module` is
/// usb_f_hid.ko.
pub fn set_up(module: &Path, image: &Path) -> Result<(), Failed> {
    let g = Path::new(GADGET);
    if g.is_dir() {
        return Ok(());
    }
    if !module.is_file() {
        return Err(fail(format!("{} is missing", module.display())));
    }
    let id = |name| stock(name);
    let (vendor, product, device) = (id("idVendor")?, id("idProduct")?, id("bcdDevice")?);
    let (maker, name, serial) = (id("iManufacturer")?, id("iProduct")?, id("iSerialNumber")?);
    let (Some(vendor), Some(product), Some(device)) = (number(&vendor), number(&product), number(&device)) else {
        return Err(fail("The Nest's USB identity is not numbers"));
    };
    let mounted = std::fs::read_to_string("/proc/mounts").is_ok_and(|m| m.contains(&format!(" {CONFIGFS} configfs")));
    if !mounted {
        run("mount", &["-t", "configfs", "none", CONFIGFS])
            .map_err(|e| fail(format!("Could not mount configfs: {e}")))?;
    }
    if !loaded("usb_f_hid") {
        let ko = module.to_string_lossy();
        run("insmod", &[&ko]).map_err(|e| fail(format!("The HID module would not load: {e}")))?;
    }
    run("rmmod", &["g_acm_ms"]).map_err(|e| fail(format!("Could not stop the Nest's own USB: {e}")))?;
    eprintln!("macropad: g_acm_ms unloaded");

    let dir =
        |p: &Path| std::fs::create_dir(p).map_err(|e| broken(format!("USB setup failed at {} ({e})", p.display())));
    // One configfs attribute, in one write: configfs takes each write as
    // the whole value.
    let put = |p: PathBuf, value: &[u8]| {
        std::fs::write(&p, value).map_err(|e| broken(format!("USB setup failed at {} ({e})", p.display())))
    };
    let text = |s: &str| format!("{s}\n").into_bytes();
    dir(g)?;
    put(g.join("idVendor"), &text(&format!("{vendor:#06x}")))?;
    put(g.join("idProduct"), &text(&format!("{product:#06x}")))?;
    // One higher, so Windows reads the new interfaces instead of its cache.
    put(g.join("bcdDevice"), &text(&format!("{:#06x}", device + 1)))?;
    put(g.join("bcdUSB"), &text("0x0200"))?;
    // As g_acm_ms: a composite device with interface associations.
    put(g.join("bDeviceClass"), &text("0xEF"))?;
    put(g.join("bDeviceSubClass"), &text("2"))?;
    put(g.join("bDeviceProtocol"), &text("1"))?;
    let strings = g.join("strings/0x409");
    dir(&strings)?;
    put(strings.join("manufacturer"), &text(&maker))?;
    put(strings.join("product"), &text(&name))?;
    put(strings.join("serialnumber"), &text(&serial))?;
    let c = g.join("configs/c.1");
    dir(&c)?;
    dir(&c.join("strings/0x409"))?;
    put(c.join("strings/0x409/configuration"), &text("Macropad"))?;
    put(c.join("bmAttributes"), &text("0xC0"))?;
    put(c.join("MaxPower"), &text("500"))?;

    // The shell's port first, so its interfaces stay 0 and 1 as before.
    let functions = g.join("functions");
    dir(&functions.join("acm.usb0"))?;
    let hid = functions.join("hid.usb0");
    dir(&hid)?;
    put(hid.join("protocol"), &text("0"))?;
    put(hid.join("subclass"), &text("0"))?;
    put(hid.join("report_length"), &text(&crate::report::LENGTH.to_string()))?;
    put(hid.join("report_desc"), &crate::report::DESCRIPTOR)?;
    let storage = functions.join("mass_storage.usb0");
    dir(&storage)?;
    put(storage.join("lun.0/removable"), &text("1"))?;
    put(storage.join("lun.0/ro"), &text("0"))?;
    put(storage.join("lun.0/cdrom"), &text("0"))?;
    put(storage.join("lun.0/file"), &text(&image.to_string_lossy()))?;
    for f in ["acm.usb0", "hid.usb0", "mass_storage.usb0"] {
        link(&functions.join(f), &c.join(f)).map_err(|e| broken(format!("USB setup failed linking {f} ({e})")))?;
    }
    eprintln!("macropad: USB: macropad gadget set up");
    put(g.join("UDC"), &text(UDC))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_numbers_read_as_the_kernel_shows_them() {
        assert_eq!(number("0x2464"), Some(0x2464));
        assert_eq!(number("9316"), Some(9316));
        assert_eq!(number("Nest"), None);
        assert_eq!(format!("{:#06x}", 0x30), "0x0030");
    }

    #[test]
    fn a_failure_after_the_stock_gadget_went_says_to_restart() {
        assert_eq!(fail("x").message(), "x");
        assert!(broken("x").message().contains("Restart the Nest"));
    }
}

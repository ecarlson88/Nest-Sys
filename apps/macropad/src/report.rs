//! The HID report descriptor the gadget gives the computer, and the reports
//! written to `/dev/hidg0` (DESIGN.md, "Report descriptor").

/// Keyboard (report 1): modifiers, a reserved byte, six keys. Consumer
/// control (report 2): one 16-bit usage. Radial controller (report 3): a
/// button and a relative 15-bit dial in tenths of a degree, as Microsoft
/// documents the Surface Dial's. 128 bytes, the same as tools/gadget.sh's.
pub const DESCRIPTOR: [u8; 128] = [
    // Keyboard.
    0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x01, //
    0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, //
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01, //
    0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, //
    0xc0, //
    // Consumer control.
    0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x02, //
    0x15, 0x00, 0x26, 0xff, 0x03, 0x19, 0x00, 0x2a, 0xff, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, //
    0xc0, //
    // System multi-axis controller: a puck with a button and a dial.
    0x05, 0x01, 0x09, 0x0e, 0xa1, 0x01, 0x85, 0x03, //
    0x05, 0x0d, 0x09, 0x21, 0xa1, 0x00, //
    0x05, 0x09, 0x09, 0x01, 0x95, 0x01, 0x75, 0x01, 0x15, 0x00, 0x25, 0x01, 0x81, 0x02, //
    0x05, 0x01, 0x09, 0x37, 0x95, 0x01, 0x75, 0x0f, 0x55, 0x0f, 0x65, 0x14, //
    0x36, 0xf0, 0xf1, 0x46, 0x10, 0x0e, 0x16, 0xf0, 0xf1, 0x26, 0x10, 0x0e, 0x81, 0x06, //
    0xc0, 0xc0,
];

pub const KEYBOARD: u8 = 1;
pub const CONSUMER: u8 = 2;
pub const DIAL: u8 = 3;

/// The longest report with its ID, the keyboard's: the gadget's
/// `report_length`.
pub const LENGTH: usize = 9;

/// The highest key usage the descriptor allows (Application, the menu key).
pub const MAX_KEY: u8 = 0x65;

/// The dial's furthest turn in one report, either way, in tenths of a degree.
pub const DIAL_MAX: i32 = 3600;

pub fn keyboard(modifiers: u8, key: u8) -> Vec<u8> {
    vec![KEYBOARD, modifiers, 0, key, 0, 0, 0, 0, 0]
}

pub fn consumer(usage: u16) -> Vec<u8> {
    let [lo, hi] = usage.to_le_bytes();
    vec![CONSUMER, lo, hi]
}

/// The wheel: its button, and how far it turned (tenths of a degree,
/// clockwise positive), held to what one report can say.
pub fn dial(button: bool, tenths: i32) -> Vec<u8> {
    let turn = tenths.clamp(-DIAL_MAX, DIAL_MAX) as i16 as u16 & 0x7fff;
    let [lo, hi] = (u16::from(button) | turn << 1).to_le_bytes();
    vec![DIAL, lo, hi]
}

/// Nothing pressed, on each of the three: sent on leaving, and after
/// reports were dropped.
pub fn release_all() -> [Vec<u8>; 3] {
    [keyboard(0, 0), consumer(0), dial(false, 0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The descriptor's main items, walked as a host reads them: each
    /// report ID with its size in bits.
    fn reports() -> Vec<(u8, u32)> {
        let (mut out, mut id, mut size, mut count, mut bits) = (Vec::new(), 0u8, 0u32, 0u32, 0u32);
        let mut i = 0;
        while i < DESCRIPTOR.len() {
            let prefix = DESCRIPTOR[i];
            let len = [0, 1, 2, 4][(prefix & 3) as usize];
            let data = DESCRIPTOR[i + 1..i + 1 + len].iter().rev().fold(0u32, |a, b| a << 8 | u32::from(*b));
            match prefix & 0xfc {
                0x84 => {
                    if id != 0 {
                        out.push((id, bits));
                    }
                    (id, bits) = (data as u8, 0);
                }
                0x74 => size = data,
                0x94 => count = data,
                0x80 => bits += size * count,
                _ => {}
            }
            i += 1 + len;
        }
        out.push((id, bits));
        out
    }

    #[test]
    fn the_descriptor_is_128_bytes_of_three_reports() {
        assert_eq!(DESCRIPTOR.len(), 128);
        assert_eq!(reports(), [(KEYBOARD, 64), (CONSUMER, 16), (DIAL, 16)]);
    }

    #[test]
    fn collections_open_and_close_in_pairs() {
        let opens = DESCRIPTOR.windows(2).filter(|w| w[0] == 0xa1).count();
        let closes = DESCRIPTOR.iter().filter(|&&b| b == 0xc0).count();
        assert_eq!((opens, closes), (4, 4));
    }

    #[test]
    fn reports_are_as_long_as_the_descriptor_says() {
        for (id, bits) in reports() {
            let report = match id {
                KEYBOARD => keyboard(0, 0),
                CONSUMER => consumer(0),
                _ => dial(false, 0),
            };
            assert_eq!(report.len() as u32, 1 + bits / 8, "report {id}");
        }
        assert_eq!(keyboard(0, 0).len(), LENGTH);
    }

    #[test]
    fn the_dial_packs_its_button_and_turn() {
        assert_eq!(dial(true, 0), [DIAL, 1, 0]);
        assert_eq!(dial(false, 60), [DIAL, 120, 0]);
        // -60 in 15 bits is 0x7fc4, shifted up one.
        assert_eq!(dial(false, -60), [DIAL, 0x88, 0xff]);
        assert_eq!(dial(false, 99_999), dial(false, DIAL_MAX));
    }

    #[test]
    fn consumer_usages_are_little_endian() {
        assert_eq!(consumer(0xe9), [CONSUMER, 0xe9, 0]);
        assert_eq!(consumer(0x0223), [CONSUMER, 0x23, 0x02]);
    }
}

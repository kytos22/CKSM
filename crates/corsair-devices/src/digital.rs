use super::{Error, Identity, KNOWN_FIRMWARE, KeyboardId, PID, Region, VID};
use corsair_hid::{Caps, InputReports, Interface, KeyboardInput};
use std::collections::BTreeSet;

const PAYLOAD_BYTES: usize = 64;
const CAPS: Caps = Caps {
    vid: VID,
    pid: PID,
    usage_page: 0xff42,
    usage: 2,
    input_bytes: (PAYLOAD_BYTES + 1) as u16,
    output_bytes: 0,
    feature_bytes: 0,
};
const CONSUMER_CAPS: Caps = Caps {
    vid: VID,
    pid: PID,
    usage_page: 0x0c,
    usage: 1,
    input_bytes: 3,
    output_bytes: 0,
    feature_bytes: 0,
};

fn input_interfaces(
    identity: &Identity,
    key: Option<&KeyboardId>,
) -> Result<Vec<Interface>, Error> {
    let mut interfaces = corsair_hid::enumerate(identity.vid, identity.pid)?;
    if let Some(key) = key {
        interfaces.retain(|interface| key.matches(interface));
    }
    Ok(interfaces)
}

pub struct DigitalKeys(InputReports);

impl DigitalKeys {
    pub fn connect(identity: &Identity) -> Result<Self, Error> {
        Self::connect_scoped(identity, None)
    }

    pub fn connect_for(identity: &Identity, key: &KeyboardId) -> Result<Self, Error> {
        Self::connect_scoped(identity, Some(key))
    }

    fn connect_scoped(identity: &Identity, key: Option<&KeyboardId>) -> Result<Self, Error> {
        if identity.firmware != KNOWN_FIRMWARE {
            return Err(Error::Firmware(identity.firmware));
        }
        if identity.region != Region::Iso {
            return Err(Error::DigitalRegion(identity.region));
        }
        let interfaces = input_interfaces(identity, key)?;
        let mut candidates = interfaces.iter().filter(|interface| {
            interface.interface_number == Some(2)
                && interface.usage_page == CAPS.usage_page
                && interface.usage == CAPS.usage
        });
        let candidate = candidates.next().ok_or(Error::DigitalCollection)?;
        if candidates.next().is_some() || corsair_hid::inspect(candidate)? != CAPS {
            return Err(Error::DigitalCollection);
        }
        Ok(Self(InputReports::open(candidate)?))
    }

    /// Deliver every update in order so a quick press and release can be displayed.
    pub fn drain(&self, mut update: impl FnMut(Vec<u16>)) -> Result<(), Error> {
        let mut report = [0; PAYLOAD_BYTES + 1];
        for _ in 0..32 {
            let bytes = self.0.read_pending(&mut report)?;
            if bytes == 0 {
                break;
            }
            if let Some(state) = decode(&report[..bytes])? {
                update(state);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ConsumerControl {
    Media,
    Dial,
}

pub struct ConsumerControls {
    input: InputReports,
    previous_usage: u16,
}

impl ConsumerControls {
    pub fn connect(identity: &Identity) -> Result<Self, Error> {
        Self::connect_scoped(identity, None)
    }

    pub fn connect_for(identity: &Identity, key: &KeyboardId) -> Result<Self, Error> {
        Self::connect_scoped(identity, Some(key))
    }

    fn connect_scoped(identity: &Identity, key: Option<&KeyboardId>) -> Result<Self, Error> {
        let interfaces = input_interfaces(identity, key)?;
        let mut candidates = interfaces.iter().filter(|item| {
            item.interface_number == Some(0)
                && item.usage_page == CONSUMER_CAPS.usage_page
                && item.usage == CONSUMER_CAPS.usage
        });
        let candidate = candidates.next().ok_or(Error::ConsumerCollection)?;
        if candidates.next().is_some() || corsair_hid::inspect(candidate)? != CONSUMER_CAPS {
            return Err(Error::ConsumerCollection);
        }
        Ok(Self {
            input: InputReports::open(candidate)?,
            previous_usage: 0,
        })
    }

    pub fn drain(&mut self, mut notify: impl FnMut(ConsumerControl)) -> Result<(), Error> {
        let mut report = [0; 3];
        for _ in 0..32 {
            let bytes = self.input.read_pending(&mut report)?;
            if bytes == 0 {
                break;
            }
            if let Some(control) = consumer_event(&mut self.previous_usage, &report[..bytes]) {
                notify(control);
            }
        }
        Ok(())
    }
}

fn consumer_event(previous_usage: &mut u16, report: &[u8]) -> Option<ConsumerControl> {
    let &[2, low, high] = report else {
        return None;
    };
    let usage = u16::from_le_bytes([low, high]);
    if std::mem::replace(previous_usage, usage) == usage {
        return None;
    }
    match usage {
        0xcd => Some(ConsumerControl::Media),
        0xe2 | 0xe9 | 0xea => Some(ConsumerControl::Dial),
        _ => None,
    }
}

pub struct StandardKeys {
    input: KeyboardInput,
    pressed: BTreeSet<u16>,
}

impl StandardKeys {
    pub fn connect(identity: &Identity) -> Result<Self, Error> {
        Self::connect_scoped(identity, None)
    }

    pub fn connect_for(identity: &Identity, key: &KeyboardId) -> Result<Self, Error> {
        Self::connect_scoped(identity, Some(key))
    }

    fn connect_scoped(identity: &Identity, key: Option<&KeyboardId>) -> Result<Self, Error> {
        if identity.region != Region::Iso {
            return Err(Error::DigitalRegion(identity.region));
        }
        let interfaces: Vec<_> = input_interfaces(identity, key)?
            .into_iter()
            .filter(|item| {
                item.interface_number == Some(0) && item.usage_page == 1 && item.usage == 6
            })
            .collect();
        Ok(Self {
            input: KeyboardInput::open(&interfaces)?,
            pressed: BTreeSet::new(),
        })
    }

    pub fn drain(&mut self, mut update: impl FnMut(Vec<u16>)) {
        for key in self.input.sample() {
            let Some(usage) = usage_for_scan(key.code) else {
                continue;
            };
            let changed = if key.down {
                self.pressed.insert(usage)
            } else {
                self.pressed.remove(&usage)
            };
            if changed {
                update(self.pressed.iter().copied().collect());
            }
        }
    }
}

fn usage_for_scan(code: u16) -> Option<u16> {
    // Windows delivers Set 1 make codes. Map positions to USB usages so the
    // monitor follows the physical layout even if Windows uses another language.
    const SET1: [u8; 89] = [
        0, 0x29, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2a,
        0x2b, 0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13, 0x2f, 0x30, 0x28, 0xe0,
        0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34, 0x35, 0xe1, 0x32, 0x1d,
        0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0xe5, 0x55, 0xe2, 0x2c, 0x39, 0x3a,
        0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x53, 0x47, 0x5f, 0x60, 0x61, 0x56,
        0x5c, 0x5d, 0x5e, 0x57, 0x59, 0x5a, 0x5b, 0x62, 0x63, 0x46, 0, 0x64, 0x44, 0x45,
    ];
    let usage = match code {
        0xe01c => 0x58, // Keypad Enter
        0xe01d => 0xe4,
        0xe035 => 0x54,
        0xe037 => 0x46,
        0xe038 => 0xe6,
        0xe047 => 0x4a, // Navigation cluster
        0xe048 => 0x52,
        0xe049 => 0x4b,
        0xe04b => 0x50,
        0xe04d => 0x4f,
        0xe04f => 0x4d,
        0xe050 => 0x51,
        0xe051 => 0x4e,
        0xe052 => 0x49,
        0xe053 => 0x4c,
        0xe05b => 0xe3,
        0xe05c => 0xe7,
        0xe05d => 0x65,
        _ => u16::from(*SET1.get(usize::from(code))?),
    };
    (usage != 0).then_some(usage)
}

fn decode(report: &[u8]) -> Result<Option<Vec<u16>>, Error> {
    if report.len() != PAYLOAD_BYTES {
        return Err(Error::DigitalLength(report.len()));
    }
    if report[..2] != [0, 2] {
        return Ok(None);
    }
    let bit_set = |bit: u16| report[2 + usize::from(bit / 8)] & (1 << (bit % 8)) != 0;

    // Physical bit positions from the wired ISO-ES layout, checked on hardware
    // for W, F8, F9, Insert, Home and Page Up. OpenLinkHub k70protkl-es.json,
    // commit 84cdcb03.
    let direct = (0x04..=0x45)
        .filter(|&usage| usage != 0x31)
        .chain(0x49..=0x52)
        .chain([0x64, 0x65])
        .filter(|&usage| bit_set(usage));
    // The modifier positions differ from their USB HID keyboard usage IDs.
    let modifiers = [105, 106, 107, 108, 109, 110, 111]
        .into_iter()
        .enumerate()
        .filter(|&(_, bit)| bit_set(bit))
        .map(|(i, _)| 0xe0 + i as u16);
    // Corsair reports Fn separately from the standard HID modifier group.
    let function = bit_set(122).then_some(0x409);
    Ok(Some(direct.chain(modifiers).chain(function).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_only_supported_consumer_actions_and_skips_repeats() {
        let mut previous = 0;
        assert_eq!(
            consumer_event(&mut previous, &[2, 0xe9, 0]),
            Some(ConsumerControl::Dial)
        );
        assert_eq!(consumer_event(&mut previous, &[2, 0xe9, 0]), None);
        assert_eq!(consumer_event(&mut previous, &[2, 0, 0]), None);
        assert_eq!(
            consumer_event(&mut previous, &[2, 0xea, 0]),
            Some(ConsumerControl::Dial)
        );
        assert_eq!(
            consumer_event(&mut previous, &[2, 0xcd, 0]),
            Some(ConsumerControl::Media)
        );
        assert_eq!(
            consumer_event(&mut previous, &[2, 0xe2, 0]),
            Some(ConsumerControl::Dial)
        );
        assert_eq!(consumer_event(&mut previous, &[1, 0xcd, 0]), None);
        assert_eq!(consumer_event(&mut previous, &[2, 0xcd, 1]), None);
    }

    #[test]
    fn maps_physical_scancodes_and_distinguishes_extended_keys() {
        assert_eq!(usage_for_scan(0x11), Some(0x1a)); // W
        assert_eq!(usage_for_scan(0x0b), Some(0x27)); // 0
        assert_eq!(usage_for_scan(0x42), Some(0x41)); // F8
        assert_eq!(usage_for_scan(0xe052), Some(0x49)); // Insert
        assert_eq!(usage_for_scan(0xe048), Some(0x52)); // Up
        assert_eq!(usage_for_scan(0x48), Some(0x60)); // Keypad 8
        assert_eq!(usage_for_scan(0x56), Some(0x64)); // ISO extra key
        assert_eq!(usage_for_scan(0xe02a), None); // Print Screen prefix
    }

    #[test]
    fn distinguishes_combined_presses_releases_and_other_notifications() {
        let mut report = [0; PAYLOAD_BYTES];
        report[1] = 2;
        report[5] = 4; // W
        report[10] = 2; // F8
        assert_eq!(decode(&report).unwrap(), Some(vec![0x1a, 0x41]));
        report[10] = 0;
        assert_eq!(decode(&report).unwrap(), Some(vec![0x1a]));
        report[5] = 0;
        assert_eq!(decode(&report).unwrap(), Some(vec![]));
        report[1] = 1;
        assert_eq!(decode(&report).unwrap(), None);
        assert!(decode(&report[..63]).is_err());
    }

    #[test]
    fn decodes_function_key_and_navigation_from_independent_bits() {
        let mut report = [0; PAYLOAD_BYTES];
        report[1] = 2;
        report[11] = 0x0e; // Insert, Home, Page Up
        report[17] = 0x04; // Fn
        assert_eq!(
            decode(&report).unwrap(),
            Some(vec![0x49, 0x4a, 0x4b, 0x409])
        );
        report[11] = 0;
        assert_eq!(decode(&report).unwrap(), Some(vec![0x409]));
        report[17] = 0;
        assert_eq!(decode(&report).unwrap(), Some(vec![]));
    }
}

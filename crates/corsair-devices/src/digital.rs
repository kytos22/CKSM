use super::{Error, Identity, KNOWN_FIRMWARE, PID, Region, VID};
use corsair_hid::{Caps, InputReports};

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

pub struct DigitalKeys(InputReports);

impl DigitalKeys {
    pub fn connect(identity: &Identity) -> Result<Self, Error> {
        if identity.firmware != KNOWN_FIRMWARE {
            return Err(Error::Firmware(identity.firmware));
        }
        if identity.region != Region::Iso {
            return Err(Error::DigitalRegion(identity.region));
        }
        let interfaces = corsair_hid::enumerate(VID, PID)?;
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

    /// Return the newest queued state, or None when no key-state report arrived.
    pub fn sample(&self) -> Result<Option<Vec<u16>>, Error> {
        let mut latest = None;
        let mut report = [0; PAYLOAD_BYTES + 1];
        for _ in 0..32 {
            let bytes = self.0.read_pending(&mut report)?;
            if bytes == 0 {
                break;
            }
            if let Some(state) = decode(&report[..bytes])? {
                latest = Some(state);
            }
        }
        Ok(latest)
    }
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

// SPDX-License-Identifier: AGPL-3.0-only
// Sensor slot maps and transfer curves ported from HallJoy's K70 implementation.
// Copyright HallJoy contributors. See THIRD_PARTY_LICENSES.md for the pinned source.

use crate::{Region, SensorCalibration};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CalibrationError {
    #[error("The lower calibration bounds changed during the read")]
    Unstable,
    #[error("Invalid calibration for position {0}")]
    InvalidSlot(usize),
}

pub struct Map {
    pub hid: &'static [u16],
    curves: &'static [u8],
}

const ANSI_HID: [u16; 63] = [
    0xe2, 0x0, 0xe3, 0xe0, 0xe1, 0x39, 0x2b, 0x35, 0x1e, 0x14, 0x4, 0x1d, 0x1b, 0x16, 0x1a, 0x1f,
    0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2a, 0x8, 0x7, 0x6, 0x9, 0x15,
    0x17, 0x1c, 0x18, 0xc, 0x12, 0x13, 0x2f, 0x30, 0x31, 0xf, 0xe, 0xd, 0xb, 0xa, 0x19, 0x5, 0x11,
    0x10, 0x36, 0x37, 0x33, 0x34, 0x28, 0x38, 0xe5, 0x0, 0xe4, 0x65, 0x409, 0xe6, 0x2c,
];
const ANSI_CURVES: [u8; 63] = [
    0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 2,
];
const ISO_HID: [u16; 64] = [
    0xe2, 0x0, 0xe3, 0xe0, 0xe1, 0x39, 0x2b, 0x35, 0x1e, 0x14, 0x4, 0x64, 0x1d, 0x1b, 0x16, 0x1a,
    0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x2a, 0x8, 0x7, 0x6, 0x9,
    0x15, 0x17, 0x1c, 0x18, 0xc, 0x12, 0x13, 0x2f, 0x30, 0xf, 0xe, 0xd, 0xb, 0xa, 0x19, 0x5, 0x11,
    0x10, 0x36, 0x37, 0x33, 0x34, 0x32, 0x28, 0x38, 0xe5, 0x0, 0xe4, 0x65, 0x409, 0xe6, 0x2c,
];
const ISO_CURVES: [u8; 64] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 2,
];
const JIS_HID: [u16; 67] = [
    0x8b, 0xe2, 0x0, 0xe3, 0xe0, 0xe1, 0x39, 0x2b, 0x35, 0x1e, 0x14, 0x4, 0x1d, 0x1b, 0x16, 0x1a,
    0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2e, 0x89, 0x2a, 0x8, 0x7, 0x6,
    0x9, 0x15, 0x17, 0x1c, 0x18, 0xc, 0x12, 0x13, 0x2f, 0x30, 0xf, 0xe, 0xd, 0xb, 0xa, 0x19, 0x5,
    0x11, 0x10, 0x36, 0x37, 0x33, 0x34, 0x32, 0x28, 0x38, 0x87, 0xe5, 0x0, 0xe4, 0x65, 0x409, 0x88,
    0x8a, 0x2c,
];
const JIS_CURVES: [u8; 67] = [
    0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 2,
];
const CURVES: [[u16; 41]; 3] = [
    [
        0, 8, 9, 11, 15, 20, 25, 30, 35, 41, 47, 52, 60, 68, 75, 83, 93, 100, 108, 118, 129, 139,
        152, 164, 177, 192, 200, 217, 235, 253, 270, 289, 310, 332, 352, 376, 404, 429, 462, 478,
        490,
    ],
    [
        0, 8, 9, 11, 16, 21, 25, 30, 35, 41, 47, 53, 60, 67, 73, 81, 89, 98, 106, 114, 125, 137,
        149, 160, 172, 186, 201, 218, 227, 246, 264, 285, 306, 326, 351, 376, 404, 434, 452, 470,
        485,
    ],
    [
        0, 8, 10, 12, 17, 21, 26, 32, 37, 42, 47, 53, 60, 67, 75, 81, 89, 98, 106, 116, 122, 134,
        145, 158, 170, 182, 196, 212, 230, 239, 258, 277, 298, 319, 341, 367, 394, 424, 441, 458,
        478,
    ],
];

impl Map {
    pub fn for_region(region: Region) -> Option<Self> {
        let (hid, curves): (&[u16], &[u8]) = match region {
            Region::Ansi => (&ANSI_HID, &ANSI_CURVES),
            Region::Iso => (&ISO_HID, &ISO_CURVES),
            Region::Jis => (&JIS_HID, &JIS_CURVES),
            Region::Other(_) => return None,
        };
        Some(Self { hid, curves })
    }
}

pub struct Calibration {
    pub map: Map,
    rest: Vec<u16>,
    bottom: Vec<u16>,
    scale: Vec<u16>,
}

impl Calibration {
    pub fn new(
        map: Map,
        rest: Vec<u16>,
        bottom: Vec<u16>,
        check: Vec<u16>,
    ) -> Result<Self, CalibrationError> {
        if rest != check {
            return Err(CalibrationError::Unstable);
        }
        let scale = map
            .hid
            .iter()
            .enumerate()
            .map(|(index, &usage)| {
                if usage == 0 {
                    return Ok(0);
                }
                let low = rest[index];
                let high = bottom[index];
                if low == 0 || high >= 0x4000 || high.saturating_sub(low) < 500 {
                    return Err(CalibrationError::InvalidSlot(index));
                }
                Ok((high - low) / 500)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            map,
            rest,
            bottom,
            scale,
        })
    }

    pub fn positions(&self) -> Vec<SensorCalibration> {
        self.map
            .hid
            .iter()
            .zip(self.rest.iter().zip(&self.bottom))
            .filter(|&(&usage, _)| usage != 0)
            .map(|(&usage, (&rest_adc, &bottom_adc))| SensorCalibration {
                usage,
                rest_adc,
                bottom_adc,
            })
            .collect()
    }

    pub fn steps(&self, index: usize, raw: u16) -> u8 {
        let delta = raw.saturating_sub(self.rest[index]);
        let curve = CURVES[usize::from(self.map.curves[index])];
        let count = curve.partition_point(|&threshold| delta > threshold * self.scale[index]);
        count.saturating_sub(1) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn regional_tables_have_unique_expected_keys() {
        for (region, count, space) in [
            (Region::Ansi, 61, 62),
            (Region::Iso, 62, 63),
            (Region::Jis, 65, 66),
        ] {
            let map = Map::for_region(region).unwrap();
            let keys: BTreeSet<_> = map
                .hid
                .iter()
                .copied()
                .filter(|&usage| usage != 0)
                .collect();
            assert_eq!(map.hid.len(), count + 2);
            assert_eq!(keys.len(), count);
            assert_eq!(map.hid[space], 0x2c);
            assert_eq!(map.curves.len(), map.hid.len());
        }
        assert!(Map::for_region(Region::Other(3)).is_none());
    }

    #[test]
    fn validates_calibration_and_uses_strict_thresholds() {
        let map = Map::for_region(Region::Iso).unwrap();
        let count = map.hid.len();
        let rest = vec![2000; count];
        assert!(Calibration::new(map, rest.clone(), vec![2499; count], rest.clone()).is_err());
        let map = Map::for_region(Region::Iso).unwrap();
        let mut bottom = vec![3000; count];
        bottom[0] = 3001;
        let calibration = Calibration::new(map, rest.clone(), bottom, rest).unwrap();
        let positions = calibration.positions();
        assert_eq!(positions.len(), 62);
        assert!(positions.iter().all(|sensor| sensor.usage != 0));
        assert_eq!(
            positions[0],
            SensorCalibration {
                usage: 0xe2,
                rest_adc: 2000,
                bottom_adc: 3001,
            }
        );
        assert_eq!(calibration.steps(0, 2000), 0);
        assert_eq!(calibration.steps(0, 2016), 0);
        assert_eq!(calibration.steps(0, 2017), 1);
        assert_eq!(calibration.steps(0, 3000), 40);
    }
}

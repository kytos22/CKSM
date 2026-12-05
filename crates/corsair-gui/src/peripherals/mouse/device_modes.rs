use super::{MODE_STATUS, Mouse, Payload};
use crate::language::Language;

const GET_MODES: u8 = 0;
const SET_MODES: u8 = 1;
const LIGHTFORCE_MASK: u8 = 0b001;
const SURFACE_MASK: u8 = 0b110;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MouseDeviceModes {
    pub switches: LightforceMode,
    pub surface: Option<SurfaceMode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightforceMode {
    Optical,
    Hybrid,
}

impl LightforceMode {
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Optical => lang.text("Optical", "Óptico"),
            Self::Hybrid => lang.text("Hybrid", "Híbrido"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SurfaceMode {
    Auto = 0,
    On = 1,
    Off = 2,
}

impl SurfaceMode {
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Auto => lang.text("Auto", "Automática"),
            Self::On => lang.text("On", "Activada"),
            Self::Off => lang.text("Off", "Desactivada"),
        }
    }
}

impl MouseDeviceModes {
    pub(super) fn decode(status: u8) -> Self {
        let switches = if status & LIGHTFORCE_MASK == 0 {
            LightforceMode::Optical
        } else {
            LightforceMode::Hybrid
        };
        let surface = match (status & SURFACE_MASK) >> 1 {
            0 => Some(SurfaceMode::Auto),
            1 => Some(SurfaceMode::On),
            2 => Some(SurfaceMode::Off),
            _ => None,
        };
        Self { switches, surface }
    }
}

pub(super) fn feature_index(mouse: &mut Mouse) -> Result<Option<u8>, String> {
    let response = mouse.request(0, 0, &MODE_STATUS.to_be_bytes())?;
    let (index, flags, version) = (response[0], response[1], response[2]);
    // The Superlight 2 family advertises the public v3 feature. Earlier
    // mode-status versions can reserve the secondary byte for other uses.
    Ok(
        ((1..=0xfe).contains(&index) && index != 0x8f && flags & 0xe0 == 0 && version >= 3)
            .then_some(index),
    )
}

pub(super) fn read(mouse: &mut Mouse) -> Result<Option<MouseDeviceModes>, String> {
    feature_index(mouse)?
        .map(|index| {
            let response = mouse.request(index, GET_MODES, &[])?;
            Ok(MouseDeviceModes::decode(response[1]))
        })
        .transpose()
}

pub(super) fn apply(
    expected: MouseDeviceModes,
    target: MouseDeviceModes,
    mut request: impl FnMut(u8, &[u8]) -> Result<Payload, String>,
) -> Result<(), String> {
    let mut status = request(GET_MODES, &[])?[1];
    let current = MouseDeviceModes::decode(status);
    if current != expected {
        return Err("The Logitech mouse modes changed before applying the draft".into());
    }
    let mut mask = 0;
    if target.switches != current.switches {
        mask |= LIGHTFORCE_MASK;
        status = (status & !LIGHTFORCE_MASK) | u8::from(target.switches == LightforceMode::Hybrid);
    }
    if target.surface != current.surface {
        let (Some(_), Some(surface)) = (current.surface, target.surface) else {
            return Err("The Logitech gaming surface mode is unavailable".into());
        };
        mask |= SURFACE_MASK;
        status = (status & !SURFACE_MASK) | ((surface as u8) << 1);
    }
    if mask == 0 {
        return Ok(());
    }

    // HID++ 0x8090 function 1 takes one status byte and one mask per field.
    // The zero primary mask leaves the mouse's primary status alone.
    let write = request(SET_MODES, &[0, status, 0, mask]);
    let readback = request(GET_MODES, &[]);
    if readback
        .as_ref()
        .is_ok_and(|reply| MouseDeviceModes::decode(reply[1]) == target)
    {
        return Ok(());
    }
    write?;
    readback?;
    Err("The Logitech mouse did not confirm the requested switch and surface modes".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    type Requests = Vec<(u8, Vec<u8>)>;

    fn run(
        expected: MouseDeviceModes,
        target: MouseDeviceModes,
        replies: impl IntoIterator<Item = Result<u8, String>>,
    ) -> (Result<(), String>, Requests) {
        let mut replies: VecDeque<_> = replies.into_iter().collect();
        let mut calls = Vec::new();
        let result = apply(expected, target, |function, args| {
            calls.push((function, args.to_vec()));
            let mut response = [0; 16];
            response[1] = replies.pop_front().unwrap()?;
            Ok(response)
        });
        assert!(replies.is_empty());
        (result, calls)
    }

    #[test]
    fn applies_two_modes_in_one_masked_write() {
        let (result, calls) = run(
            MouseDeviceModes::decode(0x84),
            MouseDeviceModes::decode(0x83),
            [Ok(0x84), Ok(0), Ok(0x83)],
        );
        assert!(result.is_ok());
        assert_eq!(calls, [(0, vec![]), (1, vec![0, 0x83, 0, 7]), (0, vec![])]);
    }

    #[test]
    fn preserves_an_unrecognized_surface_and_checks_unchanged_modes() {
        let (result, calls) = run(
            MouseDeviceModes::decode(0x86),
            MouseDeviceModes::decode(0x87),
            [Ok(0x86), Err("ACK timed out".into()), Ok(0x87)],
        );
        assert!(result.is_ok());
        assert_eq!(calls[1], (1, vec![0, 0x87, 0, 1]));
        let (result, calls) = run(
            MouseDeviceModes::decode(0x86),
            MouseDeviceModes::decode(4),
            [Ok(0x86)],
        );
        assert!(result.is_err());
        assert_eq!(calls, [(0, vec![])]);
        let (result, _) = run(
            MouseDeviceModes::decode(4),
            MouseDeviceModes::decode(5),
            [Ok(4), Ok(0), Ok(3)],
        );
        assert!(result.is_err());
    }

    #[test]
    fn stale_or_identical_settings_do_not_trigger_writes() {
        let expected = MouseDeviceModes::decode(0x80);
        for (observed, succeeds) in [(0, true), (2, false)] {
            let (result, calls) = run(expected, expected, [Ok(observed)]);
            assert_eq!(result.is_ok(), succeeds);
            assert_eq!(calls, [(0, vec![])]);
        }
    }
}

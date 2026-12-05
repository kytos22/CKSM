use super::{
    Mouse, PROFILE_DESCRIPTION, SIZE, Sector, USER_DIRECTORY, checked_profile_content,
    decode_profile_directory, format7_directory, read_sector,
};
use crate::{
    language::Language,
    peripherals::mouse::onboard_buttons::{
        ButtonAction, ButtonAssignments, ButtonLayer, MacroChord, shortcut_label,
    },
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacroStep {
    WaitForRelease,
    RepeatWhileHeld,
    RepeatUntilCanceled,
    Pause(u16),
    Wheel(i8),
    HorizontalWheel(i8),
    Pointer {
        x: i16,
        y: i16,
    },
    MouseButtons {
        pressed: bool,
        buttons: u16,
    },
    Key {
        pressed: bool,
        key: u8,
        modifiers: u8,
    },
    Media {
        pressed: bool,
        usage: u16,
    },
}

impl MacroStep {
    pub(crate) fn label(self, lang: Language) -> String {
        let action = |pressed| {
            if pressed {
                lang.text("Press", "Pulsar")
            } else {
                lang.text("Release", "Soltar")
            }
        };
        match self {
            Self::WaitForRelease => lang
                .text("Wait until released", "Esperar hasta soltar")
                .into(),
            Self::RepeatWhileHeld => lang
                .text("Repeat while held", "Repetir mientras se pulsa")
                .into(),
            Self::RepeatUntilCanceled => lang
                .text("Repeat until stopped", "Repetir hasta detener")
                .into(),
            Self::Pause(ms) => format!("{} · {ms} ms", lang.text("Wait", "Esperar")),
            Self::Wheel(steps) => format!("{} · {steps:+}", lang.text("Scroll", "Desplazar")),
            Self::HorizontalWheel(steps) => format!(
                "{} · {steps:+}",
                lang.text("Horizontal scroll", "Desplazamiento horizontal")
            ),
            Self::Pointer { x, y } => format!(
                "{} · X {x:+} · Y {y:+}",
                lang.text("Move pointer", "Mover puntero")
            ),
            Self::MouseButtons { pressed, buttons } => {
                let buttons = (0..16)
                    .filter(|bit| buttons & (1 << bit) != 0)
                    .map(|bit| (bit + 1).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} {} {buttons}",
                    action(pressed),
                    lang.text("mouse buttons", "botones del ratón")
                )
            }
            Self::Key {
                pressed,
                key,
                modifiers,
            } => {
                format!(
                    "{} {}",
                    action(pressed),
                    shortcut_label(key, modifiers, lang)
                )
            }
            Self::Media { pressed, usage } => {
                format!(
                    "{} {} 0x{usage:04X}",
                    action(pressed),
                    lang.text("media key", "tecla multimedia")
                )
            }
        }
    }
}

// The general HID++ reference stores page and big-endian offset. The OpenMouse
// one-sector encoding uses the third byte for page and starts at offset zero.
// In a 255-byte sector, a nonzero high offset byte cannot be a valid offset.
fn address(record: [u8; 4]) -> Option<(u16, usize)> {
    match record {
        [0, sector, 0, offset] if sector != 0 => Some((u16::from(sector), usize::from(offset))),
        [0, _, sector, 0] if sector != 0 => Some((u16::from(sector), 0)),
        _ => None,
    }
}

pub(in super::super) fn storage_count(
    mouse: &mut Mouse,
    index: u8,
) -> Result<Option<usize>, String> {
    let info = mouse.request(index, PROFILE_DESCRIPTION, &[])?;
    scan_storage(&info, |sector| read_sector(mouse, index, sector))
        .map(|storage| storage.map(|storage| storage.free.len()))
}

struct MacroStorage {
    free: Vec<u16>,
    contents: BTreeMap<u16, Sector>,
}

pub(super) fn format_supported(info: &super::super::Payload) -> bool {
    format7_directory(info) && info[2] == 1
}

fn scan_storage(
    info: &super::super::Payload,
    mut read: impl FnMut(u16) -> Result<Sector, String>,
) -> Result<Option<MacroStorage>, String> {
    if !format_supported(info) {
        return Ok(None);
    }
    let profile_count = u16::from(info[3]);
    let sector_count = u16::from(info[6]);
    if profile_count == 0 || profile_count >= sector_count || info[5] != 5 {
        return Err("The Logitech macro memory layout could not be verified".into());
    }
    let directory = read(USER_DIRECTORY)?;
    let entries = checked_profile_content(&directory)
        .and_then(|bytes| decode_profile_directory(bytes, profile_count, sector_count))
        .ok_or("The Logitech macro check could not verify the user profile directory")?;
    let profiles: BTreeSet<_> = (1..=profile_count)
        .chain(entries.iter().map(|entry| entry.sector))
        .collect();
    let mut references = BTreeSet::new();
    let mut verified_user = Vec::new();
    for &sector in &profiles {
        let bytes = read(sector)?;
        if erased_sector(&bytes) && !entries.iter().any(|entry| entry.sector == sector) {
            continue;
        }
        let content = checked_profile_content(&bytes).or_else(|| {
            (sector >= super::super::ROM_DIRECTORY)
                .then(|| super::super::matching_verified_profile(&bytes, &verified_user))
                .flatten()
                .and_then(|copy| checked_profile_content(copy))
        });
        let assignments = content
            .and_then(|content| ButtonAssignments::decode(content, info[5], info[9] & 3 == 2))
            .ok_or_else(|| {
                format!(
                    "The button assignments in Logitech sector {sector:#06x} could not be verified"
                )
            })?;
        if sector < super::super::ROM_DIRECTORY {
            verified_user.push(bytes.to_vec());
        }
        for layer in [ButtonLayer::Primary, ButtonLayer::GShift] {
            for binding in assignments
                .bindings(layer)
                .iter()
                .filter(|binding| binding.is_macro())
            {
                let position = address(binding.raw)
                    .filter(|&(page, offset)| {
                        (profile_count + 1..sector_count).contains(&page)
                            && !profiles.contains(&page)
                            && offset < SIZE
                    })
                    .ok_or_else(|| {
                        format!("The macro address in Logitech sector {sector:#06x} is unsupported")
                    })?;
                references.insert(position);
            }
        }
    }
    let mut storage = MacroStorage {
        free: Vec::new(),
        contents: BTreeMap::new(),
    };
    for sector in profile_count + 1..sector_count {
        if profiles.contains(&sector) {
            continue;
        }
        let bytes = read(sector)?;
        let mut sequence = references
            .range((sector, 0)..=(sector, usize::MAX))
            .peekable();
        if sequence.peek().is_none() {
            if erased_sector(&bytes) {
                storage.free.push(sector);
            }
        } else if sequence.any(|&(_, offset)| decode(&bytes[offset..]).is_none()) {
            // An unrecognized sequence could jump to another page, including a
            // page that appears erased when read by itself.
            return Err(format!(
                "An existing macro in Logitech sector {sector:#06x} could not be verified"
            ));
        }
        storage.contents.insert(sector, bytes);
    }
    Ok(Some(storage))
}

fn erased_sector(bytes: &Sector) -> bool {
    let (last, rest) = bytes.split_last().expect("fixed sector size");
    rest.iter().all(|&byte| byte == 0xff) && matches!(*last, 0x00 | 0xff)
}

pub(super) struct MacroWrite {
    pub(super) sector: u16,
    pub(super) original: Sector,
    pub(super) desired: Sector,
}

pub(super) fn plan(
    mouse: &mut Mouse,
    index: u8,
    buttons: &ButtonAssignments,
    profile: &mut Sector,
) -> Result<Vec<MacroWrite>, String> {
    let info = mouse.request(index, PROFILE_DESCRIPTION, &[])?;
    let storage = scan_storage(&info, |sector| read_sector(mouse, index, sector))?
        .ok_or("The Logitech mouse does not support storing this macro format")?;
    link_macros(storage, buttons, profile)
}

fn link_macros(
    mut storage: MacroStorage,
    buttons: &ButtonAssignments,
    profile: &mut Sector,
) -> Result<Vec<MacroWrite>, String> {
    let mut writes = Vec::new();
    let mut linked = *profile;
    for (layer, button, chords) in buttons.draft_macros() {
        let desired = encode_chords(chords)?;
        let existing = storage
            .contents
            .iter()
            .find_map(|(&sector, bytes)| (*bytes == desired).then_some(sector));
        let sector = if let Some(sector) = existing {
            if !writes.iter().any(|page: &MacroWrite| page.sector == sector) {
                writes.push(MacroWrite {
                    sector,
                    original: desired,
                    desired,
                });
            }
            sector
        } else {
            let Some(sector) = storage.free.first().copied() else {
                return Err("No verified empty Logitech macro sector is available".into());
            };
            storage.free.remove(0);
            let original = storage.contents.insert(sector, desired).unwrap();
            writes.push(MacroWrite {
                sector,
                original,
                desired,
            });
            sector
        };
        let offset = layer.position(button);
        linked[offset..offset + 4].copy_from_slice(&[0, button as u8, sector as u8, 0]);
    }
    let checksum_offset = SIZE - 2;
    let crc = super::super::profile_crc(&linked[..checksum_offset]).to_be_bytes();
    linked[checksum_offset..].copy_from_slice(&crc);
    *profile = linked;
    Ok(writes)
}

fn encode_chords(chords: &[MacroChord]) -> Result<Sector, String> {
    if chords.is_empty()
        || chords
            .iter()
            .any(|chord| !ButtonAction::supports_key(chord.key))
    {
        return Err("A macro needs at least one supported keyboard key".into());
    }
    if MacroChord::encoded_len(chords) > SIZE {
        return Err("That sequence is too long for one onboard macro sector".into());
    }
    // Format 1 stores three-byte key and delay instructions. Hold modifiers
    // separately so their lifetime is explicit for each key tap.
    let mut bytes = [0xff; SIZE];
    let mut rows = bytes.as_chunks_mut::<3>().0.iter_mut();
    let mut push = |data| *rows.next().expect("prevalidated macro length") = data;
    for chord in chords {
        if chord.delay_ms != 0 {
            let [high, low] = chord.delay_ms.to_be_bytes();
            push([0x40, high, low]);
        }
        let modifiers = (0..8)
            .map(|bit| 1u8 << bit)
            .filter(|mask| chord.modifiers & mask != 0);
        for modifier in modifiers.clone() {
            push([0x43, modifier, 0]);
        }
        push([0x43, 0, chord.key]);
        push([0x44, 0, chord.key]);
        for modifier in modifiers.rev() {
            push([0x44, modifier, 0]);
        }
    }
    Ok(bytes)
}

pub(super) fn read(
    mouse: &mut Mouse,
    index: u8,
    buttons: &ButtonAssignments,
) -> Option<BTreeMap<[u8; 4], Vec<MacroStep>>> {
    let records: BTreeSet<_> = [ButtonLayer::Primary, ButtonLayer::GShift]
        .into_iter()
        .flat_map(|layer| buttons.bindings(layer))
        .filter_map(|binding| address(binding.raw).map(|address| (binding.raw, address)))
        .collect();
    if records.is_empty() {
        return Some(BTreeMap::new());
    }
    let info = mouse.request(index, PROFILE_DESCRIPTION, &[]).ok()?;
    if !format7_directory(&info) || info[2] != 1 {
        return None;
    }
    let capacity = u16::from(info[3]);
    let sectors = u16::from(info[6]);
    let directory = read_sector(mouse, index, USER_DIRECTORY).ok()?;
    let entries =
        decode_profile_directory(checked_profile_content(&directory)?, capacity, sectors)?;
    let mut pages = BTreeMap::new();
    let mut macros = BTreeMap::new();
    for (record, (page, offset)) in records {
        if !(capacity + 1..sectors).contains(&page)
            || entries.iter().any(|entry| entry.sector == page)
            || offset >= SIZE
        {
            continue;
        }
        let bytes = match pages.entry(page) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                match read_sector(mouse, index, page) {
                    Ok(bytes) => entry.insert(bytes),
                    Err(_) => break,
                }
            }
        };
        if let Some(steps) = decode(&bytes[offset..]) {
            macros.insert(record, steps);
        }
    }
    Some(macros)
}

fn decode(mut bytes: &[u8]) -> Option<Vec<MacroStep>> {
    let mut steps = Vec::new();
    while let Some((&opcode, remaining)) = bytes.split_first() {
        bytes = remaining;
        let step = match opcode {
            0xff => return (!steps.is_empty()).then_some(steps),
            0x01 => MacroStep::WaitForRelease,
            0x02 => MacroStep::RepeatWhileHeld,
            0x03 => MacroStep::RepeatUntilCanceled,
            0x20 | 0x21 => {
                let (&delta, rest) = bytes.split_first()?;
                bytes = rest;
                let delta = i8::from_ne_bytes([delta]);
                if opcode == 0x20 {
                    MacroStep::Wheel(delta)
                } else {
                    MacroStep::HorizontalWheel(delta)
                }
            }
            0x40..=0x46 => {
                let ([high, low], rest) = bytes.split_first_chunk::<2>()?;
                bytes = rest;
                let value = u16::from_be_bytes([*high, *low]);
                match opcode {
                    0x40 => MacroStep::Pause(value),
                    0x41 | 0x42 => MacroStep::MouseButtons {
                        pressed: opcode == 0x41,
                        buttons: value,
                    },
                    0x43 | 0x44 => MacroStep::Key {
                        pressed: opcode == 0x43,
                        key: *low,
                        modifiers: *high,
                    },
                    _ => MacroStep::Media {
                        pressed: opcode == 0x45,
                        usage: value,
                    },
                }
            }
            0x61 => {
                let ([xh, xl, yh, yl], rest) = bytes.split_first_chunk::<4>()?;
                bytes = rest;
                MacroStep::Pointer {
                    x: i16::from_be_bytes([*xh, *xl]),
                    y: i16::from_be_bytes([*yh, *yl]),
                }
            }
            _ => return None,
        };
        steps.push(step);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage_fixture() -> (super::super::super::Payload, BTreeMap<u16, Sector>) {
        let mut info = super::super::super::Payload::default();
        info[..10].copy_from_slice(&[1, 7, 1, 2, 1, 5, 7, 0, 255, 2]);
        let checksum = |mut bytes: Sector| {
            let end = bytes.len() - 2;
            let crc = super::super::super::profile_crc(&bytes[..end]);
            bytes[end..].copy_from_slice(&crc.to_be_bytes());
            bytes
        };
        let mut directory = [0xff; SIZE];
        directory[..4].copy_from_slice(&[0, 1, 1, 0xff]);
        let profile = [0xff; SIZE];
        let mut hidden_profile = profile;
        hidden_profile[0x74..0x78].copy_from_slice(&[0, 1, 3, 0]);
        let mut referenced = [0xff; SIZE];
        referenced[..6].copy_from_slice(&[0x43, 0, 4, 0x44, 0, 4]);
        let occupied = [0x11; SIZE];
        let mut erased = [0xff; SIZE];
        erased[SIZE - 1] = 0;
        (
            info,
            BTreeMap::from([
                (0, checksum(directory)),
                (1, checksum(profile)),
                (2, checksum(hidden_profile)),
                (3, referenced),
                (4, occupied),
                (5, erased),
                (6, [0xff; SIZE]),
            ]),
        )
    }

    #[test]
    fn excludes_macro_sectors_referenced_by_unlisted_profiles_and_keeps_nonempty_sectors() {
        let (info, storage) = storage_fixture();
        let result = scan_storage(&info, |sector| Ok(storage[&sector]))
            .unwrap()
            .unwrap();
        assert_eq!(result.free, vec![5, 6]);
    }

    #[test]
    fn does_not_claim_free_storage_when_a_macro_chain_cannot_be_traced() {
        let (info, mut storage) = storage_fixture();
        storage.get_mut(&3).unwrap()[..6].copy_from_slice(&[0x60, 0, 5, 0, 0, 0xff]);
        assert!(scan_storage(&info, |sector| Ok(storage[&sector])).is_err());
    }

    #[test]
    fn new_macro_links_both_layers_without_touching_existing_pages_and_reuses_staged_bytes() {
        let (info, mut storage) = storage_fixture();
        let mut profile = storage[&1];
        let mut bindings =
            ButtonAssignments::decode(checked_profile_content(&profile).unwrap(), 5, true).unwrap();
        let chord = MacroChord {
            key: 0x06,
            modifiers: 1,
            delay_ms: 120,
        };
        bindings
            .set_macro(ButtonLayer::Primary, 3, vec![chord])
            .unwrap();
        bindings
            .set_macro(ButtonLayer::GShift, 4, vec![chord])
            .unwrap();

        let scan = scan_storage(&info, |sector| Ok(storage[&sector]))
            .unwrap()
            .unwrap();
        let writes = link_macros(scan, &bindings, &mut profile).unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].sector, 5);
        assert_eq!(writes[0].original, storage[&5]);
        let encoded = &writes[0].desired;
        assert_eq!(
            decode(encoded).unwrap(),
            [
                MacroStep::Pause(120),
                MacroStep::Key {
                    pressed: true,
                    key: 0,
                    modifiers: 1
                },
                MacroStep::Key {
                    pressed: true,
                    key: 0x06,
                    modifiers: 0
                },
                MacroStep::Key {
                    pressed: false,
                    key: 0x06,
                    modifiers: 0
                },
                MacroStep::Key {
                    pressed: false,
                    key: 0,
                    modifiers: 1
                },
            ],
        );
        assert_eq!(&profile[0x3c..0x40], &[0, 3, 5, 0]);
        assert_eq!(&profile[0x80..0x84], &[0, 4, 5, 0]);
        assert!(checked_profile_content(&profile).is_some());

        storage.insert(5, *encoded);
        let scan = scan_storage(&info, |sector| Ok(storage[&sector]))
            .unwrap()
            .unwrap();
        let retry = link_macros(scan, &bindings, &mut profile).unwrap();
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].sector, 5);
        assert_eq!(retry[0].original, retry[0].desired);
    }

    #[test]
    fn macro_plan_leaves_the_profile_intact_when_sectors_run_out() {
        let (info, mut storage) = storage_fixture();
        storage.insert(6, [0x11; SIZE]);
        let original = storage[&1];
        let mut profile = original;
        let mut assignments = ButtonAssignments::decode(&profile, 5, true).unwrap();
        for (button, key) in [(0, 5), (1, 6)] {
            assignments
                .set_macro(
                    ButtonLayer::Primary,
                    button,
                    vec![MacroChord {
                        key,
                        modifiers: 0,
                        delay_ms: 0,
                    }],
                )
                .unwrap();
        }
        let scan = scan_storage(&info, |sector| Ok(storage[&sector]))
            .unwrap()
            .unwrap();
        assert!(link_macros(scan, &assignments, &mut profile).is_err());
        assert_eq!(profile, original);
    }

    #[test]
    fn resolves_only_user_macro_addresses_with_the_documented_layouts() {
        assert_eq!(address([0, 7, 0, 12]), Some((7, 12)));
        assert_eq!(address([0, 2, 9, 0]), Some((9, 0)));
        assert_eq!(address([0, 2, 9, 6]), None);
        assert_eq!(address([1, 7, 0, 0]), None);
        assert_eq!(address([0x80, 2, 1, 4]), None);
    }

    #[test]
    fn decodes_a_terminated_macro_and_rejects_bad_or_chained_programs() {
        let sequence = [0x43, 0x02, 4, 0x40, 0x01, 0x2c, 0x44, 0x02, 4, 0xff];
        let steps = decode(&sequence).unwrap();
        assert_eq!(steps[0].label(Language::Spanish), "Pulsar Mayús+A");
        assert_eq!(steps[1], MacroStep::Pause(300));
        assert_eq!(steps[2].label(Language::English), "Release Shift+A");
        assert_eq!(decode(&sequence[..9]), None);
        assert_eq!(decode(&[0x43, 0x02]), None);
        assert_eq!(decode(&[0x60, 0, 8, 0, 0, 0xff]), None);
        assert_eq!(decode(&[0xff; 8]), None);
    }
}

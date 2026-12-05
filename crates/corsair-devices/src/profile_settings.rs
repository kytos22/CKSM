use crate::{
    AssignmentAction, Device, Error, FlashTapPriority, FlashTapStatus, ProfileSlot,
    memory::related_resource,
};
use corsair_hid::Transport;
use corsair_protocol::{REPORT_BYTES, Read};
use serde::Serialize;

mod editing;
mod renaming;
pub use editing::{
    STORED_SHORTCUT_MASK, StoredProfileSettingsDraft, StoredSettingsConflict, StoredSettingsReview,
};

const PROPERTY_MAP_MAX_BYTES: u16 = 1024;
const FLASH_TAP_PROPERTY_IDS: std::ops::RangeInclusive<u16> = 0xfb..=0xff;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Indicator {
    Profile,
    WinLock,
    CapsLock,
    ScrollLock,
    FnShortcut,
    FlashTap,
    RapidTrigger,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IndicatorColor {
    pub indicator: Indicator,
    pub rgb: [u8; 3],
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DialMode {
    pub code: u8,
    pub rgba: [u8; 4],
    pub action_count: u8,
    pub actions: Vec<DialAction>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DialAction {
    pub trigger: u8,
    pub options: u16,
    pub resource: u16,
    pub assignment: Option<AssignmentAction>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoredProfileSettings {
    pub profile: ProfileSlot,
    pub indicators: Vec<IndicatorColor>,
    pub dial_modes: Vec<DialMode>,
    pub stored_dial_mode_index: Option<u32>,
    pub shortcut_mask: Option<u32>,
    pub flash_tap: Option<FlashTapStatus>,
    #[serde(skip)]
    editable_flash_tap: Option<StoredFlashTap>,
    #[serde(skip)]
    descriptor: Vec<u8>,
    #[serde(skip)]
    property_map: Option<SettingsResource>,
    #[serde(skip)]
    dial_table: Option<SettingsResource>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SettingsResource {
    id: u16,
    data: Vec<u8>,
}

impl StoredProfileSettings {
    pub fn editable_flash_tap(&self) -> Option<&StoredFlashTap> {
        self.editable_flash_tap.as_ref()
    }

    pub fn update_verified_flash_tap(&mut self, flash_tap: StoredFlashTap) {
        if self.profile == flash_tap.profile
            && let Some(indicator) = self
                .indicators
                .iter_mut()
                .find(|entry| entry.indicator == Indicator::FlashTap)
        {
            indicator.rgb = flash_tap.color;
            self.flash_tap = Some(flash_tap.status);
            if let Some(map) = &mut self.property_map
                && map.id == flash_tap.resource
                && self.descriptor == flash_tap.descriptor
            {
                map.data.clone_from(&flash_tap.data);
            }
            self.editable_flash_tap = Some(flash_tap);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredFlashTap {
    pub profile: ProfileSlot,
    pub status: FlashTapStatus,
    pub color: [u8; 3],
    resource: u16,
    descriptor: Vec<u8>,
    data: Vec<u8>,
}

impl StoredFlashTap {
    /// Checks that two readings refer to the same slot and property map.
    pub fn same_profile_resource(&self, other: &Self) -> bool {
        self.profile.slot == other.profile.slot
            && self.profile.descriptor_resource == other.profile.descriptor_resource
            && self.resource == other.resource
    }
}

/// Return whether a key uses the supported K70 ISO FlashTap namespace.
pub fn is_stored_flash_tap_key(key: u8) -> bool {
    matches!(key, 0x04..=0x27 | 0x4f..=0x52)
}

#[derive(Default)]
struct ProfileProperties {
    indicators: Vec<IndicatorColor>,
    dial_mode_index: Option<u32>,
    shortcut_mask: Option<u32>,
    flash_tap: Option<FlashTapStatus>,
}

impl<T: Transport> Device<T> {
    pub fn stored_profile_settings(&mut self, slot: u8) -> Result<StoredProfileSettings, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let (properties, editable_flash_tap, property_map) =
            if let Some(resource) = related_resource(&profile, &descriptor, 8)? {
                let data = self
                    .session
                    .read_resource(resource, PROPERTY_MAP_MAX_BYTES)?;
                let properties = parse_properties(resource, &data)?;
                let flash_tap =
                    flash_tap_snapshot(&profile, &descriptor, resource, data.clone(), &properties);
                (
                    properties,
                    flash_tap,
                    Some(SettingsResource { id: resource, data }),
                )
            } else {
                (ProfileProperties::default(), None, None)
            };
        let (dial_modes, dial_table) = if let Some(resource) =
            related_resource(&profile, &descriptor, 18)?
        {
            let data = self.session.read_resource(resource, 1024)?;
            let mut modes = parse_dial_modes(resource, &data)?;
            for mode in &mut modes {
                for action in &mut mode.actions {
                    action.assignment =
                        Some(self.read_assignment_action(&profile, resource, action.resource)?);
                }
            }
            (modes, Some(SettingsResource { id: resource, data }))
        } else {
            (Vec::new(), None)
        };
        Ok(StoredProfileSettings {
            profile,
            indicators: properties.indicators,
            dial_modes,
            stored_dial_mode_index: properties.dial_mode_index,
            shortcut_mask: properties.shortcut_mask,
            flash_tap: properties.flash_tap,
            editable_flash_tap,
            descriptor,
            property_map,
            dial_table,
        })
    }

    pub fn stored_flash_tap(&mut self, slot: u8) -> Result<StoredFlashTap, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let resource = related_resource(&profile, &descriptor, 8)?
            .ok_or(Error::StoredFlashTapMissing(slot))?;
        let data = self
            .session
            .read_resource(resource, PROPERTY_MAP_MAX_BYTES)?;
        let properties = parse_properties(resource, &data)?;
        flash_tap_snapshot(&profile, &descriptor, resource, data, &properties)
            .ok_or(Error::StoredFlashTapMissing(slot))
    }

    /// Save just the five existing FlashTap values in an onboard property map.
    pub fn set_stored_flash_tap(
        &mut self,
        expected: &StoredFlashTap,
        proposed: FlashTapStatus,
        color: [u8; 3],
    ) -> Result<StoredFlashTap, Error> {
        self.require_onboard_memory()?;
        let data = patch_flash_tap(expected, proposed, color)?;
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::StoredFlashTapMode);
        }
        let slot = expected.profile.slot;
        if self.stored_flash_tap(slot)? != *expected {
            return Err(Error::StoredFlashTapChanged);
        }
        if data == expected.data {
            return Ok(expected.clone());
        }
        self.check_profile_setting_ownership(
            &expected.profile,
            &expected.descriptor,
            expected.resource,
            8,
        )
        .map_err(|error| match error {
            Error::StoredSettingsShared(slot) => Error::StoredFlashTapShared(slot),
            Error::StoredSettingsChanged => Error::StoredFlashTapChanged,
            error => error,
        })?;
        if self.stored_flash_tap(slot)? != *expected {
            return Err(Error::StoredFlashTapChanged);
        }
        self.session
            .replace_small_resource(expected.resource, &data)
            .map_err(Error::StoredFlashTapWrite)?;
        let actual = self
            .stored_flash_tap(slot)
            .map_err(|error| Error::StoredFlashTapVerify(Box::new(error)))?;
        if actual.profile != expected.profile
            || actual.descriptor != expected.descriptor
            || actual.resource != expected.resource
            || actual.data != data
            || actual.status != proposed
            || actual.color != color
        {
            return Err(Error::StoredFlashTapReadback);
        }
        Ok(actual)
    }
}

fn flash_tap_snapshot(
    profile: &ProfileSlot,
    descriptor: &[u8],
    resource: u16,
    data: Vec<u8>,
    properties: &ProfileProperties,
) -> Option<StoredFlashTap> {
    if data.len() > REPORT_BYTES - 8 {
        return None;
    }
    let status = properties.flash_tap?;
    let color = properties
        .indicators
        .iter()
        .find(|entry| entry.indicator == Indicator::FlashTap)?
        .rgb;
    Some(StoredFlashTap {
        profile: profile.clone(),
        status,
        color,
        resource,
        descriptor: descriptor.to_vec(),
        data,
    })
}

fn patch_flash_tap(
    expected: &StoredFlashTap,
    proposed: FlashTapStatus,
    color: [u8; 3],
) -> Result<Vec<u8>, Error> {
    let duplicate_pair = proposed.keys[0] == proposed.keys[1]
        && (proposed.enabled || proposed.keys != expected.status.keys);
    let unsupported_change = proposed
        .keys
        .into_iter()
        .zip(expected.status.keys)
        .any(|(new, old)| new != old && !is_stored_flash_tap_key(new));
    if duplicate_pair || unsupported_change {
        return Err(Error::StoredFlashTapProposal);
    }
    let priority = match proposed.priority {
        FlashTapPriority::Neutral => 0,
        FlashTapPriority::LastKey => 1,
        FlashTapPriority::FirstKey => 2,
    };
    let [red, green, blue] = color;
    let values = [
        [u8::from(proposed.enabled), 0, 0, 0],
        [priority, 0, 0, 0],
        [blue, green, red, 0],
        [proposed.keys[0], 0, 0, 0],
        [proposed.keys[1], 0, 0, 0],
    ];
    let mut updated = expected.data.clone();
    for record in updated[4..].as_chunks_mut::<6>().0 {
        let id = u16::from_le_bytes([record[0], record[1]]);
        if FLASH_TAP_PROPERTY_IDS.contains(&id) {
            record[2..6].copy_from_slice(&values[usize::from(id - 0xfb)]);
        }
    }
    Ok(updated)
}

fn parse_properties(resource: u16, data: &[u8]) -> Result<ProfileProperties, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let [0x3d, 0xd4, count_low, count_high, records @ ..] = data else {
        return Err(invalid());
    };
    if records.len() != 6 * usize::from(u16::from_le_bytes([*count_low, *count_high])) {
        return Err(invalid());
    }
    let mut properties = ProfileProperties::default();
    let mut flash_tap = [None; 5];
    for &[id_low, id_high, blue, green, red, padding] in records.as_chunks::<6>().0 {
        let value = u32::from_le_bytes([blue, green, red, padding]);
        let indicator = match u16::from_le_bytes([id_low, id_high]) {
            0x49 => Indicator::Profile,
            0x5d => Indicator::WinLock,
            0x9e => Indicator::CapsLock,
            0x9f => Indicator::ScrollLock,
            0xcf => Indicator::FnShortcut,
            0xfd => Indicator::FlashTap,
            0x117 => Indicator::RapidTrigger,
            0x4a => {
                if properties.shortcut_mask.replace(value).is_some() {
                    return Err(invalid());
                }
                continue;
            }
            0x6c => {
                if properties.dial_mode_index.replace(value).is_some() {
                    return Err(invalid());
                }
                continue;
            }
            id @ (0xfb | 0xfc | 0xfe | 0xff) => {
                let index = usize::from(id - 0xfb);
                if flash_tap[index].replace(value).is_some() {
                    return Err(invalid());
                }
                continue;
            }
            _ => continue,
        };
        if padding != 0
            || properties
                .indicators
                .iter()
                .any(|entry: &IndicatorColor| entry.indicator == indicator)
        {
            return Err(invalid());
        }
        properties.indicators.push(IndicatorColor {
            indicator,
            rgb: [red, green, blue],
        });
    }
    // The intervening 0xFD is the indicator color, decoded separately.
    if let [
        Some(enabled @ 0..=1),
        Some(priority),
        _,
        Some(one),
        Some(two),
    ] = flash_tap
    {
        properties.flash_tap =
            FlashTapStatus::from_properties(enabled == 1, priority, [one, two]).ok();
    }
    Ok(properties)
}

fn parse_dial_modes(resource: u16, data: &[u8]) -> Result<Vec<DialMode>, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let [0x16, 0x00, count_low, count_high, records @ ..] = data else {
        return Err(invalid());
    };
    let mut records = records;
    let count = usize::from(u16::from_le_bytes([*count_low, *count_high]));
    if count > records.len() / 6 {
        return Err(invalid());
    }
    let mut modes = Vec::with_capacity(count);
    for _ in 0..count {
        let [code, alpha, blue, green, red, actions] =
            *records.first_chunk::<6>().ok_or_else(invalid)?;
        let length = 6 + usize::from(actions) * 6;
        let mut assignments = Vec::with_capacity(usize::from(actions));
        for &[trigger, _, opt_lo, opt_hi, ref_lo, ref_hi] in records
            .get(6..length)
            .ok_or_else(invalid)?
            .as_chunks::<6>()
            .0
        {
            assignments.push(DialAction {
                trigger,
                options: u16::from_le_bytes([opt_lo, opt_hi]),
                resource: u16::from_le_bytes([ref_lo, ref_hi]),
                assignment: None,
            });
        }
        records = records.get(length..).ok_or_else(invalid)?;
        modes.push(DialMode {
            code,
            rgba: [red, green, blue, alpha],
            action_count: actions,
            actions: assignments,
        });
    }
    if !records.is_empty() {
        return Err(invalid());
    }
    Ok(modes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_named_profile_properties_without_treating_other_properties_as_rgb() {
        let data = [
            0x3d, 0xd4, 3, 0, 0x4a, 0, 1, 0, 0, 0, 0xfd, 0, 0, 0xbe, 0xff, 0, 0x6c, 0, 2, 0, 0, 0,
        ];
        let properties = parse_properties(1, &data).unwrap();
        assert_eq!(
            properties.indicators,
            vec![IndicatorColor {
                indicator: Indicator::FlashTap,
                rgb: [255, 190, 0]
            }]
        );
        assert_eq!(properties.shortcut_mask, Some(1));
        assert!(properties.flash_tap.is_none());
        assert_eq!(properties.dial_mode_index, Some(2));
        assert!(parse_properties(1, &data[..15]).is_err());
    }

    #[test]
    fn decodes_complete_saved_flash_tap_separately_from_indicator_color() {
        let mut data = [
            0x3d, 0xd4, 5, 0, 0xff, 0, 7, 0, 0, 0, 0xfb, 0, 1, 0, 0, 0, 0xfd, 0, 0, 0xbe, 0xff, 0,
            0xfe, 0, 4, 0, 0, 0, 0xfc, 0, 2, 0, 0, 0,
        ];
        let properties = parse_properties(1, &data).unwrap();
        let status = properties.flash_tap.unwrap();
        assert!(status.enabled);
        assert_eq!(status.keys, [4, 7]);
        assert_eq!(status.priority, crate::FlashTapPriority::FirstKey);
        assert_eq!(properties.indicators[0].rgb, [255, 190, 0]);

        data[30] = 3;
        let properties = parse_properties(1, &data).unwrap();
        assert!(properties.flash_tap.is_none());
        assert_eq!(properties.indicators[0].rgb, [255, 190, 0]);
    }

    #[test]
    fn flash_tap_color_edit_preserves_an_existing_key_outside_the_picker() {
        let data = vec![
            0x3d, 0xd4, 5, 0, 0xff, 0, 0x3a, 0, 0, 0, 0xfb, 0, 1, 0, 0, 0, 0xfd, 0, 0, 0xbe, 0xff,
            0, 0xfe, 0, 4, 0, 0, 0, 0xfc, 0, 2, 0, 0, 0,
        ];
        let properties = parse_properties(1, &data).unwrap();
        let profile = ProfileSlot {
            slot: 1,
            name: "Test".into(),
            descriptor_resource: 0x6d60,
            primary_actuation_resource: 0x6d61,
        };
        let expected = flash_tap_snapshot(&profile, &[], 1, data.clone(), &properties).unwrap();
        let updated = patch_flash_tap(&expected, expected.status, [1, 2, 3]).unwrap();
        let mut wanted = data;
        wanted[18..21].copy_from_slice(&[3, 2, 1]);
        assert_eq!(updated, wanted);
    }

    #[test]
    fn reads_dial_modes_and_action_records_using_the_declared_count() {
        let data = [
            0x16, 0, 2, 0, 1, 255, 0, 0, 255, 1, 2, 0, 5, 0, 0x24, 0x31, 4, 255, 0, 255, 0, 0,
        ];
        let modes = parse_dial_modes(1, &data).unwrap();
        assert_eq!(
            modes[0],
            DialMode {
                code: 1,
                rgba: [255, 0, 0, 255],
                action_count: 1,
                actions: vec![DialAction {
                    trigger: 2,
                    options: 5,
                    resource: 0x3124,
                    assignment: None
                }]
            }
        );
        assert_eq!(
            modes[1],
            DialMode {
                code: 4,
                rgba: [0, 255, 0, 255],
                action_count: 0,
                actions: vec![]
            }
        );
        assert!(parse_dial_modes(1, &data[..14]).is_err());
    }
}

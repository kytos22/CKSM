use super::{Device, Error, LightingMode, Region, mapper::Map};
use crate::profile_lighting::{
    StaticLightingLayer, StoredLighting, lighting_index, lighting_layer, mapped_lighting_key,
};
use corsair_hid::Transport;
use corsair_protocol::Read;
use serde::{Deserialize, Serialize};

mod advanced_actuation;
mod animated_lighting;
mod lighting_creation;
mod lighting_recovery;
pub use lighting_recovery::LightingRecovery;

pub use advanced_actuation::AdvancedActuationChange;

const INDEX: u16 = 0x000f;
const SLOT_COUNT: usize = 5;
const MAX_DESCRIPTOR_BYTES: u16 = 256;
const MAX_TABLE_BYTES: u16 = 3 + 128 * 3;
const LIVE_RAPID_TRIGGER_RESOURCE: u16 = 0x003a;
const MAX_RAPID_TRIGGER_BYTES: u16 = 1024;
const GAME_MODE_ACTUATION_RESOURCE: u16 = 0x0048;
const GAME_MODE_ACTUATION_BYTES: u16 = 14;
const STATIC_HEADER: [u8; 8] = [0x7e, 0x20, 1, 0, 0, 0, 1, 0xff];
const STATIC_KEYS: usize = 87;
const STATIC_BYTES: u16 = (12 + STATIC_KEYS) as u16;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSlot {
    pub slot: u8,
    pub name: String,
    pub descriptor_resource: u16,
    pub primary_actuation_resource: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActuationEntry {
    pub key_id: u8,
    pub enabled: bool,
    pub tenths_mm: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActuationTable {
    pub profile: ProfileSlot,
    pub entries: Vec<ActuationEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AdvancedActuationTable {
    pub profile: ProfileSlot,
    pub secondary: Option<Vec<ActuationEntry>>,
    pub primary_reset: Option<Vec<ActuationEntry>>,
    pub secondary_reset: Option<Vec<ActuationEntry>>,
    #[serde(skip)]
    descriptor: Vec<u8>,
    #[serde(skip)]
    primary: Vec<u8>,
    #[serde(skip)]
    raw: [Option<Vec<u8>>; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RapidTriggerMode {
    Disabled,
    Enabled,
    Continuous,
}

impl RapidTriggerMode {
    fn from_flags(flags: u8) -> Self {
        match flags & 3 {
            0 => Self::Disabled,
            1 => Self::Enabled,
            _ => Self::Continuous,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActuationThreshold {
    pub enabled: bool,
    pub tenths_mm: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameModeActuation {
    pub primary: ActuationThreshold,
    pub primary_reset: ActuationThreshold,
    pub secondary: ActuationThreshold,
    pub secondary_reset: ActuationThreshold,
    pub rapid_trigger_mode: RapidTriggerMode,
    pub rapid_trigger_deadzone_tenths_mm: u8,
    pub rapid_trigger_press_tenths_mm: u8,
    pub rapid_trigger_release_tenths_mm: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RapidTriggerEntry {
    pub key_id: u8,
    pub mode: RapidTriggerMode,
    pub actuation_tenths_mm: u8,
    pub press_tenths_mm: u8,
    pub release_tenths_mm: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RapidTriggerTable {
    pub profile: Option<ProfileSlot>,
    pub entries: Vec<RapidTriggerEntry>,
    #[serde(skip)]
    resource: u16,
    #[serde(skip)]
    bytes: Vec<u8>,
}

impl RapidTriggerTable {
    /// Checks the onboard slot and both resource addresses, allowing a renamed profile.
    pub fn same_profile_resource(&self, other: &Self) -> bool {
        self.resource == other.resource
            && self
                .profile
                .as_ref()
                .zip(other.profile.as_ref())
                .is_some_and(|(original, current)| {
                    original.slot == current.slot
                        && original.descriptor_resource == current.descriptor_resource
                })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RapidTriggerSource {
    #[default]
    Live,
    Profile(u8),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OnboardColor {
    pub profile: ProfileSlot,
    reference: u16,
    resource: u16,
    bytes: Vec<u8>,
}

impl OnboardColor {
    pub fn color(&self) -> [u8; 3] {
        [self.bytes[10], self.bytes[9], self.bytes[8]]
    }
}

// The actuation table uses the device key IDs documented by OpenLinkHub.
// Most match HID usages, but the modifiers and Fn use Corsair-specific IDs.
const ACTUATION_ALIASES: [(u8, u16); 8] = [
    (0x69, 0xe0),
    (0x6a, 0xe1),
    (0x6b, 0xe2),
    (0x6c, 0xe3),
    (0x6d, 0xe4),
    (0x6e, 0xe5),
    (0x6f, 0xe6),
    (0x7a, 0x409),
];

pub fn iso_actuation_usage(key_id: u8) -> Option<u16> {
    if key_id >= 0xe0 {
        return None;
    }
    let usage = ACTUATION_ALIASES
        .iter()
        .find_map(|&(id, usage)| (id == key_id).then_some(usage))
        .unwrap_or(u16::from(key_id));
    let map = Map::for_region(Region::Iso)?;
    (usage != 0 && map.hid.contains(&usage)).then_some(usage)
}

pub fn iso_actuation_key_id(usage: u16) -> Option<u8> {
    let key_id = ACTUATION_ALIASES
        .iter()
        .find_map(|&(id, mapped)| (mapped == usage).then_some(id))
        .or_else(|| u8::try_from(usage).ok())?;
    (iso_actuation_usage(key_id) == Some(usage)).then_some(key_id)
}

impl ActuationTable {
    /// Validate a saved table before using its metadata or proposing changes.
    pub fn validate(&self) -> Result<(), Error> {
        let profile = &self.profile;
        if !(1..=SLOT_COUNT as u8).contains(&profile.slot) {
            return Err(Error::InvalidSlot(profile.slot));
        }
        let resource = profile.primary_actuation_resource;
        if [0, INDEX, profile.descriptor_resource].contains(&resource)
            || [0, INDEX].contains(&profile.descriptor_resource)
            || !(1..=128).contains(&self.entries.len())
        {
            return Err(Error::MemoryFormat(resource));
        }
        let mut seen = [false; 256];
        for entry in &self.entries {
            if std::mem::replace(&mut seen[usize::from(entry.key_id)], true) {
                return Err(Error::MemoryFormat(resource));
            }
        }
        Ok(())
    }

    /// Canonical wire records in the original order, including unlabelled IDs.
    pub fn primary_bytes(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let mut bytes = vec![0x30, 0, self.entries.len() as u8];
        for entry in &self.entries {
            bytes.extend_from_slice(&[entry.key_id, u8::from(entry.enabled), entry.tenths_mm]);
        }
        Ok(bytes)
    }
}

impl<T: Transport> Device<T> {
    pub fn game_mode_actuation(&mut self) -> Result<GameModeActuation, Error> {
        self.require_onboard_memory()?;
        let data = self
            .session
            .read_resource(GAME_MODE_ACTUATION_RESOURCE, GAME_MODE_ACTUATION_BYTES)?;
        parse_game_mode_actuation(&data)
    }

    /// Edit the dedicated Game Mode actuation block without changing the override switch.
    pub fn set_game_mode_actuation(
        &mut self,
        expected: GameModeActuation,
        proposed: GameModeActuation,
    ) -> Result<GameModeActuation, Error> {
        self.require_onboard_memory()?;
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::GameActuationMode);
        }
        let current_bytes = self
            .session
            .read_resource(GAME_MODE_ACTUATION_RESOURCE, GAME_MODE_ACTUATION_BYTES)?;
        let current = parse_game_mode_actuation(&current_bytes)?;
        if current != expected {
            return Err(Error::GameActuationChanged);
        }
        let proposed_bytes = patch_game_actuation(&current_bytes, current, proposed)?;
        if proposed_bytes == current_bytes {
            return Ok(current);
        }
        self.session
            .replace_small_resource(GAME_MODE_ACTUATION_RESOURCE, &proposed_bytes)
            .map_err(Error::GameActuationWrite)?;
        let actual = self
            .session
            .read_resource(GAME_MODE_ACTUATION_RESOURCE, GAME_MODE_ACTUATION_BYTES)
            .map_err(Error::GameActuationVerify)?;
        if actual != proposed_bytes {
            return Err(Error::GameActuationReadback);
        }
        parse_game_mode_actuation(&actual)
    }

    pub fn profile_slots(&mut self) -> Result<Vec<ProfileSlot>, Error> {
        let index = self.slot_index()?;
        index
            .into_iter()
            .enumerate()
            .map(|(i, resource)| self.read_slot(i as u8 + 1, resource))
            .collect()
    }

    pub(super) fn profile_descriptor_snapshots(
        &mut self,
    ) -> Result<Vec<(ProfileSlot, Vec<u8>)>, Error> {
        self.slot_index()?
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                let bytes = self.session.read_resource(id, MAX_DESCRIPTOR_BYTES)?;
                let profile = parse_descriptor(index as u8 + 1, id, &bytes)?;
                Ok((profile, bytes))
            })
            .collect()
    }

    pub fn active_profile_slot(&mut self) -> Result<u8, Error> {
        self.require_onboard_memory()?;
        self.read_active_profile_slot()
    }

    pub fn select_profile_slot(&mut self, expected: u8, target: u8) -> Result<u8, Error> {
        self.require_onboard_memory()?;
        for slot in [expected, target] {
            if !(1..=SLOT_COUNT as u8).contains(&slot) {
                return Err(Error::InvalidSlot(slot));
            }
        }
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::ProfileMode);
        }
        let active = self.read_active_profile_slot()?;
        if active != expected {
            return Err(Error::ProfileChanged(active));
        }
        if active == target {
            return Ok(active);
        }
        self.session.set_active_profile_index(target - 1)?;
        let active = self.read_active_profile_slot()?;
        if active != target {
            return Err(Error::ProfileReadback(active, target));
        }
        Ok(active)
    }

    fn read_active_profile_slot(&mut self) -> Result<u8, Error> {
        let index = self.session.read(Read::ActiveProfileIndex)?.value();
        if index >= SLOT_COUNT as u32 {
            return Err(Error::ActiveProfileIndex(index));
        }
        Ok(index as u8 + 1)
    }

    pub fn actuation_table(&mut self, slot: u8) -> Result<ActuationTable, Error> {
        let i = slot
            .checked_sub(1)
            .filter(|&i| usize::from(i) < SLOT_COUNT)
            .ok_or(Error::InvalidSlot(slot))?;
        let index = self.slot_index()?;
        let profile = self.read_slot(slot, index[usize::from(i)])?;
        let resource = profile.primary_actuation_resource;
        let data = self.session.read_resource(resource, MAX_TABLE_BYTES)?;
        let entries = parse_actuation(resource, &data)?;
        Ok(ActuationTable { profile, entries })
    }

    /// Save a same-length edit to existing, enabled magnetic key thresholds.
    ///
    /// The expected table must preserve wire order and every record as read from this
    /// device. An error after the write starts requires a fresh read before retrying.
    pub fn set_primary_actuation(
        &mut self,
        expected: &ActuationTable,
        proposed: &ActuationTable,
    ) -> Result<ActuationTable, Error> {
        self.require_onboard_memory()?;
        let expected_bytes = expected.primary_bytes()?;
        let proposed_bytes = proposed.primary_bytes()?;
        if expected.profile != proposed.profile
            || expected.entries.len() != proposed.entries.len()
            || expected
                .entries
                .iter()
                .zip(&proposed.entries)
                .any(|(old, new)| {
                    old.key_id != new.key_id
                        || old.enabled != new.enabled
                        || (old.tenths_mm != new.tenths_mm
                            && (!old.enabled
                                || iso_actuation_usage(old.key_id).is_none()
                                || !(1..=40).contains(&new.tenths_mm)))
                })
        {
            return Err(Error::ActuationProposal);
        }

        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::ActuationMode);
        }
        let slot = expected.profile.slot;
        let resource = expected.profile.primary_actuation_resource;
        self.check_primary_actuation_owner(&expected.profile)?;
        let current = self.session.read_resource(resource, MAX_TABLE_BYTES)?;
        if current != expected_bytes {
            return Err(Error::ActuationChanged);
        }
        if current == proposed_bytes {
            return Ok(expected.clone());
        }

        self.session
            .replace_resource(resource, &proposed_bytes)
            .map_err(Error::ActuationWrite)?;
        let (profile, _) = self
            .stored_descriptor(slot)
            .map_err(|error| Error::ActuationVerify(Box::new(error)))?;
        let actual_bytes = self
            .session
            .read_resource(resource, MAX_TABLE_BYTES)
            .map_err(|error| Error::ActuationVerify(Box::new(error.into())))?;
        if profile != expected.profile || actual_bytes != proposed_bytes {
            return Err(Error::ActuationReadback);
        }
        let entries = parse_actuation(resource, &actual_bytes)?;
        Ok(ActuationTable { profile, entries })
    }

    fn check_primary_actuation_owner(&mut self, expected: &ProfileSlot) -> Result<(), Error> {
        let resource = expected.primary_actuation_resource;
        let descriptors = self.slot_index()?;
        if descriptors.contains(&resource) {
            return Err(Error::ActuationOwnership(expected.slot));
        }
        for (index, descriptor_id) in descriptors.into_iter().enumerate() {
            let slot = index as u8 + 1;
            let data = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(slot, descriptor_id, &data)?;
            if slot == expected.slot && &profile != expected {
                return Err(Error::ActuationChanged);
            }
            // Look for aliases among known and as yet undecoded descriptor references.
            // Skip the name and its length, which are user data.
            let mut references = data[2..30]
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|&(word_index, _)| slot != expected.slot || 2 + 2 * word_index != 24)
                .map(|(_, pair)| pair)
                .chain(data[profile_extension_offset(&data)..].as_chunks::<2>().0);
            if references.any(|pair| *pair == resource.to_le_bytes()) {
                return Err(Error::ActuationOwnership(expected.slot));
            }
        }
        Ok(())
    }

    pub fn rapid_trigger_table(
        &mut self,
        source: RapidTriggerSource,
    ) -> Result<RapidTriggerTable, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::RapidTriggerRegion(self.identity.region));
        }
        let (resource, profile) = if let RapidTriggerSource::Profile(slot) = source {
            let (profile, descriptor) = self.stored_descriptor(slot)?;
            let resource = rapid_trigger_reference(&profile, &descriptor)?;
            (resource, Some(profile))
        } else {
            (LIVE_RAPID_TRIGGER_RESOURCE, None)
        };
        let data = self
            .session
            .read_resource(resource, MAX_RAPID_TRIGGER_BYTES)?;
        let entries = parse_rapid_trigger(resource, &data)?;
        Ok(RapidTriggerTable {
            profile,
            entries,
            resource,
            bytes: data,
        })
    }

    /// Edit one key in an existing onboard Rapid Trigger resource.
    ///
    /// Use a fresh profile snapshot before retrying an unverified write.
    pub fn set_profile_rapid_trigger(
        &mut self,
        expected: &RapidTriggerTable,
        proposed: &RapidTriggerEntry,
    ) -> Result<RapidTriggerTable, Error> {
        self.set_profile_rapid_trigger_keys(expected, std::slice::from_ref(proposed))
    }

    /// Edit several keys in one existing onboard Rapid Trigger resource.
    pub fn set_profile_rapid_trigger_keys(
        &mut self,
        expected: &RapidTriggerTable,
        proposed: &[RapidTriggerEntry],
    ) -> Result<RapidTriggerTable, Error> {
        self.require_onboard_memory()?;
        let profile = expected
            .profile
            .as_ref()
            .ok_or(Error::RapidTriggerProposal)?;
        let resource = expected.resource;
        if [LIVE_RAPID_TRIGGER_RESOURCE, GAME_MODE_ACTUATION_RESOURCE].contains(&resource) {
            return Err(Error::RapidTriggerOwnership(profile.slot));
        }
        let proposed_bytes = patch_rapid_trigger(resource, &expected.bytes, proposed)?;
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::RapidTriggerMode);
        }
        self.check_rapid_trigger_owner(profile, resource)?;
        let source = RapidTriggerSource::Profile(profile.slot);
        let current = self.rapid_trigger_table(source)?;
        if &current != expected {
            return Err(Error::RapidTriggerChanged);
        }
        if current.bytes == proposed_bytes {
            return Ok(current);
        }

        self.session
            .replace_resource(resource, &proposed_bytes)
            .map_err(Error::RapidTriggerWrite)?;
        let actual = self
            .rapid_trigger_table(source)
            .map_err(|error| Error::RapidTriggerVerify(Box::new(error)))?;
        if actual.profile.as_ref() != Some(profile)
            || actual.resource != resource
            || actual.bytes != proposed_bytes
        {
            return Err(Error::RapidTriggerReadback);
        }
        Ok(actual)
    }

    fn check_rapid_trigger_owner(
        &mut self,
        expected: &ProfileSlot,
        resource: u16,
    ) -> Result<(), Error> {
        let descriptors = self.slot_index()?;
        if descriptors.contains(&resource) {
            return Err(Error::RapidTriggerOwnership(expected.slot));
        }
        for (index, descriptor_id) in descriptors.into_iter().enumerate() {
            let slot = index as u8 + 1;
            let data = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(slot, descriptor_id, &data)?;
            let extension = profile_extension_offset(&data);
            if slot == expected.slot
                && (&profile != expected || rapid_trigger_reference(&profile, &data)? != resource)
            {
                return Err(Error::RapidTriggerChanged);
            }
            // Exclude the name and the single reference being edited.
            let fixed = data[2..30].as_chunks::<2>().0.iter();
            let extended = data[extension..]
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|&(word, _)| slot != expected.slot || word != 2)
                .map(|(_, pair)| pair);
            if fixed
                .chain(extended)
                .any(|pair| *pair == resource.to_le_bytes())
            {
                return Err(Error::RapidTriggerOwnership(expected.slot));
            }
        }
        Ok(())
    }

    pub(super) fn stored_descriptor(&mut self, slot: u8) -> Result<(ProfileSlot, Vec<u8>), Error> {
        let i = slot
            .checked_sub(1)
            .filter(|&i| usize::from(i) < SLOT_COUNT)
            .ok_or(Error::InvalidSlot(slot))?;
        let descriptor_id = self.slot_index()?[usize::from(i)];
        let descriptor = self
            .session
            .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
        let profile = parse_descriptor(slot, descriptor_id, &descriptor)?;
        Ok((profile, descriptor))
    }

    pub fn onboard_color(&mut self, slot: u8) -> Result<OnboardColor, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let (reference, resource) = self.lighting_resources(&profile, &descriptor)?;
        let bytes = self.session.read_resource(resource, 512)?;
        validate_static_color(slot, &bytes)?;
        Ok(OnboardColor {
            profile,
            reference,
            resource,
            bytes,
        })
    }

    pub fn stored_lighting(&mut self, slot: u8) -> Result<StoredLighting, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let mut layers = Vec::new();
        let mut index = Vec::new();
        let mut resource_bytes = Vec::new();
        let mut static_layers = Some(Vec::new());
        let mut editable_color = None;
        if let Some(reference) = related_resource(&profile, &descriptor, 12)? {
            index = self.session.read_resource(reference, 260)?;
            let entries = lighting_index(reference, &index)?;
            for (activation_flags, resource) in entries {
                if [
                    0,
                    INDEX,
                    profile.descriptor_resource,
                    profile.primary_actuation_resource,
                    reference,
                ]
                .contains(&resource)
                {
                    return Err(Error::MemoryFormat(reference));
                }
                let bytes = self.session.read_resource(resource, 2048)?;
                layers.push(lighting_layer(resource, activation_flags, &bytes)?);
                if let Some(draft) = &mut static_layers {
                    if activation_flags == 8
                        && let Some(layer) = parse_static_layer(resource, &bytes)
                        && !draft
                            .iter()
                            .any(|entry: &StaticLightingLayer| entry.resource == resource)
                    {
                        draft.push(layer);
                    } else {
                        static_layers = None;
                    }
                }
                // Preserve the writer's exact single-layer index and full-key static format.
                if index.as_slice().first_chunk::<6>() == Some(&[0x69, 0x6c, 1, 0, 8, 0])
                    && validate_static_color(slot, &bytes).is_ok()
                {
                    editable_color = Some(OnboardColor {
                        profile: profile.clone(),
                        reference,
                        resource,
                        bytes: bytes.clone(),
                    });
                }
                resource_bytes.push(bytes);
            }
        }
        Ok(StoredLighting {
            profile,
            layers,
            editable_color,
            descriptor,
            index,
            resource_bytes,
            static_layers: static_layers.filter(|layers| !layers.is_empty()),
        })
    }

    /// Save a size-preserving draft for an existing static lighting stack.
    ///
    /// A failed multi-layer write may have saved earlier layers. Read the slot
    /// again before considering a retry.
    pub fn set_static_lighting(
        &mut self,
        expected: &StoredLighting,
        proposed: &[StaticLightingLayer],
    ) -> Result<StoredLighting, Error> {
        let old_layers = expected
            .editable_static_layers()
            .ok_or(Error::StaticLighting(expected.profile.slot))?;
        if old_layers.len() != proposed.len() {
            return Err(Error::StaticLightingProposal);
        }
        let updated_bytes = old_layers
            .iter()
            .zip(proposed)
            .zip(&expected.resource_bytes)
            .map(|((old, new), bytes)| patch_static_layer(old, new, bytes))
            .collect::<Result<Vec<_>, _>>()?;
        if self.lighting_status()?.mode != LightingMode::Hardware {
            return Err(Error::LightingMode);
        }
        let slot = expected.profile.slot;
        if &self.stored_lighting(slot)? != expected {
            return Err(Error::StaticLightingChanged);
        }
        let updates: Vec<_> = proposed
            .iter()
            .zip(&updated_bytes)
            .zip(&expected.resource_bytes)
            .filter(|&((_, new), old)| new != old)
            .map(|((layer, bytes), _)| (layer.resource, bytes))
            .collect();
        if updates.is_empty() {
            return Ok(expected.clone());
        }
        let targets: Vec<_> = updates.iter().map(|&(resource, _)| resource).collect();
        self.check_lighting_ownership(slot, &targets)?;
        if &self.stored_lighting(slot)? != expected {
            return Err(Error::StaticLightingChanged);
        }
        for (verified, (resource, bytes)) in updates.into_iter().enumerate() {
            self.write_static_layer(resource, bytes).map_err(|error| {
                Error::StaticLightingLayerWrite {
                    resource,
                    verified,
                    source: Box::new(error),
                }
            })?;
        }
        let actual = self
            .stored_lighting(slot)
            .map_err(|error| Error::StaticLightingVerify(Box::new(error)))?;
        if actual.profile != expected.profile
            || actual.descriptor != expected.descriptor
            || actual.index != expected.index
            || actual.resource_bytes != updated_bytes
        {
            return Err(Error::StaticLightingReadback);
        }
        Ok(actual)
    }

    fn write_static_layer(&mut self, resource: u16, bytes: &[u8]) -> Result<(), Error> {
        self.session
            .replace_small_resource(resource, bytes)
            .map_err(Error::StaticLightingWrite)?;
        let actual = self
            .session
            .read_resource(resource, STATIC_BYTES)
            .map_err(|error| Error::StaticLightingVerify(Box::new(error.into())))?;
        if actual != bytes {
            return Err(Error::StaticLightingReadback);
        }
        Ok(())
    }

    fn lighting_resources(
        &mut self,
        profile: &ProfileSlot,
        descriptor: &[u8],
    ) -> Result<(u16, u16), Error> {
        let slot = profile.slot;
        let reference = u16::from_le_bytes([descriptor[12], descriptor[13]]);
        let reserved = [
            0,
            INDEX,
            profile.descriptor_resource,
            profile.primary_actuation_resource,
        ];
        if reserved.contains(&reference) {
            return Err(Error::StaticLighting(slot));
        }
        let wrapper = match self.session.read_resource(reference, 8) {
            Err(corsair_protocol::Error::ResourceSize { .. }) => {
                return Err(Error::StaticLighting(slot));
            }
            result => result?,
        };
        let [0x69, 0x6c, 1, 0, 8, 0, lo, hi] = wrapper.as_slice() else {
            return Err(Error::StaticLighting(slot));
        };
        let resource = u16::from_le_bytes([*lo, *hi]);
        if reserved.contains(&resource) || resource == reference {
            return Err(Error::StaticLighting(slot));
        }
        Ok((reference, resource))
    }

    fn check_lighting_ownership(&mut self, selected: u8, targets: &[u16]) -> Result<(), Error> {
        for (i, descriptor_id) in self.slot_index()?.into_iter().enumerate() {
            let slot = i as u8 + 1;
            let descriptor = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(slot, descriptor_id, &descriptor)?;
            let references = descriptor[2..30].as_chunks::<2>().0.iter().chain(
                descriptor[profile_extension_offset(&descriptor)..]
                    .as_chunks::<2>()
                    .0,
            );
            if targets.contains(&descriptor_id)
                || references
                    .map(|&word| u16::from_le_bytes(word))
                    .any(|reference| targets.contains(&reference))
            {
                return Err(Error::StaticLightingShared(slot));
            }
            let reference = related_resource(&profile, &descriptor, 12)
                .map_err(|_| Error::StaticLightingUnverified(slot))?
                .ok_or(Error::StaticLightingUnverified(slot))?;
            let index = self.session.read_resource(reference, 260)?;
            let entries = lighting_index(reference, &index)
                .map_err(|_| Error::StaticLightingUnverified(slot))?;
            for (_, resource) in entries {
                if slot != selected && targets.contains(&resource) {
                    return Err(Error::StaticLightingShared(slot));
                }
            }
        }
        Ok(())
    }

    pub fn set_onboard_color(
        &mut self,
        expected: &OnboardColor,
        rgb: [u8; 3],
    ) -> Result<OnboardColor, Error> {
        if self.lighting_status()?.mode != LightingMode::Hardware {
            return Err(Error::LightingMode);
        }
        let current = self.onboard_color(expected.profile.slot)?;
        if &current != expected {
            return Err(Error::StaticLightingChanged);
        }
        if current.color() == rgb {
            return Ok(current);
        }
        self.check_lighting_ownership(current.profile.slot, &[current.resource])?;
        let mut proposed = self.onboard_color(expected.profile.slot)?;
        if proposed != current {
            return Err(Error::StaticLightingChanged);
        }
        proposed.bytes[8..11].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
        self.session
            .replace_small_resource(proposed.resource, &proposed.bytes)
            .map_err(Error::StaticLightingWrite)?;
        let readback = self
            .onboard_color(expected.profile.slot)
            .map_err(|error| Error::StaticLightingVerify(Box::new(error)))?;
        if readback != proposed {
            return Err(Error::StaticLightingReadback);
        }
        Ok(readback)
    }

    /// Apply a base-color draft to the same lighting snapshot inspected by the editor.
    pub fn set_stored_base_color(
        &mut self,
        expected: &StoredLighting,
        rgb: [u8; 3],
    ) -> Result<StoredLighting, Error> {
        let slot = expected.profile.slot;
        let base = expected
            .editable_color()
            .ok_or(Error::StaticLighting(slot))?;
        if self.stored_lighting(slot)? != *expected {
            return Err(Error::StaticLightingChanged);
        }
        let color = self.set_onboard_color(base, rgb)?;
        let verified = self
            .stored_lighting(slot)
            .map_err(|error| Error::StaticLightingVerify(Box::new(error)))?;
        if verified.editable_color() != Some(&color) {
            return Err(Error::StaticLightingReadback);
        }
        Ok(verified)
    }

    fn slot_index(&mut self) -> Result<[u16; SLOT_COUNT], Error> {
        self.require_onboard_memory()?;
        let data = self
            .session
            .read_resource(INDEX, 4 + SLOT_COUNT as u16 * 2)?;
        parse_index(&data)
    }

    pub(super) fn check_profile_setting_ownership(
        &mut self,
        expected: &ProfileSlot,
        expected_descriptor: &[u8],
        resource: u16,
        offset: usize,
    ) -> Result<(), Error> {
        let descriptors = self.slot_index()?;
        if let Some(position) = descriptors.iter().position(|&id| id == resource) {
            return Err(Error::StoredSettingsShared(position as u8 + 1));
        }
        for (index, descriptor_id) in descriptors.into_iter().enumerate() {
            let slot = index as u8 + 1;
            let data = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(slot, descriptor_id, &data)?;
            if slot == expected.slot
                && (&profile != expected
                    || data != expected_descriptor
                    || related_resource(&profile, &data, offset)? != Some(resource))
            {
                return Err(Error::StoredSettingsChanged);
            }
            // Exclude the name and the single descriptor reference being edited.
            let mut references = data[2..30]
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|&(word, _)| slot != expected.slot || 2 + 2 * word != offset)
                .map(|(_, pair)| pair)
                .chain(data[profile_extension_offset(&data)..].as_chunks::<2>().0);
            if references.any(|pair| *pair == resource.to_le_bytes()) {
                return Err(Error::StoredSettingsShared(slot));
            }
        }
        Ok(())
    }

    pub(super) fn require_onboard_memory(&self) -> Result<(), Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::MemoryRegion(self.identity.region));
        }
        Ok(())
    }

    fn read_slot(&mut self, slot: u8, resource: u16) -> Result<ProfileSlot, Error> {
        let data = self.session.read_resource(resource, MAX_DESCRIPTOR_BYTES)?;
        parse_descriptor(slot, resource, &data)
    }
}

fn parse_static_layer(resource: u16, bytes: &[u8]) -> Option<StaticLightingLayer> {
    let &[
        0x7e,
        0x20,
        1,
        0,
        0,
        0,
        1,
        0xff,
        b,
        g,
        r,
        count,
        ref keys @ ..,
    ] = bytes
    else {
        return None;
    };
    if keys.len() != usize::from(count)
        || !(1..=STATIC_KEYS).contains(&keys.len())
        || !valid_static_keys(keys)
    {
        return None;
    }
    Some(StaticLightingLayer {
        resource,
        rgb: [r, g, b],
        key_ids: keys.to_vec(),
    })
}

fn valid_static_keys(keys: &[u8]) -> bool {
    let mut seen = [false; 256];
    keys.iter().all(|&key| {
        // The captured full-board RGB layer contains two extra device controls.
        // Their wire IDs are safe to preserve, but the GUI does not map them.
        (mapped_lighting_key(key) || matches!(key, 0x7c | 0x82))
            && !std::mem::replace(&mut seen[usize::from(key)], true)
    })
}

fn patch_static_layer(
    old: &StaticLightingLayer,
    new: &StaticLightingLayer,
    bytes: &[u8],
) -> Result<Vec<u8>, Error> {
    if old.resource != new.resource
        || old.key_ids.len() != new.key_ids.len()
        || !valid_static_keys(&new.key_ids)
        || [0x7c, 0x82]
            .into_iter()
            .any(|key| old.key_ids.contains(&key) != new.key_ids.contains(&key))
    {
        return Err(Error::StaticLightingProposal);
    }
    let mut updated = bytes.to_vec();
    let [r, g, b] = new.rgb;
    updated[8..11].copy_from_slice(&[b, g, r]);
    let replaced = updated[12..]
        .iter_mut()
        .filter(|key| !new.key_ids.contains(key));
    let added = new.key_ids.iter().filter(|key| !old.key_ids.contains(key));
    for (wire_key, new_key) in replaced.zip(added) {
        *wire_key = *new_key;
    }
    Ok(updated)
}

fn validate_static_color(slot: u8, bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() != STATIC_BYTES as usize
        || bytes[..8] != STATIC_HEADER
        || usize::from(bytes[11]) != STATIC_KEYS
    {
        return Err(Error::StaticLighting(slot));
    }
    let mut keys = [false; 256];
    if bytes[12..]
        .iter()
        .any(|&key| key == 0 || std::mem::replace(&mut keys[usize::from(key)], true))
    {
        return Err(Error::StaticLighting(slot));
    }
    Ok(())
}

fn parse_index(data: &[u8]) -> Result<[u16; SLOT_COUNT], Error> {
    let [0x13, 0x00, 5, 0, resources @ ..] = data else {
        return Err(Error::MemoryFormat(INDEX));
    };
    let bytes: [u8; SLOT_COUNT * 2] = resources
        .try_into()
        .map_err(|_| Error::MemoryFormat(INDEX))?;
    let slots = std::array::from_fn(|i| u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]));
    if slots
        .iter()
        .enumerate()
        .any(|(i, &resource)| resource == 0 || resource == INDEX || slots[..i].contains(&resource))
    {
        return Err(Error::MemoryFormat(INDEX));
    }
    Ok(slots)
}

fn parse_descriptor(slot: u8, resource: u16, data: &[u8]) -> Result<ProfileSlot, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let [0x1e, 0xf1, ..] = data else {
        return Err(invalid());
    };
    let descriptor = data.get(..32).ok_or_else(invalid)?;
    let primary_actuation_resource = u16::from_le_bytes([descriptor[24], descriptor[25]]);
    if [0, INDEX, resource].contains(&primary_actuation_resource) {
        return Err(invalid());
    }
    let name_len = usize::from(u16::from_le_bytes([descriptor[30], descriptor[31]]));
    let name_end = 32 + name_len;
    let name = data.get(32..name_end).ok_or_else(invalid)?;
    if data.get(name_end) != Some(&0) || name.contains(&0) {
        return Err(invalid());
    }
    Ok(ProfileSlot {
        slot,
        name: String::from_utf8_lossy(name).into_owned(),
        descriptor_resource: resource,
        primary_actuation_resource,
    })
}

fn parse_actuation(resource: u16, data: &[u8]) -> Result<Vec<ActuationEntry>, Error> {
    let [0x30, 0x00, count, payload @ ..] = data else {
        return Err(Error::MemoryFormat(resource));
    };
    if !(1..=128).contains(count) || payload.len() != usize::from(*count) * 3 {
        return Err(Error::MemoryFormat(resource));
    }
    let mut seen = [false; 256];
    payload
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[key_id, flag, tenths_mm]| {
            if flag > 1 || std::mem::replace(&mut seen[usize::from(key_id)], true) {
                return Err(Error::MemoryFormat(resource));
            }
            Ok(ActuationEntry {
                key_id,
                enabled: flag == 1,
                tenths_mm,
            })
        })
        .collect()
}

fn rapid_trigger_reference(profile: &ProfileSlot, descriptor: &[u8]) -> Result<u16, Error> {
    related_resource(
        profile,
        descriptor,
        profile_extension_offset(descriptor) + 4,
    )?
    .ok_or(Error::RapidTriggerMissing(profile.slot))
}

pub(super) fn profile_extension_offset(descriptor: &[u8]) -> usize {
    // The name and its terminator precede the two reset IDs and the Rapid Trigger ID.
    33 + usize::from(u16::from_le_bytes([descriptor[30], descriptor[31]]))
}

pub(super) fn related_resource(
    profile: &ProfileSlot,
    descriptor: &[u8],
    offset: usize,
) -> Result<Option<u16>, Error> {
    let reference = descriptor
        .get(offset..offset + 2)
        .map_or(0, |pair| u16::from_le_bytes([pair[0], pair[1]]));
    if reference == 0 {
        return Ok(None);
    }
    if [
        INDEX,
        profile.descriptor_resource,
        profile.primary_actuation_resource,
    ]
    .contains(&reference)
    {
        return Err(Error::MemoryFormat(profile.descriptor_resource));
    }
    Ok(Some(reference))
}

fn parse_game_mode_actuation(data: &[u8]) -> Result<GameModeActuation, Error> {
    let invalid = || Error::MemoryFormat(GAME_MODE_ACTUATION_RESOURCE);
    let (
        [
            [0x63, 0],
            primary,
            primary_reset,
            secondary,
            secondary_reset,
            [rt_mode, deadzone @ 0..=40],
            [press @ 0..=40, release @ 0..=40],
        ],
        [],
    ) = data.as_chunks::<2>()
    else {
        return Err(invalid());
    };
    let threshold = |&[flag, tenths_mm]: &[u8; 2]| {
        // The firmware returns 0 for disabled. Web Hub encodes disabled as 2.
        if flag > 2 || tenths_mm > 40 {
            return Err(invalid());
        }
        Ok(ActuationThreshold {
            enabled: flag == 1,
            tenths_mm,
        })
    };
    Ok(GameModeActuation {
        primary: threshold(primary)?,
        primary_reset: threshold(primary_reset)?,
        secondary: threshold(secondary)?,
        secondary_reset: threshold(secondary_reset)?,
        rapid_trigger_mode: RapidTriggerMode::from_flags(*rt_mode),
        rapid_trigger_deadzone_tenths_mm: *deadzone,
        rapid_trigger_press_tenths_mm: *press,
        rapid_trigger_release_tenths_mm: *release,
    })
}

fn patch_game_actuation(
    bytes: &[u8],
    current: GameModeActuation,
    proposed: GameModeActuation,
) -> Result<Vec<u8>, Error> {
    let mut updated = bytes.to_vec();
    for (index, (old, new)) in [
        (current.primary, proposed.primary),
        (current.primary_reset, proposed.primary_reset),
        (current.secondary, proposed.secondary),
        (current.secondary_reset, proposed.secondary_reset),
    ]
    .into_iter()
    .enumerate()
    {
        let is_actuation = index % 2 == 0;
        let changed_distance = new.tenths_mm != old.tenths_mm;
        if (changed_distance || new.enabled && !old.enabled)
            && (new.tenths_mm > 40 || is_actuation && new.tenths_mm == 0)
        {
            return Err(Error::GameActuationProposal);
        }
        let offset = 2 + 2 * index;
        if new.enabled != old.enabled {
            updated[offset] = if new.enabled { 1 } else { 2 };
        }
        updated[offset + 1] = new.tenths_mm;
    }
    if current.rapid_trigger_mode != proposed.rapid_trigger_mode {
        let flags = match proposed.rapid_trigger_mode {
            RapidTriggerMode::Disabled => 0,
            RapidTriggerMode::Enabled => 1,
            RapidTriggerMode::Continuous => 3,
        };
        updated[10] = (updated[10] & !3) | flags;
    }
    let mode_activated = current.rapid_trigger_mode == RapidTriggerMode::Disabled
        && proposed.rapid_trigger_mode != RapidTriggerMode::Disabled;
    for (index, old, new, max) in [
        (
            11,
            current.rapid_trigger_deadzone_tenths_mm,
            proposed.rapid_trigger_deadzone_tenths_mm,
            40,
        ),
        (
            12,
            current.rapid_trigger_press_tenths_mm,
            proposed.rapid_trigger_press_tenths_mm,
            10,
        ),
        (
            13,
            current.rapid_trigger_release_tenths_mm,
            proposed.rapid_trigger_release_tenths_mm,
            10,
        ),
    ] {
        if (old != new || mode_activated) && !(1..=max).contains(&new) {
            return Err(Error::GameActuationProposal);
        }
        updated[index] = new;
    }
    Ok(updated)
}

fn patch_rapid_trigger(
    resource: u16,
    data: &[u8],
    proposed: &[RapidTriggerEntry],
) -> Result<Vec<u8>, Error> {
    let entries = parse_rapid_trigger(resource, data)?;
    if proposed.is_empty() {
        return Err(Error::RapidTriggerProposal);
    }
    let mut bytes = data.to_vec();
    let mut seen = [false; 256];
    for new in proposed {
        let index = entries
            .iter()
            .position(|entry| entry.key_id == new.key_id)
            .ok_or(Error::RapidTriggerProposal)?;
        let old = &entries[index];
        if std::mem::replace(&mut seen[usize::from(new.key_id)], true)
            || iso_actuation_usage(new.key_id).is_none()
            || new.actuation_tenths_mm != old.actuation_tenths_mm
            || (new.press_tenths_mm != old.press_tenths_mm
                && !(1..=10).contains(&new.press_tenths_mm))
            || (new.release_tenths_mm != old.release_tenths_mm
                && !(1..=10).contains(&new.release_tenths_mm))
        {
            return Err(Error::RapidTriggerProposal);
        }
        let offset = 3 + index * 5;
        if new.mode != old.mode {
            let flags = match new.mode {
                RapidTriggerMode::Disabled => 0,
                RapidTriggerMode::Enabled => 1,
                RapidTriggerMode::Continuous => 3,
            };
            bytes[offset + 1] = (bytes[offset + 1] & !3) | flags;
        }
        bytes[offset + 3] = new.press_tenths_mm;
        bytes[offset + 4] = new.release_tenths_mm;
    }
    Ok(bytes)
}

fn parse_rapid_trigger(resource: u16, data: &[u8]) -> Result<Vec<RapidTriggerEntry>, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let [0x36, 0x00, count @ 1..=128, payload @ ..] = data else {
        return Err(invalid());
    };
    // The volatile resource reserves more bytes than its declared records.
    let records = payload.get(..usize::from(*count) * 5).ok_or_else(invalid)?;
    let mut seen = [false; 256];
    records
        .as_chunks::<5>()
        .0
        .iter()
        .map(|&[key_id, flags, actuation, press, release]| {
            if std::mem::replace(&mut seen[usize::from(key_id)], true) {
                return Err(invalid());
            }
            Ok(RapidTriggerEntry {
                key_id,
                mode: RapidTriggerMode::from_flags(flags),
                actuation_tenths_mm: actuation,
                press_tenths_mm: press,
                release_tenths_mm: release,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identity, KNOWN_FIRMWARE, PID, VID};
    use corsair_protocol::{REPORT_BYTES, Read, Session};
    use std::{
        collections::{BTreeMap, VecDeque},
        time::Duration,
    };

    struct ActiveProfileScript(VecDeque<([u8; 6], u32)>);

    impl Transport for ActiveProfileScript {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            let (expected, value) = self.0.pop_front().expect("unexpected profile request");
            assert_eq!(request.len(), REPORT_BYTES);
            assert_eq!(request[..6], expected);
            assert!(request[6..].iter().all(|&byte| byte == 0));
            reply[2] = request[2];
            reply[4..8].copy_from_slice(&value.to_le_bytes());
            Ok(())
        }
    }

    fn profile_device(
        requests: impl IntoIterator<Item = ([u8; 6], u32)>,
    ) -> Device<ActiveProfileScript> {
        Device {
            session: Session::new(ActiveProfileScript(requests.into_iter().collect())),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    const READ_MODE: [u8; 6] = [0, 8, 2, 0x03, 0, 0];
    const READ_ACTIVE: [u8; 6] = [0, 8, 2, 0x6e, 0, 0];
    const SET_SLOT_FIVE: [u8; 6] = [0, 8, 1, 0x6e, 0, 4];

    #[test]
    fn selects_only_the_requested_one_based_slot_and_checks_readback() {
        let requests = [(READ_MODE, 1), (READ_ACTIVE, 0), (SET_SLOT_FIVE, 0)];
        let mut device = profile_device(requests.into_iter().chain([(READ_ACTIVE, 4)]));
        assert_eq!(device.select_profile_slot(1, 5).unwrap(), 5);

        let mut device = profile_device(requests.into_iter().chain([(READ_ACTIVE, 2)]));
        assert!(matches!(
            device.select_profile_slot(1, 5),
            Err(Error::ProfileReadback(3, 5))
        ));
    }

    #[test]
    fn profile_selection_does_not_write_for_invalid_stale_or_unchanged_requests() {
        let mut device = profile_device([]);
        assert!(matches!(
            device.select_profile_slot(1, 0),
            Err(Error::InvalidSlot(0))
        ));
        assert!(matches!(
            device.select_profile_slot(6, 1),
            Err(Error::InvalidSlot(6))
        ));

        let mut device = profile_device([(READ_MODE, 2)]);
        assert!(matches!(
            device.select_profile_slot(1, 5),
            Err(Error::ProfileMode)
        ));

        let mut device = profile_device([(READ_MODE, 1), (READ_ACTIVE, 1)]);
        assert!(matches!(
            device.select_profile_slot(1, 5),
            Err(Error::ProfileChanged(2))
        ));

        let mut device = profile_device([(READ_MODE, 1), (READ_ACTIVE, 4)]);
        assert_eq!(device.select_profile_slot(5, 5).unwrap(), 5);
    }

    #[test]
    fn active_profile_read_checks_supported_identity_and_index() {
        let mut device = profile_device([]);
        device.identity.firmware.build += 1;
        assert!(matches!(
            device.active_profile_slot(),
            Err(Error::Firmware(_))
        ));

        let mut device = profile_device([(READ_ACTIVE, 5), (READ_ACTIVE, 0)]);
        assert!(matches!(
            device.active_profile_slot(),
            Err(Error::ActiveProfileIndex(5))
        ));
        assert_eq!(device.active_profile_slot().unwrap(), 1);
    }

    #[derive(Default)]
    struct ProfileMemory {
        resources: BTreeMap<u16, Vec<u8>>,
        opened: u16,
        cursor: usize,
        corrupt_actuation_readback: bool,
        corrupt_static_layer: Option<u16>,
        host_mode: bool,
    }

    impl Transport for ProfileMemory {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            reply[2] = request[2];
            if request == Read::DeviceMode.report() {
                reply[4] = if self.host_mode { 2 } else { 1 };
            } else if request == Read::Brightness.report() {
                reply[4..8].copy_from_slice(&800u32.to_le_bytes());
            } else {
                match request[2..6] {
                    [0x0d, 0 | 2, lo, hi] => {
                        self.opened = u16::from_le_bytes([lo, hi]);
                        self.cursor = 0;
                    }
                    [0x09, 0 | 2, ..] => {
                        let size = self.resources[&self.opened].len() as u32;
                        reply[6..10].copy_from_slice(&size.to_le_bytes());
                    }
                    [0x08, 0, ..] => {
                        let data = &self.resources[&self.opened];
                        let count = (data.len() - self.cursor).min(reply.len() - 4);
                        reply[4..4 + count]
                            .copy_from_slice(&data[self.cursor..self.cursor + count]);
                        self.cursor += count;
                    }
                    [0x06, 2, ..] => {
                        assert!(matches!(
                            self.opened,
                            GAME_MODE_ACTUATION_RESOURCE
                                | 0x3304
                                | 0x3305
                                | 0x6d67
                                | 0x6d94
                                | 0x6d69
                                | 0x6da0
                        ));
                        let data = self.resources.get_mut(&self.opened).unwrap();
                        let len = u32::from_le_bytes(request[4..8].try_into().unwrap()) as usize;
                        if self.opened == 0x6d94 {
                            data.resize(len, 0);
                        } else {
                            assert_eq!(len, data.len());
                        }
                        self.cursor = data.len().min(request.len() - 8);
                        data[..self.cursor].copy_from_slice(&request[8..8 + self.cursor]);
                        if self.corrupt_static_layer == Some(self.opened) {
                            data[8] ^= 1;
                        }
                    }
                    [0x07, 2, ..] => {
                        assert!(matches!(self.opened, 0x6d69 | 0x6da0));
                        let data = self.resources.get_mut(&self.opened).unwrap();
                        assert_eq!(self.cursor, 249);
                        let end = 4 + data.len() - self.cursor;
                        data[self.cursor..].copy_from_slice(&request[4..end]);
                        if self.corrupt_actuation_readback {
                            data[5] ^= 1;
                        }
                    }
                    [0x05, 0x01, 0 | 2, ..] => self.opened = 0,
                    _ => panic!("unexpected request: {:?}", &request[..8]),
                }
            }
            Ok(())
        }
    }

    fn primary_actuation_device(
        shared: bool,
        corrupt_actuation_readback: bool,
    ) -> Device<ProfileMemory> {
        let mut memory = ProfileMemory {
            corrupt_actuation_readback,
            ..Default::default()
        };
        let mut index = vec![0x13, 0, 5, 0];
        for i in 0..SLOT_COUNT as u16 {
            let descriptor_id = 0x6d60 + i;
            index.extend(descriptor_id.to_le_bytes());
            let primary = if shared && i == 1 { 0x6d69 } else { 0x6d69 + i };
            let mut descriptor = vec![0; 33];
            descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
            descriptor[24..26].copy_from_slice(&primary.to_le_bytes());
            descriptor.extend_from_slice(&[0; 4]);
            let rapid_trigger = if shared && i == 1 { 0x6da0 } else { 0x6da0 + i };
            descriptor.extend_from_slice(&rapid_trigger.to_le_bytes());
            memory.resources.insert(descriptor_id, descriptor);
        }
        memory.resources.insert(INDEX, index);
        let mut table = vec![0x30, 0, 128];
        // Reverse the order and put W in the second block, as in the native trial.
        for id in (0..128).rev().filter(|&id| id != 0x1a).chain([0x1a]) {
            table.extend([id, u8::from(id != 0x7f), 20]);
        }
        memory.resources.insert(0x6d69, table);
        let mut rapid_trigger = vec![0x36, 0, 2, 0x04, 0, 20, 10, 10, 0x1a, 0x80, 20, 10, 10];
        rapid_trigger.resize(343, 0xa5);
        memory.resources.insert(0x6da0, rapid_trigger.clone());
        memory
            .resources
            .insert(LIVE_RAPID_TRIGGER_RESOURCE, rapid_trigger);
        Device {
            session: Session::new(memory),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    #[test]
    fn saves_primary_actuation_in_place_and_rejects_stale_tables() {
        let mut device = primary_actuation_device(false, false);
        let expected = device.actuation_table(1).unwrap();
        let mut proposed = expected.clone();
        proposed.entries.last_mut().unwrap().tenths_mm = 19;
        assert_eq!(
            device.set_primary_actuation(&expected, &proposed).unwrap(),
            proposed
        );
        assert!(matches!(
            device.set_primary_actuation(&expected, &proposed),
            Err(Error::ActuationChanged)
        ));
        assert_eq!(device.actuation_table(1).unwrap(), proposed);
    }

    #[test]
    fn refuses_shared_resources_and_changes_to_unmapped_records() {
        let mut device = primary_actuation_device(true, false);
        let expected = device.actuation_table(1).unwrap();
        let mut proposed = expected.clone();
        proposed.entries.last_mut().unwrap().tenths_mm = 19;
        assert!(matches!(
            device.set_primary_actuation(&expected, &proposed),
            Err(Error::ActuationOwnership(1))
        ));
        proposed.entries[0].tenths_mm = 19;
        assert!(matches!(
            device.set_primary_actuation(&expected, &proposed),
            Err(Error::ActuationProposal)
        ));
        assert_eq!(device.actuation_table(1).unwrap(), expected);
    }

    #[test]
    fn rejects_readback_with_an_unrelated_byte_changed() {
        let mut device = primary_actuation_device(false, true);
        let expected = device.actuation_table(1).unwrap();
        let mut proposed = expected.clone();
        proposed.entries.last_mut().unwrap().tenths_mm = 19;
        assert!(matches!(
            device.set_primary_actuation(&expected, &proposed),
            Err(Error::ActuationReadback)
        ));
    }

    #[test]
    fn reads_live_and_saved_rapid_trigger_from_their_actual_resources() {
        let mut memory = ProfileMemory::default();
        let mut index = vec![0x13, 0, 5, 0];
        for id in 0x1100_u16..0x1105 {
            index.extend(id.to_le_bytes());
        }
        memory.resources.insert(INDEX, index);
        let mut descriptor = vec![0; 32];
        descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
        descriptor[24..26].copy_from_slice(&0x4401_u16.to_le_bytes());
        descriptor[30] = 4;
        descriptor.extend_from_slice(b"Test\0");
        descriptor[26..28].copy_from_slice(&0x4402_u16.to_le_bytes());
        descriptor.extend_from_slice(&[0x03, 0x44, 0x04, 0x44, 0x22, 0x33]);
        memory.resources.insert(0x1100, descriptor);
        memory.resources.insert(
            LIVE_RAPID_TRIGGER_RESOURCE,
            vec![0x36, 0, 1, 0x1a, 0, 20, 10, 10, 0xff, 0xff],
        );
        memory
            .resources
            .insert(0x3322, vec![0x36, 0, 1, 0x1a, 2, 19, 3, 5]);
        for (resource, flag, value) in [
            (0x4401, 1, 20),
            (0x4402, 1, 34),
            (0x4403, 0, 18),
            (0x4404, 1, 31),
        ] {
            memory
                .resources
                .insert(resource, vec![0x30, 0, 1, 0x1a, flag, value]);
        }
        let mut device = Device {
            session: Session::new(memory),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        };
        let live = device
            .rapid_trigger_table(RapidTriggerSource::Live)
            .unwrap();
        assert!(live.profile.is_none());
        assert_eq!(live.entries[0].mode, RapidTriggerMode::Disabled);
        assert_eq!(live.entries[0].actuation_tenths_mm, 20);
        let saved = device
            .rapid_trigger_table(RapidTriggerSource::Profile(1))
            .unwrap();
        assert_eq!(saved.profile.unwrap().name, "Test");
        assert_eq!(
            saved.entries[0],
            RapidTriggerEntry {
                key_id: 0x1a,
                mode: RapidTriggerMode::Continuous,
                actuation_tenths_mm: 19,
                press_tenths_mm: 3,
                release_tenths_mm: 5,
            }
        );
        let advanced = device.advanced_actuation(1).unwrap();
        assert_eq!(advanced.secondary.unwrap()[0].tenths_mm, 34);
        assert!(!advanced.primary_reset.unwrap()[0].enabled);
        assert_eq!(advanced.secondary_reset.unwrap()[0].tenths_mm, 31);
    }

    #[test]
    fn saves_flash_tap_to_the_exact_existing_property_map() {
        let mut device = flash_tap_device(false, false, false);
        let mut settings = device.stored_profile_settings(1).unwrap();
        let expected = settings.editable_flash_tap().unwrap().clone();
        assert_eq!(expected.color, [0xff, 0xbe, 0]);
        assert_eq!(expected.status.keys, [4, 7]);
        let old_map = device.session.read_resource(0x6d67, 82).unwrap();
        let proposed = crate::FlashTapStatus {
            enabled: true,
            priority: crate::FlashTapPriority::FirstKey,
            keys: [0x1a, 0x52],
        };
        let saved = device
            .set_stored_flash_tap(&expected, proposed, [1, 2, 3])
            .unwrap();
        let mut expected_map = old_map;
        expected_map[52..].copy_from_slice(&[
            0xfb, 0, 1, 0, 0, 0, 0xfc, 0, 2, 0, 0, 0, 0xfd, 0, 3, 2, 1, 0, 0xfe, 0, 0x1a, 0, 0, 0,
            0xff, 0, 0x52, 0, 0, 0,
        ]);
        assert_eq!(
            device.session.read_resource(0x6d67, 82).unwrap(),
            expected_map
        );
        settings.update_verified_flash_tap(saved.clone());
        assert_eq!(settings, device.stored_profile_settings(1).unwrap());
        assert!(matches!(
            device.set_stored_flash_tap(&expected, proposed, [1, 2, 3]),
            Err(Error::StoredFlashTapChanged)
        ));
        let disabled = crate::FlashTapStatus {
            enabled: false,
            ..proposed
        };
        let saved = device
            .set_stored_flash_tap(&saved, disabled, [1, 2, 3])
            .unwrap();
        assert_eq!(saved.status, disabled);
        expected_map[54] = 0;
        assert_eq!(
            device.session.read_resource(0x6d67, 82).unwrap(),
            expected_map
        );
    }

    #[test]
    fn refuses_unsupported_flash_tap_keys_shared_maps_and_host_mode() {
        let mut shared = flash_tap_device(true, false, false);
        let expected = shared.stored_flash_tap(1).unwrap();
        let mut proposed = expected.status;
        proposed.enabled = true;
        proposed.keys = [4, 4];
        assert!(matches!(
            shared.set_stored_flash_tap(&expected, proposed, expected.color),
            Err(Error::StoredFlashTapProposal)
        ));
        proposed.keys = [4, 0xe0];
        assert!(matches!(
            shared.set_stored_flash_tap(&expected, proposed, expected.color),
            Err(Error::StoredFlashTapProposal)
        ));
        proposed.keys = [4, 7];
        assert!(matches!(
            shared.set_stored_flash_tap(&expected, proposed, expected.color),
            Err(Error::StoredFlashTapShared(2))
        ));
        let mut host = flash_tap_device(false, true, false);
        assert!(matches!(
            host.set_stored_flash_tap(&expected, proposed, expected.color),
            Err(Error::StoredFlashTapMode)
        ));
        assert_eq!(shared.stored_flash_tap(1).unwrap(), expected);
        assert_eq!(host.stored_flash_tap(1).unwrap(), expected);
    }

    #[test]
    fn rejects_flash_tap_readback_if_an_unrelated_field_changed() {
        let mut device = flash_tap_device(false, false, true);
        let expected = device.stored_flash_tap(1).unwrap();
        let proposed = crate::FlashTapStatus {
            enabled: true,
            ..expected.status
        };
        assert!(matches!(
            device.set_stored_flash_tap(&expected, proposed, expected.color),
            Err(Error::StoredFlashTapReadback)
        ));
    }

    fn flash_tap_device(
        shared: bool,
        host_mode: bool,
        corrupt_readback: bool,
    ) -> Device<ProfileMemory> {
        let mut memory = ProfileMemory {
            corrupt_static_layer: corrupt_readback.then_some(0x6d67),
            host_mode,
            ..Default::default()
        };
        let mut index = vec![0x13, 0, 5, 0];
        for i in 0..SLOT_COUNT as u16 {
            let descriptor_id = 0x6d60 + i;
            index.extend(descriptor_id.to_le_bytes());
            let mut descriptor = vec![0; 33];
            descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
            let properties = if shared && i == 1 { 0x6d67 } else { 0x6d67 + i };
            descriptor[8..10].copy_from_slice(&properties.to_le_bytes());
            descriptor[18..20].copy_from_slice(&(0x6d94 + i).to_le_bytes());
            descriptor[24..26].copy_from_slice(&0x6da0_u16.to_le_bytes());
            memory.resources.insert(descriptor_id, descriptor);
        }
        memory.resources.insert(INDEX, index);
        let capture = concat!(
            "3dd40d005c00ffffff00490000beff004a00010000006c00000000009e000000ff00",
            "9f000000ff00a1000000ff00cf00ffffff00fb0000000000fc0001000000fd0000beff00",
            "fe0004000000ff0007000000"
        );
        let bytes = (0..capture.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&capture[index..index + 2], 16).unwrap())
            .collect();
        memory.resources.insert(0x6d67, bytes);
        memory.resources.insert(
            0x6d94,
            vec![
                0x16, 0, 3, 0, 13, 0xff, 0xff, 0xff, 0xff, 0, 1, 0xff, 0, 0, 0xff, 0, 4, 0xff, 0,
                0xff, 0, 0,
            ],
        );
        Device {
            session: Session::new(memory),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    #[test]
    fn writes_only_known_indicator_mask_and_existing_dial_records() {
        let mut device = flash_tap_device(false, false, false);
        let expected = device.stored_profile_settings(1).unwrap();
        let mut draft = expected.editable_draft().unwrap();
        assert!(draft.can_reorder_dial_modes());
        assert!(
            draft
                .indicators
                .iter()
                .all(|entry| entry.indicator != crate::Indicator::FlashTap)
        );
        draft.indicators[0].rgb = [1, 2, 3];
        draft.dial_modes.swap(0, 1);
        draft.dial_modes[0].rgba = [4, 5, 6, 0xff];
        draft.dial_mode_index = Some(2);
        draft.shortcut_mask = Some(0x0b);
        let mut property_map = device.session.read_resource(0x6d67, 82).unwrap();
        property_map[12..16].copy_from_slice(&[3, 2, 1, 0]);
        property_map[18] = 0x0b;
        property_map[24] = 2;
        let saved = device
            .set_stored_profile_settings(&expected, &draft)
            .unwrap();
        assert_eq!(saved.editable_draft().unwrap(), draft);
        assert_eq!(saved.flash_tap, expected.flash_tap);
        assert_eq!(
            device.session.read_resource(0x6d67, 82).unwrap(),
            property_map
        );
        assert_eq!(
            device.session.read_resource(0x6d94, 22).unwrap(),
            [
                0x16, 0, 3, 0, 1, 0xff, 6, 5, 4, 0, 13, 0xff, 0xff, 0xff, 0xff, 0, 4, 0xff, 0,
                0xff, 0, 0,
            ]
        );
        assert!(matches!(
            device.set_stored_profile_settings(&expected, &draft),
            Err(Error::StoredSettingsChanged)
        ));
    }

    #[test]
    fn resizes_saved_stock_dial_modes_and_updates_the_selected_index() {
        let mut device = flash_tap_device(false, false, false);
        let expected = device.stored_profile_settings(1).unwrap();
        let mut draft = expected.editable_draft().unwrap();
        draft.dial_mode_index = Some(2);
        let selected = device
            .set_stored_profile_settings(&expected, &draft)
            .unwrap();
        assert!(draft.remove_dial_mode(1));
        assert_eq!(draft.dial_mode_index, Some(1));
        let smaller = device
            .set_stored_profile_settings(&selected, &draft)
            .unwrap();
        assert_eq!(device.session.read_resource(0x6d94, 22).unwrap().len(), 16);
        assert!(draft.add_dial_mode(1));
        draft.dial_mode_index = Some(2);
        let larger = device
            .set_stored_profile_settings(&smaller, &draft)
            .unwrap();
        assert_eq!(device.session.read_resource(0x6d94, 22).unwrap().len(), 22);
        assert_eq!(larger.editable_draft().unwrap(), draft);
        assert!(matches!(
            device.set_stored_profile_settings(&smaller, &draft),
            Err(Error::StoredSettingsChanged)
        ));
        let before = device.session.read_resource(0x6d94, 34).unwrap();
        assert!(draft.add_dial_mode(5));
        assert!(draft.add_dial_mode(7));
        draft.dial_mode_index = Some(4);
        let all_modes = device.set_stored_profile_settings(&larger, &draft).unwrap();
        assert_eq!(all_modes.editable_draft().unwrap(), draft);
        let table = device.session.read_resource(0x6d94, 34).unwrap();
        assert_eq!(&table[..4], &[0x16, 0, 5, 0]);
        assert_eq!(&table[4..22], &before[4..22]);
        assert_eq!(
            &table[22..],
            &[5, 255, 0, 255, 255, 0, 7, 255, 255, 0, 0, 0]
        );
        assert_eq!(all_modes.flash_tap, expected.flash_tap);
    }

    #[test]
    fn refuses_unsupported_dial_changes_and_reports_partial_profile_writes() {
        let mut device = flash_tap_device(false, false, true);
        let expected = device.stored_profile_settings(1).unwrap();
        let mut draft = expected.editable_draft().unwrap();
        draft.shortcut_mask = Some(0x10);
        assert!(matches!(
            device.set_stored_profile_settings(&expected, &draft),
            Err(Error::StoredSettingsProposal)
        ));
        draft.shortcut_mask = Some(0x03);
        draft.dial_mode_index = Some(3);
        assert!(matches!(
            device.set_stored_profile_settings(&expected, &draft),
            Err(Error::StoredSettingsProposal)
        ));
        draft.dial_mode_index = Some(1);
        draft.dial_modes[2].code = 14;
        assert!(matches!(
            device.set_stored_profile_settings(&expected, &draft),
            Err(Error::StoredSettingsProposal)
        ));
        let mut draft = expected.editable_draft().unwrap();
        draft.dial_modes[0].rgba[0] = 0;
        draft.shortcut_mask = Some(2);
        assert!(matches!(
            device.set_stored_profile_settings(&expected, &draft),
            Err(Error::StoredSettingsWrite {
                resource: 0x6d67,
                verified: 1,
                ..
            })
        ));
    }

    #[test]
    fn saves_one_rapid_trigger_record_and_preserves_flags_and_spare_bytes() {
        let mut device = primary_actuation_device(false, false);
        let source = RapidTriggerSource::Profile(1);
        let expected = device.rapid_trigger_table(source).unwrap();
        let mut renamed = expected.clone();
        renamed.profile.as_mut().unwrap().name = "Renamed slot".into();
        assert!(expected.same_profile_resource(&renamed));
        renamed.resource += 1;
        assert!(!expected.same_profile_resource(&renamed));
        renamed.resource = expected.resource;
        renamed.profile.as_mut().unwrap().descriptor_resource += 1;
        assert!(!expected.same_profile_resource(&renamed));
        let mut proposed = expected.entries[1].clone();
        proposed.mode = RapidTriggerMode::Continuous;
        proposed.press_tenths_mm = 1;
        proposed.release_tenths_mm = 4;
        let saved = device
            .set_profile_rapid_trigger(&expected, &proposed)
            .unwrap();
        let mut bytes = expected.bytes.clone();
        bytes[9] = 0x83;
        bytes[11..13].copy_from_slice(&[1, 4]);
        assert_eq!(saved.bytes, bytes);
        assert_eq!(saved.entries[1], proposed);
        assert_eq!(device.rapid_trigger_table(source).unwrap(), saved);
        assert!(matches!(
            device.set_profile_rapid_trigger(&expected, &proposed),
            Err(Error::RapidTriggerChanged)
        ));

        proposed.mode = RapidTriggerMode::Disabled;
        let disabled = device.set_profile_rapid_trigger(&saved, &proposed).unwrap();
        bytes[9] = 0x80;
        assert_eq!(disabled.bytes, bytes);
    }

    #[test]
    fn saves_multiple_rapid_trigger_records_in_one_resource_edit() {
        let mut device = primary_actuation_device(false, false);
        let source = RapidTriggerSource::Profile(1);
        let expected = device.rapid_trigger_table(source).unwrap();
        let [mut a, mut w] = <[RapidTriggerEntry; 2]>::try_from(expected.entries.clone()).unwrap();
        a.mode = RapidTriggerMode::Enabled;
        w.mode = RapidTriggerMode::Continuous;
        w.press_tenths_mm = 2;

        let mut invalid = w.clone();
        invalid.release_tenths_mm = 11;
        for changes in [[a.clone(), invalid], [a.clone(), a.clone()]] {
            assert!(matches!(
                device.set_profile_rapid_trigger_keys(&expected, &changes),
                Err(Error::RapidTriggerProposal)
            ));
            assert_eq!(device.rapid_trigger_table(source).unwrap(), expected);
        }

        let saved = device
            .set_profile_rapid_trigger_keys(&expected, &[w.clone(), a.clone()])
            .unwrap();
        let mut bytes = expected.bytes;
        bytes[4] = 1;
        bytes[9] = 0x83;
        bytes[11] = 2;
        assert_eq!(saved.bytes, bytes);
        assert_eq!(saved.entries, [a, w]);
        assert_eq!(device.rapid_trigger_table(source).unwrap(), saved);
    }

    #[test]
    fn rapid_trigger_rejects_live_and_shared_resources_and_invalid_values() {
        let mut device = primary_actuation_device(true, false);
        let live = device
            .rapid_trigger_table(RapidTriggerSource::Live)
            .unwrap();
        let mut proposed = live.entries[1].clone();
        proposed.mode = RapidTriggerMode::Enabled;
        assert!(matches!(
            device.set_profile_rapid_trigger(&live, &proposed),
            Err(Error::RapidTriggerProposal)
        ));
        let expected = device
            .rapid_trigger_table(RapidTriggerSource::Profile(1))
            .unwrap();
        assert!(matches!(
            device.set_profile_rapid_trigger(&expected, &proposed),
            Err(Error::RapidTriggerOwnership(1))
        ));
        proposed.press_tenths_mm = 11;
        assert!(matches!(
            device.set_profile_rapid_trigger(&expected, &proposed),
            Err(Error::RapidTriggerProposal)
        ));
        assert_eq!(
            device
                .rapid_trigger_table(RapidTriggerSource::Profile(1))
                .unwrap(),
            expected
        );
    }

    #[test]
    fn rapid_trigger_reports_unrelated_readback_changes() {
        let mut device = primary_actuation_device(false, true);
        let expected = device
            .rapid_trigger_table(RapidTriggerSource::Profile(1))
            .unwrap();
        let mut proposed = expected.entries[1].clone();
        proposed.mode = RapidTriggerMode::Enabled;
        assert!(matches!(
            device.set_profile_rapid_trigger(&expected, &proposed),
            Err(Error::RapidTriggerReadback)
        ));
    }

    #[test]
    fn decodes_the_game_mode_block_with_independent_threshold_flags() {
        let mut data = [0x63, 0, 1, 20, 1, 19, 0, 30, 2, 29, 1, 10, 1, 1];
        let settings = parse_game_mode_actuation(&data).unwrap();
        assert_eq!(
            [
                settings.primary,
                settings.primary_reset,
                settings.secondary,
                settings.secondary_reset
            ]
            .map(|threshold| (threshold.enabled, threshold.tenths_mm)),
            [(true, 20), (true, 19), (false, 30), (false, 29)]
        );
        assert_eq!(settings.rapid_trigger_mode, RapidTriggerMode::Enabled);
        assert_eq!(settings.rapid_trigger_deadzone_tenths_mm, 10);
        assert_eq!(settings.rapid_trigger_press_tenths_mm, 1);
        assert_eq!(settings.rapid_trigger_release_tenths_mm, 1);
        data[10] = 2;
        assert_eq!(
            parse_game_mode_actuation(&data).unwrap().rapid_trigger_mode,
            RapidTriggerMode::Continuous
        );
        assert!(parse_game_mode_actuation(&data[..13]).is_err());
        data[7] = 41;
        assert!(parse_game_mode_actuation(&data).is_err());
    }

    fn game_actuation_device(host_mode: bool, corrupt: bool) -> Device<ProfileMemory> {
        let mut memory = ProfileMemory {
            host_mode,
            corrupt_static_layer: corrupt.then_some(GAME_MODE_ACTUATION_RESOURCE),
            ..Default::default()
        };
        memory.resources.insert(
            GAME_MODE_ACTUATION_RESOURCE,
            vec![0x63, 0, 1, 20, 1, 19, 0, 30, 2, 29, 0x81, 10, 1, 1],
        );
        Device {
            session: Session::new(memory),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    #[test]
    fn changes_game_actuation_values_and_preserves_wire_aliases_and_reserved_bits() {
        let mut device = game_actuation_device(false, false);
        let before = device.game_mode_actuation().unwrap();
        let mut proposed = before;
        proposed.primary.tenths_mm = 25;
        proposed.primary_reset.enabled = false;
        proposed.primary_reset.tenths_mm = 0;
        proposed.secondary.tenths_mm = 31;
        proposed.secondary_reset.enabled = true;
        proposed.rapid_trigger_mode = RapidTriggerMode::Continuous;
        proposed.rapid_trigger_deadzone_tenths_mm = 11;
        proposed.rapid_trigger_press_tenths_mm = 3;
        proposed.rapid_trigger_release_tenths_mm = 6;
        assert_eq!(
            device.set_game_mode_actuation(before, proposed).unwrap(),
            proposed
        );
        assert_eq!(
            device
                .session
                .read_resource(GAME_MODE_ACTUATION_RESOURCE, 14)
                .unwrap(),
            [0x63, 0, 1, 25, 2, 0, 0, 31, 1, 29, 0x83, 11, 3, 6]
        );
        assert!(matches!(
            device.set_game_mode_actuation(before, proposed),
            Err(Error::GameActuationChanged)
        ));
    }

    #[test]
    fn rejects_game_actuation_bounds_host_mode_and_unrelated_readback_changes() {
        let mut hardware = game_actuation_device(false, true);
        let mut host = game_actuation_device(true, false);
        let before = hardware.game_mode_actuation().unwrap();
        let mut proposed = before;
        proposed.primary.tenths_mm = 0;
        assert!(matches!(
            hardware.set_game_mode_actuation(before, proposed),
            Err(Error::GameActuationProposal)
        ));
        proposed.primary.tenths_mm = 20;
        proposed.rapid_trigger_press_tenths_mm = 11;
        assert!(matches!(
            hardware.set_game_mode_actuation(before, proposed),
            Err(Error::GameActuationProposal)
        ));
        assert_eq!(
            hardware.set_game_mode_actuation(before, before).unwrap(),
            before
        );
        assert_eq!(hardware.game_mode_actuation().unwrap(), before);
        proposed.rapid_trigger_press_tenths_mm = 2;
        assert!(matches!(
            host.set_game_mode_actuation(before, proposed),
            Err(Error::GameActuationMode)
        ));
        assert!(matches!(
            hardware.set_game_mode_actuation(before, proposed),
            Err(Error::GameActuationReadback)
        ));
    }

    #[test]
    fn rejects_truncated_and_duplicate_rapid_trigger_records() {
        assert!(parse_rapid_trigger(0x3a, &[0x36, 0, 1, 0x1a, 1, 20, 2]).is_err());
        assert!(
            parse_rapid_trigger(0x3a, &[0x36, 0, 2, 0x1a, 1, 20, 2, 3, 0x1a, 1, 20, 2, 3]).is_err()
        );
    }

    #[test]
    fn paints_existing_static_layers_without_altering_index_or_unedited_bytes() {
        let mut device = two_layer_lighting_device(false, None);
        let expected = device.stored_lighting(5).unwrap();
        let mut proposal = expected.editable_static_layers().unwrap().to_vec();
        proposal[0].rgb = [0x12, 0x34, 0x56];
        proposal[0].key_ids = vec![0x21, 0x1a];
        proposal[1].rgb = [0x78, 0x9a, 0xbc];
        let saved = device.set_static_lighting(&expected, &proposal).unwrap();
        assert_eq!(saved.editable_static_layers(), Some(proposal.as_slice()));
        assert_eq!(saved.descriptor, expected.descriptor);
        assert_eq!(saved.index, expected.index);
        let mut expected_overlay = expected.resource_bytes[0].clone();
        expected_overlay[8..11].copy_from_slice(&[0x56, 0x34, 0x12]);
        expected_overlay[13] = 0x1a;
        let mut expected_base = expected.resource_bytes[1].clone();
        expected_base[8..11].copy_from_slice(&[0xbc, 0x9a, 0x78]);
        assert_eq!(saved.resource_bytes, [expected_overlay, expected_base]);
        assert!(matches!(
            device.set_static_lighting(&expected, &proposal),
            Err(Error::StaticLightingChanged)
        ));
    }

    #[test]
    fn checks_entire_lighting_draft_and_sibling_indexes_before_writing() {
        let mut device = two_layer_lighting_device(true, None);
        let expected = device.stored_lighting(5).unwrap();
        let mut proposal = expected.editable_static_layers().unwrap().to_vec();
        proposal[0].rgb = [1, 2, 3];
        proposal[0].key_ids[1] = proposal[0].key_ids[0];
        assert!(matches!(
            device.set_static_lighting(&expected, &proposal),
            Err(Error::StaticLightingProposal)
        ));
        proposal[0].key_ids[1] = 0x82;
        assert!(matches!(
            device.set_static_lighting(&expected, &proposal),
            Err(Error::StaticLightingProposal)
        ));
        proposal[0].key_ids[1] = 0x1a;
        assert!(matches!(
            device.set_static_lighting(&expected, &proposal),
            Err(Error::StaticLightingShared(1))
        ));
        assert_eq!(device.stored_lighting(5).unwrap(), expected);
    }

    #[test]
    fn reports_completed_layers_when_a_later_readback_fails() {
        let mut device = two_layer_lighting_device(false, Some(0x3305));
        let expected = device.stored_lighting(5).unwrap();
        let mut proposal = expected.editable_static_layers().unwrap().to_vec();
        proposal[0].rgb = [1, 2, 3];
        proposal[1].rgb = [4, 5, 6];
        assert!(matches!(
            device.set_static_lighting(&expected, &proposal),
            Err(Error::StaticLightingLayerWrite {
                resource: 0x3305,
                verified: 1,
                ..
            })
        ));
        let saved = device.stored_lighting(5).unwrap();
        assert_eq!(saved.editable_static_layers().unwrap()[0], proposal[0]);
    }

    fn two_layer_lighting_device(
        shared: bool,
        corrupt_static_layer: Option<u16>,
    ) -> Device<ProfileMemory> {
        profile_memory_device(two_layer_lighting_memory(shared, corrupt_static_layer))
    }

    fn two_layer_lighting_memory(shared: bool, corrupt_static_layer: Option<u16>) -> ProfileMemory {
        let mut memory = ProfileMemory {
            corrupt_static_layer,
            ..Default::default()
        };
        let mut index = vec![0x13, 0, 5, 0];
        for i in 0..SLOT_COUNT as u16 {
            let descriptor_id = 0x1100 + i;
            let lighting_id = 0x2200 + i;
            index.extend(descriptor_id.to_le_bytes());
            let mut descriptor = vec![0; 33];
            descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
            descriptor[12..14].copy_from_slice(&lighting_id.to_le_bytes());
            descriptor[24..26].copy_from_slice(&(0x4400 + i).to_le_bytes());
            memory.resources.insert(descriptor_id, descriptor);
            let mut wrapper = vec![0x69, 0x6c, 1, 0, 8, 0];
            wrapper.extend((0x3300 + i).to_le_bytes());
            if i == 4 || i == 0 && shared {
                wrapper[2] = 2;
                let second = if i == 4 { 0x3305 } else { 0x3304 };
                wrapper.extend([8, 0]);
                wrapper.extend(u16::to_le_bytes(second));
            }
            memory.resources.insert(lighting_id, wrapper);
        }
        memory.resources.insert(INDEX, index);
        let mut overlay = STATIC_HEADER.to_vec();
        overlay.extend([0xff, 0xff, 0xff, 2, 0x21, 0x08]);
        memory.resources.insert(0x3304, overlay);
        let mut base = STATIC_HEADER.to_vec();
        base.extend([0xd4, 0x69, 0x12, 87]);
        base.extend(
            (1..=0xff).filter(|&key| mapped_lighting_key(key) || matches!(key, 0x7c | 0x82)),
        );
        assert_eq!(base.len(), usize::from(STATIC_BYTES));
        memory.resources.insert(0x3305, base);
        memory
    }

    fn profile_memory_device(memory: ProfileMemory) -> Device<ProfileMemory> {
        Device {
            session: Session::new(memory),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    #[test]
    fn edits_an_animation_in_place_and_keeps_unrelated_effect_bytes() {
        let mut memory = two_layer_lighting_memory(false, None);
        let old = [
            0x22, 0x00, 0x83, 4, 0, 7, 1, 0xba, 0x56, 0x34, 0x12, 2, 0x21, 0x08,
        ];
        memory.resources.insert(0x3304, old.to_vec());
        let mut device = profile_memory_device(memory);
        let expected = device.stored_lighting(5).unwrap();
        let mut proposed = expected.editable_animation(0).unwrap();
        assert_eq!(proposed.random_colors, Some(true));
        assert_eq!(proposed.direction, None);
        proposed.speed = 5;
        proposed.random_colors = Some(false);
        proposed.colors = Some(vec![[0xc2, 0x9b, 0x71]]);
        let backup = std::env::temp_dir().join(format!(
            "spm-test-animation-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let actual = device
            .set_animated_lighting(&expected, 0, &proposed, &backup)
            .unwrap();
        let recovery = std::fs::read_to_string(&backup).unwrap();
        std::fs::remove_file(backup).unwrap();
        assert!(recovery.contains("Effect resource 3304"));
        assert_eq!(actual.editable_animation(0), Some(proposed));
        assert_eq!(
            actual.resource_bytes[0],
            [
                0x22, 0, 0x81, 5, 0, 7, 1, 0xba, 0x71, 0x9b, 0xc2, 2, 0x21, 0x08
            ]
        );
        assert_eq!(actual.resource_bytes[1], expected.resource_bytes[1]);
        assert_eq!(actual.descriptor, expected.descriptor);
        assert_eq!(actual.index, expected.index);
    }

    #[test]
    fn rejects_foreign_animation_controls_or_effects_shared_by_another_slot() {
        let mut memory = two_layer_lighting_memory(true, None);
        memory
            .resources
            .insert(0x3304, vec![0x87, 0xab, 2, 4, 6, 0, 0, 2, 0x21, 0x08]);
        let mut device = profile_memory_device(memory);
        let expected = device.stored_lighting(5).unwrap();
        let mut proposed = expected.editable_animation(0).unwrap();
        let unused = std::path::Path::new("unused-animation-recovery.txt");
        proposed.direction = Some(2);
        assert!(matches!(
            device.set_animated_lighting(&expected, 0, &proposed, unused),
            Err(Error::AnimatedLightingProposal)
        ));
        proposed.direction = Some(7);
        assert!(matches!(
            device.set_animated_lighting(&expected, 0, &proposed, unused),
            Err(Error::StaticLightingShared(1))
        ));
        assert_eq!(device.stored_lighting(5).unwrap(), expected);
    }

    #[test]
    fn saves_only_when_the_other_slots_resolve_to_distinct_lighting() {
        for (sibling_effect, index_kind) in [(0x3300u16, 1), (0x3304, 1), (0x3300, 2)] {
            let mut memory = ProfileMemory::default();
            let mut index = vec![0x13, 0, 5, 0];
            for i in 0..SLOT_COUNT as u16 {
                let descriptor_id = 0x1100 + i;
                let reference = 0x2200 + i;
                index.extend(descriptor_id.to_le_bytes());
                let mut descriptor = vec![0; 33];
                descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
                descriptor[12..14].copy_from_slice(&reference.to_le_bytes());
                descriptor[24..26].copy_from_slice(&(0x4400 + i).to_le_bytes());
                memory.resources.insert(descriptor_id, descriptor);
                let mut wrapper = vec![0x69, 0x6c, 1, 0, 8, 0];
                let resource = if i == 0 { sibling_effect } else { 0x3300 + i };
                wrapper.extend(resource.to_le_bytes());
                if i == 0 {
                    wrapper[2] = index_kind;
                }
                memory.resources.insert(reference, wrapper);
            }
            let mut color = STATIC_HEADER.to_vec();
            color.extend([0x8e, 0x29, 0xd4, 87]);
            color.extend(1..=87);
            memory.resources.insert(0x3304, color);
            memory.resources.insert(INDEX, index);
            let mut device = Device {
                session: Session::new(memory),
                identity: Identity {
                    vid: VID,
                    pid: PID,
                    firmware: KNOWN_FIRMWARE,
                    region: Region::Iso,
                },
            };
            let mut original = device.stored_lighting(5).unwrap();
            let before = original.editable_color().cloned().unwrap();
            assert_eq!(before, device.onboard_color(5).unwrap());
            assert!(original.editable_static_layers().is_none());
            let result = device.set_stored_base_color(&original, [0x12, 0x69, 0xd4]);
            let after = device.onboard_color(5).unwrap();
            match (sibling_effect, index_kind) {
                (0x3304, _) => {
                    assert!(matches!(result, Err(Error::StaticLightingShared(1))));
                    assert_eq!(after, before);
                }
                (_, 2) => {
                    assert!(matches!(result, Err(Error::StaticLightingUnverified(1))));
                    assert_eq!(after, before);
                }
                _ => {
                    let written = result.unwrap();
                    assert_eq!(written.editable_color(), Some(&after));
                    assert!(matches!(
                        device.set_stored_base_color(&original, [1, 2, 3]),
                        Err(Error::StaticLightingChanged)
                    ));
                    original.update_verified_color(after.clone());
                    assert_eq!(original, written);
                    assert_eq!(
                        original.layers[0].parameters.as_ref().unwrap().colors,
                        [[0x12, 0x69, 0xd4, 0xff]]
                    );
                    assert_eq!(after.color(), [0x12, 0x69, 0xd4]);
                    assert_eq!(after.bytes[..8], before.bytes[..8]);
                    assert_eq!(after.bytes[11..], before.bytes[11..]);
                }
            }
        }
    }

    #[test]
    fn accepts_the_static_layout_and_rejects_other_effects_or_duplicate_keys() {
        let mut bytes = STATIC_HEADER.to_vec();
        bytes.extend([0x8e, 0x29, 0xd4, 87]);
        bytes.extend(1..=87);
        assert!(validate_static_color(5, &bytes).is_ok());
        bytes[13] = bytes[12];
        assert!(matches!(
            validate_static_color(5, &bytes),
            Err(Error::StaticLighting(5))
        ));
        bytes[13] = 2;
        bytes[0] = 0xff;
        assert!(matches!(
            validate_static_color(5, &bytes),
            Err(Error::StaticLighting(5))
        ));
    }

    #[test]
    fn maps_only_physical_iso_actuation_keys() {
        assert_eq!(iso_actuation_usage(0x00), None);
        assert_eq!(iso_actuation_usage(0x27), Some(0x27)); // The physical 0 key.
        assert_eq!(iso_actuation_usage(0x41), None); // F8 is mechanical.
        assert_eq!(iso_actuation_usage(0x6a), Some(0xe1));
        assert_eq!(iso_actuation_usage(0xe1), None);
        assert_eq!(iso_actuation_usage(0x7a), Some(0x409));
        let mapped: Vec<_> = (0..=u8::MAX).filter_map(iso_actuation_usage).collect();
        assert_eq!(mapped.len(), 62);
        for key_id in 0..=u8::MAX {
            if let Some(usage) = iso_actuation_usage(key_id) {
                assert_eq!(iso_actuation_key_id(usage), Some(key_id));
            }
        }
    }

    #[test]
    fn follows_index_and_descriptor_references() {
        let mut index = [
            0x13, 0, 5, 0, 0x60, 0x6d, 0x6b, 0x6d, 0x76, 0x6d, 0x81, 0x6d, 0x8c, 0x6d,
        ];
        assert_eq!(
            parse_index(&index).unwrap(),
            [0x6d60, 0x6d6b, 0x6d76, 0x6d81, 0x6d8c]
        );
        index[6] = 0x60;
        assert!(parse_index(&index).is_err());

        let mut descriptor = vec![0; 32];
        descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
        descriptor[24..26].copy_from_slice(&0x6d69_u16.to_le_bytes());
        descriptor[30] = 8;
        descriptor.extend_from_slice(b"Perfil\0\x01");
        assert!(parse_descriptor(1, 0x6d60, &descriptor).is_err());
        descriptor[30] = 6;
        let slot = parse_descriptor(1, 0x6d60, &descriptor).unwrap();
        assert_eq!(slot.name, "Perfil");
        assert_eq!(slot.primary_actuation_resource, 0x6d69);
    }

    #[test]
    fn reads_tenths_and_rejects_inconsistent_entries() {
        let mut data = [0x30, 0, 2, 0x1a, 1, 19, 0x04, 0, 20];
        let entries = parse_actuation(0x6d69, &data).unwrap();
        assert_eq!(
            entries[0],
            ActuationEntry {
                key_id: 0x1a,
                enabled: true,
                tenths_mm: 19
            }
        );
        assert!(!entries[1].enabled);
        assert!(parse_actuation(0x6d69, &data[..8]).is_err());
        data[6] = 0x1a;
        assert!(parse_actuation(0x6d69, &data).is_err());
    }
}

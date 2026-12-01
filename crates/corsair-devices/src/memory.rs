use super::{Device, Error, Region, mapper::Map};
use corsair_hid::Transport;
use serde::{Deserialize, Serialize};

const INDEX: u16 = 0x000f;
const SLOT_COUNT: usize = 5;
const MAX_DESCRIPTOR_BYTES: u16 = 256;
const MAX_TABLE_BYTES: u16 = 3 + 128 * 3;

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
    pub fn profile_slots(&mut self) -> Result<Vec<ProfileSlot>, Error> {
        let index = self.slot_index()?;
        index
            .into_iter()
            .enumerate()
            .map(|(i, resource)| self.read_slot(i as u8 + 1, resource))
            .collect()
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

    fn slot_index(&mut self) -> Result<[u16; SLOT_COUNT], Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::MemoryRegion(self.identity.region));
        }
        let data = self
            .session
            .read_resource(INDEX, 4 + SLOT_COUNT as u16 * 2)?;
        parse_index(&data)
    }

    fn read_slot(&mut self, slot: u8, resource: u16) -> Result<ProfileSlot, Error> {
        let data = self.session.read_resource(resource, MAX_DESCRIPTOR_BYTES)?;
        parse_descriptor(slot, resource, &data)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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

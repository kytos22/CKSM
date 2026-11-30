use super::{Device, Error, Region};
use corsair_hid::Transport;
use serde::Serialize;

const INDEX: u16 = 0x000f;
const SLOT_COUNT: usize = 5;
const MAX_DESCRIPTOR_BYTES: u16 = 256;
const MAX_TABLE_BYTES: u16 = 3 + 128 * 3;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProfileSlot {
    pub slot: u8,
    pub name: String,
    pub descriptor_resource: u16,
    pub primary_actuation_resource: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ActuationEntry {
    pub key_id: u8,
    pub enabled: bool,
    pub tenths_mm: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ActuationTable {
    pub profile: ProfileSlot,
    pub entries: Vec<ActuationEntry>,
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

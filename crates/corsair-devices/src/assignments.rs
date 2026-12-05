use crate::{Device, Error, ProfileSlot, memory::related_resource};
use corsair_hid::Transport;
use serde::Serialize;
use std::collections::BTreeMap;

mod editing;
pub use editing::{
    StoredMediaKey, StoredRemapChange, StoredRemapTarget, is_stored_remap_key,
    stored_remap_source_usage,
};

const ASSIGNMENT_REFERENCE: usize = 6;
const KEY_MAP_REFERENCE: usize = 14;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoredAssignments {
    pub profile: ProfileSlot,
    pub entries: Vec<StoredAssignment>,
    #[serde(skip)]
    descriptor: Vec<u8>,
    #[serde(skip)]
    table: Option<(u16, Vec<u8>)>,
    #[serde(skip)]
    key_map: Option<(u16, Vec<u8>)>,
    #[serde(skip)]
    actions: BTreeMap<u16, Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoredAssignment {
    pub position: u8,
    pub resource: u16,
    pub action: AssignmentAction,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssignmentAction {
    Macro,
    Text,
    Remap {
        target_type: u8,
        targets: Vec<u16>,
        duration_ms: u16,
    },
    Unknown {
        file_type: u16,
    },
}

impl<T: Transport> Device<T> {
    pub fn stored_assignments(&mut self, slot: u8) -> Result<StoredAssignments, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let mut entries = Vec::new();
        let mut raw_actions = BTreeMap::new();
        let table = if let Some(table) =
            related_resource(&profile, &descriptor, ASSIGNMENT_REFERENCE)?
        {
            let data = self.session.read_resource(table, 8192)?;
            let mut actions = BTreeMap::new();
            for (position, resource) in assignment_references(table, &data)? {
                let action = match actions.entry(resource) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let bytes = self.read_assignment_action_bytes(&profile, table, resource)?;
                        let action = parse_action(resource, &bytes)?;
                        raw_actions.insert(resource, bytes);
                        entry.insert(action)
                    }
                };
                entries.push(StoredAssignment {
                    position,
                    resource,
                    action: action.clone(),
                });
            }
            Some((table, data))
        } else {
            None
        };
        let key_map =
            if let Some(resource) = related_resource(&profile, &descriptor, KEY_MAP_REFERENCE)? {
                Some((resource, self.session.read_resource(resource, 1024)?))
            } else {
                None
            };
        Ok(StoredAssignments {
            profile,
            entries,
            descriptor,
            table,
            key_map,
            actions: raw_actions,
        })
    }

    pub(super) fn read_assignment_action(
        &mut self,
        profile: &ProfileSlot,
        table: u16,
        resource: u16,
    ) -> Result<AssignmentAction, Error> {
        let data = self.read_assignment_action_bytes(profile, table, resource)?;
        parse_action(resource, &data)
    }

    fn read_assignment_action_bytes(
        &mut self,
        profile: &ProfileSlot,
        table: u16,
        resource: u16,
    ) -> Result<Vec<u8>, Error> {
        if [
            0,
            0x000f,
            profile.descriptor_resource,
            profile.primary_actuation_resource,
            table,
        ]
        .contains(&resource)
        {
            return Err(Error::MemoryFormat(table));
        }
        Ok(self.session.read_resource(resource, 8192)?)
    }
}

fn assignment_references(table: u16, data: &[u8]) -> Result<Vec<(u8, u16)>, Error> {
    let invalid = || Error::MemoryFormat(table);
    let [0x2d, 0, 0, 0, groups @ ..] = data else {
        return Err(invalid());
    };
    // Corsair has used three layouts with this header. A populated table can
    // be used only when every plausible layout identifies the same references.
    let mut candidates = [(4, 4, 0), (2, 6, 2), (2, 10, 2)].into_iter().filter_map(
        |(header_bytes, entry_bytes, reference_offset)| {
            parse_groups(groups, header_bytes, entry_bytes, reference_offset)
        },
    );
    let references = candidates.next().ok_or_else(invalid)?;
    if candidates.any(|candidate| candidate != references) {
        return Err(invalid());
    }
    Ok(references)
}

fn parse_groups(
    mut groups: &[u8],
    header_bytes: usize,
    entry_bytes: usize,
    reference_offset: usize,
) -> Option<Vec<(u8, u16)>> {
    let mut positions = [false; 256];
    let mut refs = Vec::new();
    while let Some(&[position, count]) = groups.first_chunk::<2>() {
        if count == 0 || positions[usize::from(position)] || refs.len() + usize::from(count) > 256 {
            return None;
        }
        positions[usize::from(position)] = true;
        let end = header_bytes + usize::from(count) * entry_bytes;
        for action in groups.get(header_bytes..end)?.chunks_exact(entry_bytes) {
            let reference = word(action, reference_offset)?;
            if reference == 0 {
                return None;
            }
            refs.push((position, reference));
        }
        groups = &groups[end..];
    }
    groups.is_empty().then_some(refs)
}

fn parse_action(resource: u16, data: &[u8]) -> Result<AssignmentAction, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let file_type = word(data, 0).ok_or_else(invalid)?;
    Ok(match file_type {
        0x30ac => AssignmentAction::Macro,
        0x03ac => AssignmentAction::Text,
        0x076e => {
            let target_type = *data.get(2).ok_or_else(invalid)?;
            let duration_ms = word(data, 3).ok_or_else(invalid)?;
            let targets = match target_type {
                1 => {
                    let count = usize::from(*data.get(8).ok_or_else(invalid)?);
                    data.get(9..9 + count)
                        .ok_or_else(invalid)?
                        .iter()
                        .map(|&usage| u16::from(usage))
                        .collect()
                }
                2 => vec![u16::from(*data.get(8).ok_or_else(invalid)?)],
                3..=5 => vec![word(data, 8).ok_or_else(invalid)?],
                _ => Vec::new(),
            };
            AssignmentAction::Remap {
                target_type,
                targets,
                duration_ms,
            }
        }
        _ => AssignmentAction::Unknown { file_type },
    })
}

fn word(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(offset..)?.first_chunk()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_empty_and_shared_single_action_tables() {
        assert!(
            assignment_references(1, &[0x2d, 0, 0, 0])
                .unwrap()
                .is_empty()
        );
        let data = [0x2d, 0, 0, 0, 7, 1, 0, 0, 0x21, 0x31, 0, 0];
        assert_eq!(assignment_references(1, &data).unwrap(), [(7, 0x3121)]);
        assert!(assignment_references(1, &data[..11]).is_err());
    }

    #[test]
    fn reads_distinct_multi_action_formats() {
        let legacy = [
            0x2d, 0, 0, 0, 7, 2, 0, 0, 0x21, 0x31, 0, 0, 0x22, 0x31, 0, 0,
        ];
        let modern = [
            0x2d, 0, 0, 0, 7, 2, 0, 0, 0x21, 0x31, 0, 0, 0, 0, 0x22, 0x31, 0, 0,
        ];
        for data in [&legacy[..], &modern[..]] {
            assert_eq!(
                assignment_references(1, data).unwrap(),
                [(7, 0x3121), (7, 0x3122)]
            );
        }
        let ambiguous = [
            0x2d, 0, 0, 0, 7, 2, 0, 0, 0x21, 0x31, 0, 0, 0x22, 0x31, 0x23, 0x31, 8, 3, 9, 2, 0x24,
            0x31, 0x25, 0x31, 0x26, 0x31, 0, 0, 0x27, 0x31, 0, 0,
        ];
        assert!(assignment_references(1, &ambiguous).is_err());
    }

    #[test]
    fn identifies_action_types_and_decodes_remap_targets() {
        assert_eq!(
            parse_action(9, &[0xac, 0x30]).unwrap(),
            AssignmentAction::Macro
        );
        assert_eq!(
            parse_action(9, &[0xac, 0x03]).unwrap(),
            AssignmentAction::Text
        );
        let remap = [0x6e, 0x07, 1, 20, 0, 0, 0, 0, 2, 0x04, 0xe1];
        assert_eq!(
            parse_action(9, &remap).unwrap(),
            AssignmentAction::Remap {
                target_type: 1,
                targets: vec![0x04, 0xe1],
                duration_ms: 20,
            }
        );
        assert!(parse_action(9, &remap[..10]).is_err());
    }
}

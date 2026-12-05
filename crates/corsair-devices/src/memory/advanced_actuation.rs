use super::{
    ActuationEntry, ActuationTable, ActuationThreshold, AdvancedActuationTable, Device, Error,
    MAX_DESCRIPTOR_BYTES, MAX_TABLE_BYTES, Read, Transport, iso_actuation_usage, parse_actuation,
    parse_descriptor, profile_extension_offset, related_resource,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AdvancedActuationChange {
    pub key_id: u8,
    pub secondary: Option<ActuationThreshold>,
    pub primary_reset: Option<ActuationThreshold>,
    pub secondary_reset: Option<ActuationThreshold>,
}

struct TableEdit {
    kind: usize,
    offset: usize,
    resource: u16,
    bytes: Vec<u8>,
}

impl<T: Transport> Device<T> {
    pub fn advanced_actuation(&mut self, slot: u8) -> Result<AdvancedActuationTable, Error> {
        let (profile, descriptor) = self.stored_descriptor(slot)?;
        let primary = self
            .session
            .read_resource(profile.primary_actuation_resource, MAX_TABLE_BYTES)?;
        parse_actuation(profile.primary_actuation_resource, &primary)?;
        let mut read_table = |offset| {
            let Some(resource) = related_resource(&profile, &descriptor, offset)? else {
                return Ok((None, None));
            };
            let data = self.session.read_resource(resource, MAX_TABLE_BYTES)?;
            let entries = parse_actuation(resource, &data)?;
            Ok::<_, Error>((Some(entries), Some(data)))
        };
        let [
            secondary_offset,
            primary_reset_offset,
            secondary_reset_offset,
        ] = resource_offsets(&descriptor);
        let (secondary, secondary_bytes) = read_table(secondary_offset)?;
        let (primary_reset, primary_reset_bytes) = read_table(primary_reset_offset)?;
        let (secondary_reset, secondary_reset_bytes) = read_table(secondary_reset_offset)?;
        Ok(AdvancedActuationTable {
            profile,
            secondary,
            primary_reset,
            secondary_reset,
            descriptor,
            primary,
            raw: [secondary_bytes, primary_reset_bytes, secondary_reset_bytes],
        })
    }

    /// Edit existing onboard thresholds for one magnetic key. A failed operation
    /// may have saved earlier tables. Read a fresh snapshot before trying again.
    pub fn set_advanced_actuation(
        &mut self,
        expected: &AdvancedActuationTable,
        change: AdvancedActuationChange,
    ) -> Result<AdvancedActuationTable, Error> {
        self.set_advanced_actuation_keys(expected, &[change])
    }

    /// Edit several keys against one saved slot and verify the resulting tables.
    pub fn set_advanced_actuation_keys(
        &mut self,
        expected: &AdvancedActuationTable,
        changes: &[AdvancedActuationChange],
    ) -> Result<AdvancedActuationTable, Error> {
        self.require_onboard_memory()?;
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::ActuationMode);
        }
        let slot = expected.profile.slot;
        if &self.advanced_actuation(slot)? != expected {
            return Err(Error::ActuationChanged);
        }
        let edits = expected.plan_keys(changes)?;
        if edits.is_empty() {
            return Ok(expected.clone());
        }
        self.check_advanced_actuation_ownership(expected, &edits)?;
        if &self.advanced_actuation(slot)? != expected {
            return Err(Error::ActuationChanged);
        }

        for (verified, edit) in edits.iter().enumerate() {
            self.write_advanced_table(edit)
                .map_err(|error| Error::AdvancedActuationWrite {
                    resource: edit.resource,
                    verified,
                    source: Box::new(error),
                })?;
        }
        let actual = self
            .advanced_actuation(slot)
            .map_err(|error| Error::ActuationVerify(Box::new(error)))?;
        if actual.profile != expected.profile
            || actual.descriptor != expected.descriptor
            || actual.primary != expected.primary
            || actual.raw.iter().enumerate().any(|(index, bytes)| {
                let expected_bytes = edits
                    .iter()
                    .rev()
                    .find(|edit| edit.kind == index)
                    .map(|edit| edit.bytes.as_slice())
                    .or(expected.raw[index].as_deref());
                bytes.as_deref() != expected_bytes
            })
        {
            return Err(Error::ActuationReadback);
        }
        Ok(actual)
    }

    fn write_advanced_table(&mut self, edit: &TableEdit) -> Result<(), Error> {
        self.session
            .replace_resource(edit.resource, &edit.bytes)
            .map_err(Error::ActuationWrite)?;
        let actual = self
            .session
            .read_resource(edit.resource, MAX_TABLE_BYTES)
            .map_err(|error| Error::ActuationVerify(Box::new(error.into())))?;
        if actual != edit.bytes {
            return Err(Error::ActuationReadback);
        }
        Ok(())
    }

    fn check_advanced_actuation_ownership(
        &mut self,
        expected: &AdvancedActuationTable,
        edits: &[TableEdit],
    ) -> Result<(), Error> {
        let descriptors = self.slot_index()?;
        for edit in edits {
            // Firmware 1.12.54 reserves the IDs below 0x6d60 for system resources.
            if edit.resource < 0x6d60 || descriptors.contains(&edit.resource) {
                return Err(Error::ActuationOwnership(expected.profile.slot));
            }
        }
        for (i, descriptor_id) in descriptors.into_iter().enumerate() {
            let slot = i as u8 + 1;
            let data = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(slot, descriptor_id, &data)?;
            let selected = slot == expected.profile.slot;
            if selected && (profile != expected.profile || data != expected.descriptor) {
                return Err(Error::ActuationChanged);
            }
            let extension = profile_extension_offset(&data);
            let references = (2..30)
                .step_by(2)
                .chain((extension..data.len().saturating_sub(1)).step_by(2));
            for offset in references {
                let reference = u16::from_le_bytes([data[offset], data[offset + 1]]);
                if edits
                    .iter()
                    .any(|edit| edit.resource == reference && !(selected && edit.offset == offset))
                {
                    return Err(Error::ActuationOwnership(slot));
                }
            }
        }
        Ok(())
    }
}

impl AdvancedActuationTable {
    /// Validate a proposed edit against the saved thresholds in this snapshot.
    pub fn check_change(&self, change: AdvancedActuationChange) -> Result<(), Error> {
        self.plan(change).map(|_| ())
    }

    fn plan_keys(&self, changes: &[AdvancedActuationChange]) -> Result<Vec<TableEdit>, Error> {
        if let [change] = changes {
            return self.plan(*change);
        }
        let mut keys = BTreeSet::new();
        let mut staged: [Vec<(u8, TableEdit)>; 4] = std::array::from_fn(|_| Vec::new());
        for &change in changes {
            if !keys.insert(change.key_id) {
                return Err(Error::ActuationProposal);
            }
            let mut secondary_written = false;
            let edits = self.plan(change)?;
            let has_secondary = edits.iter().any(|edit| edit.kind == 0);
            for edit in edits {
                // Different keys can require opposite orders. Keep the two sets of
                // secondary reset edits on opposite sides of the press table.
                let phase = match edit.kind {
                    0 => {
                        secondary_written = true;
                        1
                    }
                    1 => 3,
                    _ if has_secondary && !secondary_written => 0,
                    _ => 2,
                };
                staged[phase].push((change.key_id, edit));
            }
        }

        let mut bytes = self.raw.clone();
        let mut plan = Vec::new();
        for changes in staged {
            let Some((_, first)) = changes.first() else {
                continue;
            };
            let (kind, offset, resource) = (first.kind, first.offset, first.resource);
            let table = bytes[kind].as_mut().ok_or(Error::ActuationProposal)?;
            for (key, edit) in changes {
                let row = table[3..]
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(edit.bytes[3..].as_chunks::<3>().0)
                    .find(|(row, _)| row[0] == key)
                    .ok_or(Error::ActuationProposal)?;
                *row.0 = *row.1;
            }
            plan.push(TableEdit {
                kind,
                offset,
                resource,
                bytes: table.clone(),
            });
        }
        Ok(plan)
    }

    /// Primary threshold for the same key and snapshot as the advanced tables.
    pub fn primary_entry(&self, key_id: u8) -> Option<ActuationEntry> {
        self.primary_table()
            .ok()?
            .entries
            .into_iter()
            .find(|entry| entry.key_id == key_id)
    }

    pub fn primary_table(&self) -> Result<ActuationTable, Error> {
        let entries = parse_actuation(self.profile.primary_actuation_resource, &self.primary)?;
        Ok(ActuationTable {
            profile: self.profile.clone(),
            entries,
        })
    }

    fn plan(&self, change: AdvancedActuationChange) -> Result<Vec<TableEdit>, Error> {
        if iso_actuation_usage(change.key_id).is_none() {
            return Err(Error::ActuationProposal);
        }
        let primary = parse_actuation(self.profile.primary_actuation_resource, &self.primary)?;
        let primary = threshold(&primary, change.key_id).ok_or(Error::ActuationProposal)?;
        let secondary = self
            .secondary
            .as_deref()
            .and_then(|v| threshold(v, change.key_id));
        let primary_reset = self
            .primary_reset
            .as_deref()
            .and_then(|v| threshold(v, change.key_id));
        let secondary_reset = self
            .secondary_reset
            .as_deref()
            .and_then(|v| threshold(v, change.key_id));
        let requested = [
            change.secondary,
            change.primary_reset,
            change.secondary_reset,
        ];
        let current = [secondary, primary_reset, secondary_reset];
        let offsets = resource_offsets(&self.descriptor);
        let mut edits = Vec::new();
        for (kind, proposed) in requested.into_iter().enumerate() {
            let Some(proposed) = proposed else {
                continue;
            };
            let old = current[kind].ok_or(Error::ActuationProposal)?;
            if proposed == old {
                continue;
            }
            if proposed.tenths_mm > 40 || kind == 0 && proposed.tenths_mm == 0 {
                return Err(Error::ActuationProposal);
            }
            let offset = offsets[kind];
            let resource = related_resource(&self.profile, &self.descriptor, offset)?
                .ok_or(Error::ActuationProposal)?;
            let mut bytes = self.raw[kind].clone().ok_or(Error::ActuationProposal)?;
            let entry = bytes[3..]
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .find(|entry| entry[0] == change.key_id)
                .ok_or(Error::ActuationProposal)?;
            entry[1] = u8::from(proposed.enabled);
            entry[2] = proposed.tenths_mm;
            edits.push(TableEdit {
                kind,
                offset,
                resource,
                bytes,
            });
        }

        if edits.iter().any(|edit| edit.kind == 1) {
            let reset = change.primary_reset.ok_or(Error::ActuationProposal)?;
            if reset.enabled && (!primary.enabled || reset.tenths_mm >= primary.tenths_mm) {
                return Err(Error::ActuationProposal);
            }
        }
        if edits.iter().any(|edit| edit.kind != 1) {
            let prior_press = secondary.ok_or(Error::ActuationProposal)?;
            let press = change.secondary.unwrap_or(prior_press);
            let reset = change
                .secondary_reset
                .or(secondary_reset)
                .ok_or(Error::ActuationProposal)?;
            if press.enabled != reset.enabled
                || press.enabled
                    && (!primary.enabled
                        || press.tenths_mm <= primary.tenths_mm
                        || reset.tenths_mm >= press.tenths_mm)
            {
                return Err(Error::ActuationProposal);
            }
            // Keep an active pair valid during a multi-resource edit. Enabling
            // stages the reset first and disabling disarms the activation first.
            if press.enabled && (!prior_press.enabled || press.tenths_mm < prior_press.tenths_mm) {
                edits.sort_by_key(|edit| edit.kind == 0);
            }
        }
        Ok(edits)
    }
}

fn threshold(entries: &[ActuationEntry], key_id: u8) -> Option<ActuationThreshold> {
    let record = entries.iter().find(|entry| entry.key_id == key_id)?;
    Some(ActuationThreshold {
        enabled: record.enabled,
        tenths_mm: record.tenths_mm,
    })
}

fn resource_offsets(descriptor: &[u8]) -> [usize; 3] {
    let extension = profile_extension_offset(descriptor);
    [26, extension, extension + 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identity, KNOWN_FIRMWARE, PID, Region, VID, memory::INDEX};
    use corsair_protocol::Session;
    use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Duration};

    const PRIMARY: u16 = 0x6da0;
    const SECONDARY: u16 = 0x6da1;
    const PRIMARY_RESET: u16 = 0x6da2;
    const SECONDARY_RESET: u16 = 0x6da3;

    #[derive(Default)]
    struct Memory {
        files: BTreeMap<u16, Vec<u8>>,
        opened: u16,
        writes: Vec<u16>,
        reject: Option<u16>,
        corrupt: Option<u16>,
    }

    struct Script(Rc<RefCell<Memory>>);

    impl Transport for Script {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            let mut state = self.0.borrow_mut();
            reply[2] = request[2];
            match request[2..6] {
                [2, 3, 0, 0] => reply[4] = 1,
                [0x0d, 0 | 2, lo, hi] => state.opened = u16::from_le_bytes([lo, hi]),
                [0x09, 0 | 2, ..] => {
                    let size = state.files[&state.opened].len() as u32;
                    reply[6..10].copy_from_slice(&size.to_le_bytes());
                }
                [0x08, 0, ..] => {
                    let bytes = &state.files[&state.opened];
                    reply[4..4 + bytes.len()].copy_from_slice(bytes);
                }
                [0x06, 2, ..] => {
                    let resource = state.opened;
                    state.writes.push(resource);
                    if state.reject == Some(resource) {
                        reply[3] = 3;
                    } else {
                        let len = u32::from_le_bytes(request[4..8].try_into().unwrap()) as usize;
                        let mut bytes = request[8..8 + len].to_vec();
                        assert_eq!(len, state.files[&resource].len());
                        if state.corrupt == Some(resource) {
                            bytes[8] ^= 1;
                        }
                        state.files.insert(resource, bytes);
                    }
                }
                [0x05, 0x01, 0 | 2, ..] => state.opened = 0,
                _ => panic!("unexpected report: {:?}", &request[..9]),
            }
            Ok(())
        }
    }

    fn setup() -> (Device<Script>, Rc<RefCell<Memory>>) {
        let mut state = Memory::default();
        let mut index = vec![0x13, 0, 5, 0];
        for id in 0x6d60_u16..0x6d65 {
            index.extend(id.to_le_bytes());
            let mut descriptor = [0; 39];
            descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
            let primary = if id == 0x6d60 { PRIMARY } else { id + 0x100 };
            descriptor[24..26].copy_from_slice(&primary.to_le_bytes());
            if id == 0x6d60 {
                descriptor[26..28].copy_from_slice(&SECONDARY.to_le_bytes());
                descriptor[33..35].copy_from_slice(&PRIMARY_RESET.to_le_bytes());
                descriptor[35..37].copy_from_slice(&SECONDARY_RESET.to_le_bytes());
            }
            state.files.insert(id, descriptor.to_vec());
        }
        state.files.insert(INDEX, index);
        for (resource, flag, value) in [
            (PRIMARY, 1, 20),
            (SECONDARY, 0, 30),
            (PRIMARY_RESET, 0, 18),
            (SECONDARY_RESET, 0, 29),
        ] {
            state
                .files
                .insert(resource, vec![0x30, 0, 2, 0x1a, flag, value, 0xf0, 0, 17]);
        }
        let state = Rc::new(RefCell::new(state));
        let device = Device {
            session: Session::new(Script(Rc::clone(&state))),
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware: KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        };
        (device, state)
    }

    const fn value(enabled: bool, tenths_mm: u8) -> Option<ActuationThreshold> {
        Some(ActuationThreshold { enabled, tenths_mm })
    }

    const ENABLE_SECONDARY: AdvancedActuationChange = AdvancedActuationChange {
        key_id: 0x1a,
        secondary: value(true, 31),
        secondary_reset: value(true, 30),
        primary_reset: None,
    };

    #[test]
    fn edits_only_requested_triplets_and_stages_secondary_reset_before_enabling() {
        let (mut device, state) = setup();
        let snapshot = device.advanced_actuation(1).unwrap();
        device
            .set_advanced_actuation(&snapshot, ENABLE_SECONDARY)
            .unwrap();
        let state = state.borrow();
        assert_eq!(state.writes, [SECONDARY_RESET, SECONDARY]);
        assert_eq!(
            state.files[&SECONDARY],
            [0x30, 0, 2, 0x1a, 1, 31, 0xf0, 0, 17]
        );
        assert_eq!(
            state.files[&SECONDARY_RESET],
            [0x30, 0, 2, 0x1a, 1, 30, 0xf0, 0, 17]
        );
        assert_eq!(state.files[&PRIMARY], snapshot.primary);
        assert_eq!(state.files[&0x6d60], snapshot.descriptor);
    }

    #[test]
    fn saves_mixed_secondary_enable_and_disable_in_order_across_keys() {
        let (mut device, state) = setup();
        {
            let mut state = state.borrow_mut();
            for (resource, enabled, distance) in [
                (PRIMARY, 1, 21),
                (SECONDARY, 1, 32),
                (PRIMARY_RESET, 0, 19),
                (SECONDARY_RESET, 1, 31),
            ] {
                let bytes = state.files.get_mut(&resource).unwrap();
                bytes[2] += 1;
                bytes.extend([0x04, enabled, distance]);
            }
        }
        let snapshot = device.advanced_actuation(1).unwrap();
        let changes = [
            ENABLE_SECONDARY,
            AdvancedActuationChange {
                key_id: 0x04,
                secondary: value(false, 32),
                secondary_reset: value(false, 31),
                primary_reset: value(true, 19),
            },
        ];
        let plan = snapshot.plan_keys(&changes).unwrap();
        assert_eq!(
            plan.iter().map(|edit| edit.resource).collect::<Vec<_>>(),
            [SECONDARY_RESET, SECONDARY, SECONDARY_RESET, PRIMARY_RESET]
        );
        assert_eq!(
            &plan[0].bytes[3..],
            &[0x1a, 1, 30, 0xf0, 0, 17, 0x04, 1, 31]
        );
        assert_eq!(
            &plan[2].bytes[3..],
            &[0x1a, 1, 30, 0xf0, 0, 17, 0x04, 0, 31]
        );
        assert!(matches!(
            device.set_advanced_actuation_keys(&snapshot, &[changes[0], changes[0]]),
            Err(Error::ActuationProposal)
        ));
        let invalid = AdvancedActuationChange {
            secondary_reset: value(true, 31),
            ..changes[1]
        };
        assert!(matches!(
            device.set_advanced_actuation_keys(&snapshot, &[changes[0], invalid]),
            Err(Error::ActuationProposal)
        ));
        assert!(state.borrow().writes.is_empty());
        let saved = device
            .set_advanced_actuation_keys(&snapshot, &changes)
            .unwrap();
        let state = state.borrow();
        assert_eq!(
            state.writes,
            [SECONDARY_RESET, SECONDARY, SECONDARY_RESET, PRIMARY_RESET]
        );
        assert_eq!(saved.raw[2].as_ref(), Some(&plan[2].bytes));
        assert_eq!(saved.primary, snapshot.primary);
        assert_eq!(saved.descriptor, snapshot.descriptor);
        for edit in plan.iter().skip(1) {
            assert_eq!(state.files[&edit.resource], edit.bytes);
        }
    }

    #[test]
    fn no_op_preserves_raw_alias_and_real_edit_rejects_shared_or_stale_snapshot() {
        let (mut device, state) = setup();
        state.borrow_mut().files.get_mut(&0x6d61).unwrap()[33..35]
            .copy_from_slice(&PRIMARY_RESET.to_le_bytes());
        let snapshot = device.advanced_actuation(1).unwrap();
        let mut change = AdvancedActuationChange {
            key_id: 0x1a,
            primary_reset: value(false, 18),
            ..Default::default()
        };
        assert_eq!(
            device.set_advanced_actuation(&snapshot, change).unwrap(),
            snapshot
        );
        change.primary_reset = value(true, 17);
        assert!(matches!(
            device.set_advanced_actuation(&snapshot, change),
            Err(Error::ActuationOwnership(2))
        ));
        state.borrow_mut().files.get_mut(&PRIMARY).unwrap()[5] = 19;
        assert!(matches!(
            device.set_advanced_actuation(&snapshot, change),
            Err(Error::ActuationChanged)
        ));
        assert!(state.borrow().writes.is_empty());
    }

    #[test]
    fn failed_second_write_reports_verified_first_table_and_stops() {
        let (mut device, state) = setup();
        let snapshot = device.advanced_actuation(1).unwrap();
        state.borrow_mut().reject = Some(SECONDARY);
        assert!(matches!(
            device.set_advanced_actuation(&snapshot, ENABLE_SECONDARY),
            Err(Error::AdvancedActuationWrite {
                resource: SECONDARY,
                verified: 1,
                ..
            })
        ));
        let state = state.borrow();
        assert_eq!(state.writes, [SECONDARY_RESET, SECONDARY]);
        assert_eq!(state.files[&SECONDARY][4..6], [0, 30]);
    }

    #[test]
    fn unrelated_readback_change_stops_before_writing_activation() {
        let (mut device, state) = setup();
        let snapshot = device.advanced_actuation(1).unwrap();
        state.borrow_mut().corrupt = Some(SECONDARY_RESET);
        let error = device
            .set_advanced_actuation(&snapshot, ENABLE_SECONDARY)
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AdvancedActuationWrite { resource: SECONDARY_RESET, verified: 0, source }
                if matches!(*source, Error::ActuationReadback)
        ));
        assert_eq!(state.borrow().writes, [SECONDARY_RESET]);
    }
}

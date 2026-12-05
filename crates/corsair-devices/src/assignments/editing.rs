use super::{
    ASSIGNMENT_REFERENCE, Device, Error, KEY_MAP_REFERENCE, StoredAssignments,
    assignment_references, parse_groups,
};
use crate::{KeyboardId, memory::profile_extension_offset};
use corsair_hid::{Native, Transport};
use corsair_protocol::{REPORT_BYTES, Read};
use std::{collections::BTreeSet, fs::OpenOptions, io::Write, ops::Range, path::Path};

const TABLE_HEADER: [u8; 4] = [0x2d, 0, 0, 0];
const KEY_MAP_HEADER: [u8; 2] = [0xaf, 0x0b];
const KEY_MAP_LENGTH: usize = 133;
const MAX_STAGED_LENGTH: usize = REPORT_BYTES - 8;
const MAX_DESCRIPTOR_LENGTH: u16 = 256;
const CANDIDATES: std::ops::RangeInclusive<u16> = 0x7f80..=0x7ffc;
const RESERVED_PROFILE_ID: u16 = 28049;
const ORIGINAL_FUNCTION: u8 = 1;
const SECONDARY_ACTUATION: u16 = 0x20;
const KEY_ACTION_PREFIX: [u8; 9] = [0x6e, 0x07, 1, 0, 0, 0, 0, 0, 1];
const MEDIA_ACTION_PREFIX: [u8; 8] = [0x6e, 0x07, 3, 0, 0, 0, 0, 0];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoredRemapTarget {
    Key(u8),
    Media(StoredMediaKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoredRemapChange {
    pub source: u8,
    pub secondary: bool,
    pub target: Option<StoredRemapTarget>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoredMediaKey {
    PlayPause,
    Stop,
    PreviousTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl StoredMediaKey {
    pub const ALL: [Self; 7] = [
        Self::PlayPause,
        Self::Stop,
        Self::PreviousTrack,
        Self::NextTrack,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Mute,
    ];

    pub fn from_usage(usage: u16) -> Option<Self> {
        Self::ALL.into_iter().find(|media| media.usage() == usage)
    }

    pub const fn usage(self) -> u16 {
        match self {
            Self::PlayPause => 0x00cd,
            Self::Stop => 0x00b7,
            Self::PreviousTrack => 0x00b6,
            Self::NextTrack => 0x00b5,
            Self::VolumeUp => 0x00e9,
            Self::VolumeDown => 0x00ea,
            Self::Mute => 0x00e2,
        }
    }
}

pub fn is_stored_remap_key(key: u8) -> bool {
    matches!(key, 0x04..=0x30 | 0x32..=0x45 | 0x49..=0x52 | 0x64 | 0x65 | 0xe0..=0xe6)
}

/// Convert an onboard assignment's physical position to its keyboard HID usage.
pub fn stored_remap_source_usage(position: u8) -> u8 {
    match position {
        0x69..=0x6f => position - 0x69 + 0xe0,
        _ => position,
    }
}

fn stored_remap_position(usage: u8) -> u8 {
    match usage {
        0xe0..=0xe6 => usage - 0xe0 + 0x69,
        _ => usage,
    }
}

impl StoredAssignments {
    /// Outer None means unsupported. Inner None means the original key action.
    pub fn simple_key_remap(&self, source: u8) -> Option<Option<u8>> {
        match self.simple_remap(source)? {
            None => Some(None),
            Some(StoredRemapTarget::Key(usage)) => Some(Some(usage)),
            Some(StoredRemapTarget::Media(_)) => None,
        }
    }

    /// Outer None means unsupported. Inner None means the original keyboard action.
    pub fn simple_remap(&self, source: u8) -> Option<Option<StoredRemapTarget>> {
        self.editable_assignment(source, false)
    }

    /// Outer None means unsupported. Inner None means no secondary assignment.
    pub fn simple_secondary_remap(&self, source: u8) -> Option<Option<StoredRemapTarget>> {
        self.editable_assignment(source, true)
    }

    /// Return the activation flags in entry order for the known V2 table layout.
    pub fn activation_flags(&self) -> Option<Vec<u16>> {
        let mut groups = &self.v2_table()?[4..];
        let mut flags = Vec::with_capacity(self.entries.len());
        while let Some(&[_, count]) = groups.first_chunk() {
            let end = 2 + 6 * usize::from(count);
            flags.extend(
                groups[2..end]
                    .as_chunks::<6>()
                    .0
                    .iter()
                    .map(|row| u16::from_le_bytes([row[0], row[1]])),
            );
            groups = &groups[end..];
        }
        Some(flags)
    }

    fn v2_table(&self) -> Option<&[u8]> {
        let table = self
            .table
            .as_ref()
            .map_or(TABLE_HEADER.as_slice(), |(_, data)| data);
        if !table.starts_with(&TABLE_HEADER)
            || !parse_groups(&table[4..], 2, 6, 2)?.into_iter().eq(self
                .entries
                .iter()
                .map(|entry| (entry.position, entry.resource)))
        {
            return None;
        }
        Some(table)
    }

    fn editable_assignment(
        &self,
        source: u8,
        secondary: bool,
    ) -> Option<Option<StoredRemapTarget>> {
        if !is_stored_remap_key(source)
            || (secondary && crate::iso_actuation_key_id(u16::from(source)).is_none())
            || self.descriptor.len() > MAX_STAGED_LENGTH
        {
            return None;
        }
        let table = self.v2_table()?;
        let (_, map) = self.key_map.as_ref()?;
        if !map.starts_with(&KEY_MAP_HEADER)
            || map.len() != KEY_MAP_LENGTH
            || table.len() > MAX_STAGED_LENGTH
        {
            return None;
        }
        let position = stored_remap_position(source);
        let original_enabled = map[2 + usize::from(position)] & ORIGINAL_FUNCTION != 0;
        let mut assignments = [None; 2];
        if let Some(range) = v2_group(table, position) {
            for &[flag_lo, flag_hi, lo, hi, options, option_hi] in
                table[range.start + 2..range.end].as_chunks::<6>().0.iter()
            {
                let flag = u16::from_le_bytes([flag_lo, flag_hi]);
                let kind = match flag {
                    0 => 0,
                    SECONDARY_ACTUATION => 1,
                    _ => return None,
                };
                if option_hi != 0 || assignments[kind].is_some() {
                    return None;
                }
                let action = self.actions.get(&u16::from_le_bytes([lo, hi]))?;
                let target = match (kind, options, action.as_slice()) {
                    (0, 0x41 | 0x61, [prefix @ .., target]) | (1, 0x61, [prefix @ .., target])
                        if prefix == KEY_ACTION_PREFIX && is_stored_remap_key(*target) =>
                    {
                        StoredRemapTarget::Key(*target)
                    }
                    (0, 0x21 | 0x61, [prefix @ .., lo, hi]) | (1, 0x21, [prefix @ .., lo, hi])
                        if prefix == MEDIA_ACTION_PREFIX =>
                    {
                        StoredRemapTarget::Media(StoredMediaKey::from_usage(u16::from_le_bytes([
                            *lo, *hi,
                        ]))?)
                    }
                    _ => return None,
                };
                assignments[kind] = Some(target);
            }
        }
        if original_enabled == assignments[0].is_some() {
            return None;
        }
        Some(assignments[usize::from(secondary)])
    }
}

fn v2_group(table: &[u8], source: u8) -> Option<Range<usize>> {
    let mut offset = 4;
    while let Some(&[key, count]) = table.get(offset..)?.first_chunk() {
        let next = offset + 2 + 6 * usize::from(count);
        if key == source {
            return Some(offset..next);
        }
        offset = next;
    }
    None
}

impl Device<Native> {
    /// Prepare a simple key assignment and switch the selected slot to the new resources.
    pub fn set_stored_key_remap(
        keyboard: &KeyboardId,
        expected: &StoredAssignments,
        source: u8,
        target: Option<u8>,
        backup: &Path,
    ) -> Result<StoredAssignments, Error> {
        if matches!(
            expected.simple_remap(source),
            Some(Some(StoredRemapTarget::Media(_)))
        ) {
            return Err(Error::StoredRemapProposal);
        }
        Self::set_stored_remap(
            keyboard,
            expected,
            source,
            target.map(StoredRemapTarget::Key),
            backup,
        )
    }

    /// Assign a keyboard or consumer usage to a physical ISO keyboard key.
    pub fn set_stored_remap(
        keyboard: &KeyboardId,
        expected: &StoredAssignments,
        source: u8,
        target: Option<StoredRemapTarget>,
        backup: &Path,
    ) -> Result<StoredAssignments, Error> {
        set_stored_remap(
            || Self::connect_for(keyboard),
            expected,
            source,
            target,
            backup,
        )
    }

    /// Assign a keyboard or consumer usage to the secondary actuation of an ISO magnetic key.
    pub fn set_stored_secondary_remap(
        keyboard: &KeyboardId,
        expected: &StoredAssignments,
        source: u8,
        target: Option<StoredRemapTarget>,
        backup: &Path,
    ) -> Result<StoredAssignments, Error> {
        set_remap(
            || Self::connect_for(keyboard),
            expected,
            source,
            target,
            backup,
            true,
        )
    }

    /// Save several assignment changes in the same slot using one descriptor switch.
    pub fn set_stored_remaps(
        keyboard: &KeyboardId,
        expected: &StoredAssignments,
        changes: &[StoredRemapChange],
        backup: &Path,
    ) -> Result<StoredAssignments, Error> {
        set_remaps(|| Self::connect_for(keyboard), expected, changes, backup)
    }
}

fn set_stored_remap<T: Transport>(
    connect: impl FnMut() -> Result<Device<T>, Error>,
    expected: &StoredAssignments,
    source: u8,
    target: Option<StoredRemapTarget>,
    backup: &Path,
) -> Result<StoredAssignments, Error> {
    set_remap(connect, expected, source, target, backup, false)
}

fn set_remap<T: Transport>(
    connect: impl FnMut() -> Result<Device<T>, Error>,
    expected: &StoredAssignments,
    source: u8,
    target: Option<StoredRemapTarget>,
    backup: &Path,
    secondary: bool,
) -> Result<StoredAssignments, Error> {
    set_remaps(
        connect,
        expected,
        &[StoredRemapChange {
            source,
            secondary,
            target,
        }],
        backup,
    )
}

fn set_remaps<T: Transport>(
    mut connect: impl FnMut() -> Result<Device<T>, Error>,
    expected: &StoredAssignments,
    changes: &[StoredRemapChange],
    backup: &Path,
) -> Result<StoredAssignments, Error> {
    let mut sources = BTreeSet::new();
    let mut edits = Vec::new();
    for &change in changes {
        let StoredRemapChange {
            source,
            secondary,
            target,
        } = change;
        if !sources.insert((source, secondary))
            || matches!(target, Some(StoredRemapTarget::Key(key)) if (!secondary && source == key) || !is_stored_remap_key(key))
        {
            return Err(Error::StoredRemapProposal);
        }
        let saved = expected
            .editable_assignment(source, secondary)
            .ok_or(Error::StoredRemapProposal)?;
        if saved != target {
            edits.push(change);
        }
    }
    let mut device = connect()?;
    require_hardware_mode(&mut device)?;
    let slot = expected.profile.slot;
    if &device.stored_assignments(slot)? != expected {
        return Err(Error::StoredRemapChanged);
    }
    if edits.is_empty() {
        return Ok(expected.clone());
    }
    let secondary_keys: Vec<_> = edits
        .iter()
        .filter(|edit| edit.secondary && edit.target.is_some())
        .filter_map(|edit| crate::iso_actuation_key_id(u16::from(edit.source)))
        .collect();
    let secondary_thresholds = if !secondary_keys.is_empty() {
        let thresholds = device.advanced_actuation(slot)?;
        if [&thresholds.secondary, &thresholds.secondary_reset]
            .into_iter()
            .any(|table| {
                !table.as_ref().is_some_and(|entries| {
                    secondary_keys
                        .iter()
                        .all(|key| entries.iter().any(|entry| entry.key_id == *key))
                })
            })
        {
            return Err(Error::StoredRemapProposal);
        }
        Some(thresholds)
    } else {
        None
    };
    let graph = assignment_graph(&mut device)?;
    if &graph[usize::from(slot - 1)] != expected {
        return Err(Error::StoredRemapChanged);
    }
    let descriptor_id = expected.profile.descriptor_resource;
    if let Some(other) = graph
        .iter()
        .find(|other| references(other, descriptor_id, other.profile.slot != slot))
    {
        return Err(Error::StoredRemapShared(other.profile.slot));
    }
    drop(device);
    let needed = 1
        + usize::from(edits.iter().any(|edit| !edit.secondary))
        + edits.iter().filter(|edit| edit.target.is_some()).count();
    let mut candidates = Vec::with_capacity(needed);
    for candidate in CANDIDATES.rev() {
        if candidate == RESERVED_PROFILE_ID
            || graph.iter().any(|slot| references(slot, candidate, true))
        {
            continue;
        }
        if !probe(&mut connect, expected, candidate)? {
            candidates.push(candidate);
        }
        if candidates.len() == needed {
            break;
        }
    }
    if candidates.len() != needed {
        return Err(Error::StoredRemapCapacity);
    }
    let (plan, descriptor) = remap_payloads(expected, &edits, &candidates)?;
    save_recovery(backup, expected, &candidates, &descriptor)?;
    for (resource, bytes) in &plan {
        let stage = (|| {
            if probe(&mut connect, expected, *resource)? {
                return Err(Error::StoredRemapCapacity);
            }
            let mut device = connect()?;
            require_hardware_mode(&mut device)?;
            if &device.stored_assignments(slot)? != expected {
                return Err(Error::StoredRemapChanged);
            }
            device.session.create_small_resource(*resource, bytes)?;
            verify_payload(&mut device, *resource, bytes)
        })();
        stage.map_err(|source| Error::StoredRemapStage {
            resource: *resource,
            candidates: candidates.clone(),
            backup: backup.to_owned(),
            source: Box::new(source),
        })?;
    }
    let commit = (|| {
        let mut device = connect()?;
        require_hardware_mode(&mut device)?;
        for (resource, bytes) in &plan {
            verify_payload(&mut device, *resource, bytes)?;
        }
        if let Some(thresholds) = &secondary_thresholds
            && &device.advanced_actuation(slot)? != thresholds
        {
            return Err(Error::StoredRemapChanged);
        }
        if assignment_graph(&mut device)? != graph {
            return Err(Error::StoredRemapChanged);
        }
        device
            .session
            .replace_small_resource(descriptor_id, &descriptor)?;
        drop(device);
        let mut device = connect()?;
        let after = assignment_graph(&mut device)?;
        let actual = &after[usize::from(slot - 1)];
        if after
            .iter()
            .zip(&graph)
            .any(|(new, old)| old.profile.slot != slot && new != old)
            || actual.profile != expected.profile
            || actual.descriptor != descriptor
            || edits.iter().any(|edit| {
                actual.editable_assignment(edit.source, edit.secondary) != Some(edit.target)
            })
        {
            return Err(Error::StoredRemapReadback);
        }
        for (resource, bytes) in &plan {
            verify_payload(&mut device, *resource, bytes)?;
        }
        for (resource, bytes) in expected.table.iter().chain(&expected.key_map) {
            verify_payload(&mut device, *resource, bytes)?;
        }
        for (resource, bytes) in &expected.actions {
            verify_payload(&mut device, *resource, bytes)?;
        }
        Ok(actual.clone())
    })();
    commit.map_err(|source| Error::StoredRemapCommit {
        slot,
        candidates,
        backup: backup.to_owned(),
        source: Box::new(source),
    })
}

type RemapPayloads = Vec<(u16, Vec<u8>)>;

fn remap_payloads(
    expected: &StoredAssignments,
    changes: &[StoredRemapChange],
    candidates: &[u16],
) -> Result<(RemapPayloads, Vec<u8>), Error> {
    let mut plan = Vec::new();
    let [table_id, rest @ ..] = candidates else {
        return Err(Error::StoredRemapCapacity);
    };
    let (mut map, action_ids) = if changes.iter().any(|change| !change.secondary) {
        let [map_id, rest @ ..] = rest else {
            return Err(Error::StoredRemapCapacity);
        };
        let (_, map) = expected
            .key_map
            .as_ref()
            .ok_or(Error::StoredRemapProposal)?;
        (Some((*map_id, map.clone())), rest)
    } else {
        (None, rest)
    };
    let mut action_ids = action_ids.iter().copied();
    let mut table = expected
        .table
        .as_ref()
        .map_or_else(|| TABLE_HEADER.to_vec(), |(_, data)| data.clone());
    for &StoredRemapChange {
        source,
        secondary,
        target,
    } in changes
    {
        let position = stored_remap_position(source);
        let flag = if secondary { SECONDARY_ACTUATION } else { 0 };
        let row = if let Some(target) = target {
            let id = action_ids.next().ok_or(Error::StoredRemapCapacity)?;
            let (action, options) = match target {
                StoredRemapTarget::Key(key) => {
                    let mut action = KEY_ACTION_PREFIX.to_vec();
                    action.push(key);
                    (action, if secondary { 0x61 } else { 0x41 })
                }
                StoredRemapTarget::Media(media) => {
                    let mut action = MEDIA_ACTION_PREFIX.to_vec();
                    action.extend(media.usage().to_le_bytes());
                    (action, if secondary { 0x21 } else { 0x61 })
                }
            };
            plan.push((id, action));
            let [lo, hi] = id.to_le_bytes();
            let [flag_lo, flag_hi] = flag.to_le_bytes();
            Some([flag_lo, flag_hi, lo, hi, options, 0])
        } else {
            None
        };
        edit_group(&mut table, position, flag, row);
        if !secondary && let Some((_, map)) = &mut map {
            let offset = 2 + usize::from(position);
            if target.is_some() {
                map[offset] &= !ORIGINAL_FUNCTION;
            } else {
                map[offset] |= ORIGINAL_FUNCTION;
            }
        }
    }
    if table.len() > MAX_STAGED_LENGTH {
        return Err(Error::StoredRemapTableSize);
    }
    assignment_references(*table_id, &table)?;
    plan.push((*table_id, table));
    let mut descriptor = expected.descriptor.clone();
    descriptor[ASSIGNMENT_REFERENCE..ASSIGNMENT_REFERENCE + 2]
        .copy_from_slice(&table_id.to_le_bytes());
    if let Some((map_id, map)) = map {
        plan.push((map_id, map));
        descriptor[KEY_MAP_REFERENCE..KEY_MAP_REFERENCE + 2].copy_from_slice(&map_id.to_le_bytes());
    }
    Ok((plan, descriptor))
}

fn edit_group(table: &mut Vec<u8>, position: u8, flag: u16, row: Option<[u8; 6]>) {
    let group = v2_group(table, position).unwrap_or(table.len()..table.len());
    let mut rows = if group.is_empty() {
        Vec::new()
    } else {
        table[group.start + 2..group.end].to_vec()
    };
    let flags = flag.to_le_bytes();
    let index = rows
        .as_chunks::<6>()
        .0
        .iter()
        .position(|row| row[..2] == flags);
    let offset = index.map_or(rows.len(), |index| index * 6);
    let record = offset..offset + usize::from(index.is_some()) * 6;
    rows.splice(record, row.into_iter().flatten());
    if rows.is_empty() {
        table.drain(group);
    } else {
        table.splice(
            group,
            [position, (rows.len() / 6) as u8].into_iter().chain(rows),
        );
    }
}

fn require_hardware_mode<T: Transport>(device: &mut Device<T>) -> Result<(), Error> {
    device.require_onboard_memory()?;
    if device.session.read(Read::DeviceMode)?.value() != 1 {
        return Err(Error::StoredRemapMode);
    }
    Ok(())
}

fn assignment_graph<T: Transport>(device: &mut Device<T>) -> Result<Vec<StoredAssignments>, Error> {
    device
        .profile_descriptor_snapshots()?
        .into_iter()
        .map(|(profile, descriptor)| {
            let snapshot = device.stored_assignments(profile.slot)?;
            if snapshot.profile != profile || snapshot.descriptor != descriptor {
                return Err(Error::StoredRemapChanged);
            }
            Ok(snapshot)
        })
        .collect()
}

fn references(slot: &StoredAssignments, resource: u16, include_descriptor: bool) -> bool {
    include_descriptor && slot.profile.descriptor_resource == resource
        || slot.entries.iter().any(|entry| entry.resource == resource)
        || slot.descriptor[2..30]
            .as_chunks::<2>()
            .0
            .iter()
            .chain(
                slot.descriptor[profile_extension_offset(&slot.descriptor)..]
                    .as_chunks::<2>()
                    .0,
            )
            .any(|&word| u16::from_le_bytes(word) == resource)
}

fn probe<T: Transport>(
    connect: &mut impl FnMut() -> Result<Device<T>, Error>,
    expected: &StoredAssignments,
    candidate: u16,
) -> Result<bool, Error> {
    let mut device = connect()?;
    if device
        .session
        .read_resource(expected.profile.descriptor_resource, MAX_DESCRIPTOR_LENGTH)?
        != expected.descriptor
    {
        return Err(Error::StoredRemapChanged);
    }
    Ok(device.session.probe_resource_exists(candidate)?)
}

fn verify_payload<T: Transport>(
    device: &mut Device<T>,
    resource: u16,
    bytes: &[u8],
) -> Result<(), Error> {
    if device.session.read_resource(resource, 8192)? != bytes {
        return Err(Error::StoredRemapReadback);
    }
    Ok(())
}

fn save_recovery(
    path: &Path,
    expected: &StoredAssignments,
    candidates: &[u16],
    descriptor: &[u8],
) -> Result<(), Error> {
    let saved = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        writeln!(file, "SPM key remap recovery version 1")?;
        writeln!(file, "Slot {}", expected.profile.slot)?;
        writeln!(
            file,
            "Descriptor resource {:04X}",
            expected.profile.descriptor_resource
        )?;
        writeln!(file, "Candidate resources {candidates:04X?}")?;
        writeln!(file, "Original descriptor {:02X?}", expected.descriptor)?;
        writeln!(file, "Proposed descriptor {descriptor:02X?}")?;
        file.sync_all()
    })();
    saved.map_err(|source| Error::StoredRemapBackup {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ProfileSlot,
        assignments::{StoredAssignment, parse_action},
    };
    use corsair_protocol::Session;
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        rc::Rc,
        sync::atomic::{AtomicU64, Ordering},
        time::Duration,
    };

    type Resources = Rc<RefCell<BTreeMap<u16, Vec<u8>>>>;

    struct MockRemap {
        files: Resources,
        opened: Option<u16>,
        fail_creation: bool,
    }

    impl Transport for MockRemap {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            reply[2] = request[2];
            if request == Read::DeviceMode.report() {
                reply[4] = 1;
                return Ok(());
            }
            match request[2..6] {
                [0x0b, lo, hi, _] => {
                    let id = u16::from_le_bytes([lo, hi]);
                    if self.fail_creation && id == 0x7ffc {
                        reply[3] = 5;
                    } else {
                        assert!(self.files.borrow_mut().insert(id, Vec::new()).is_none());
                    }
                }
                [0x0d, 0 | 2, lo, hi] => {
                    let id = u16::from_le_bytes([lo, hi]);
                    if self.files.borrow().contains_key(&id) {
                        self.opened = Some(id);
                    } else {
                        reply[3] = 6;
                    }
                }
                [0x09, 0 | 2, _, _] => {
                    let len = self.files.borrow()[&self.opened.unwrap()].len() as u32;
                    reply[6..10].copy_from_slice(&len.to_le_bytes());
                }
                [0x08, 0, _, _] => {
                    let files = self.files.borrow();
                    let data = &files[&self.opened.unwrap()];
                    reply[4..4 + data.len()].copy_from_slice(data);
                }
                [0x06, 2, _, _] => {
                    let id = self.opened.unwrap();
                    assert!(id == 0x6d60 || CANDIDATES.contains(&id));
                    let len = u32::from_le_bytes(request[4..8].try_into().unwrap()) as usize;
                    self.files
                        .borrow_mut()
                        .insert(id, request[8..8 + len].to_vec());
                }
                [0x05, 0x01, 0 | 2, _] => assert!(self.opened.take().is_some()),
                _ => panic!("unexpected report {:?}", &request[..8]),
            }
            Ok(())
        }
    }

    fn connector(
        files: Resources,
        fail_creation: bool,
    ) -> impl FnMut() -> Result<Device<MockRemap>, Error> {
        move || {
            Ok(Device {
                session: Session::new(MockRemap {
                    files: files.clone(),
                    opened: None,
                    fail_creation,
                }),
                identity: crate::Identity {
                    vid: crate::VID,
                    pid: crate::PID,
                    firmware: crate::KNOWN_FIRMWARE,
                    region: crate::Region::Iso,
                },
            })
        }
    }

    fn mock_files(old: &StoredAssignments) -> Resources {
        let mut files = BTreeMap::new();
        let mut index = vec![0x13, 0, 5, 0];
        for id in 0x6d60..=0x6d65_u16 {
            if id == 0x6d63 || id == 0x6d64 {
                continue;
            }
            index.extend(id.to_le_bytes());
            files.insert(id, old.descriptor.clone());
        }
        index.extend(0x6d66_u16.to_le_bytes());
        files.insert(0x6d66, old.descriptor.clone());
        files.insert(0x000f, index);
        for (resource, bytes) in old.table.iter().chain(&old.key_map) {
            files.insert(*resource, bytes.clone());
        }
        Rc::new(RefCell::new(files))
    }

    #[test]
    fn verifies_staged_remap_and_preserves_sibling_slots_on_commit_or_failure() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for fail_creation in [false, true] {
            let files = mock_files(&snapshot());
            let old = files.borrow().clone();
            let mut connect = connector(files.clone(), fail_creation);
            let expected = connect().unwrap().stored_assignments(1).unwrap();
            let backup = std::env::temp_dir().join(format!(
                "spm-remap-test-{}-{}.txt",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            let result = set_stored_remap(
                connect,
                &expected,
                4,
                Some(StoredRemapTarget::Key(7)),
                &backup,
            );
            let log = std::fs::read_to_string(&backup).unwrap();
            std::fs::remove_file(backup).unwrap();
            assert!(log.contains("Candidate resources [7FFC, 7FFB, 7FFA]"));
            if fail_creation {
                assert!(matches!(
                    result,
                    Err(Error::StoredRemapStage {
                        resource: 0x7ffc,
                        ..
                    })
                ));
                assert_eq!(files.borrow()[&0x6d60], old[&0x6d60]);
            } else {
                assert_eq!(result.unwrap().simple_key_remap(4), Some(Some(7)));
                assert_eq!(files.borrow()[&0x6d60][6..8], [0xfc, 0x7f]);
                assert_eq!(files.borrow()[&0x6d60][14..16], [0xfb, 0x7f]);
            }
            for (id, bytes) in old {
                if id != 0x6d60 {
                    assert_eq!(files.borrow()[&id], bytes);
                }
            }
        }
    }

    fn snapshot() -> StoredAssignments {
        let mut descriptor = vec![0; 33];
        descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
        descriptor[6..8].copy_from_slice(&0x6d63_u16.to_le_bytes());
        descriptor[14..16].copy_from_slice(&0x6d64_u16.to_le_bytes());
        descriptor[24..26].copy_from_slice(&0x6d69_u16.to_le_bytes());
        let mut map = KEY_MAP_HEADER.to_vec();
        map.resize(KEY_MAP_LENGTH, 0x3b);
        StoredAssignments {
            profile: ProfileSlot {
                slot: 1,
                name: String::new(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            entries: Vec::new(),
            descriptor,
            table: Some((0x6d63, TABLE_HEADER.to_vec())),
            key_map: Some((0x6d64, map)),
            actions: BTreeMap::new(),
        }
    }

    fn add_group(snapshot: &mut StoredAssignments, source: u8, target: u8, option: u8) {
        let id = 0x6d70 + u16::from(source);
        let [lo, hi] = id.to_le_bytes();
        let mut action = KEY_ACTION_PREFIX.to_vec();
        action.push(target);
        snapshot
            .table
            .as_mut()
            .unwrap()
            .1
            .extend([source, 1, 0, 0, lo, hi, option, 0]);
        snapshot.entries.push(StoredAssignment {
            position: source,
            resource: id,
            action: parse_action(id, &action).unwrap(),
        });
        snapshot.key_map.as_mut().unwrap().1[2 + usize::from(source)] &= !ORIGINAL_FUNCTION;
        snapshot.actions.insert(id, action);
    }

    #[test]
    fn stages_secondary_remaps_without_replacing_the_key_map_or_primary_action() {
        let mut initial = snapshot();
        initial.descriptor.resize(37, 0);
        initial.descriptor[26..28].copy_from_slice(&0x6d6a_u16.to_le_bytes());
        initial.descriptor[35..37].copy_from_slice(&0x6d98_u16.to_le_bytes());
        let files = mock_files(&initial);
        {
            let mut raw = files.borrow_mut();
            raw.insert(0x6d69, vec![0x30, 0, 1, 4, 1, 20]);
            raw.insert(0x6d6a, vec![0x30, 0, 1, 4, 0, 30]);
            raw.insert(0x6d98, vec![0x30, 0, 1, 4, 0, 29]);
        }
        let mut connect = connector(files.clone(), false);
        let expected = connect().unwrap().stored_assignments(1).unwrap();
        assert_eq!(expected.simple_secondary_remap(4), Some(None));
        assert_eq!(expected.simple_secondary_remap(0x45), None);
        let backup = std::env::temp_dir().join(format!(
            "spm-secondary-remap-test-{}.txt",
            std::process::id()
        ));
        let saved = set_remap(
            &mut connect,
            &expected,
            4,
            Some(StoredRemapTarget::Key(5)),
            &backup,
            true,
        )
        .unwrap();
        std::fs::remove_file(&backup).unwrap();
        assert_eq!(saved.key_map, expected.key_map);
        assert_eq!(saved.simple_key_remap(4), Some(None));
        assert_eq!(saved.activation_flags(), Some(vec![0x20]));
        assert_eq!(
            saved.simple_secondary_remap(4),
            Some(Some(StoredRemapTarget::Key(5)))
        );
        assert_eq!(
            saved.table.as_ref().unwrap().1,
            [0x2d, 0, 0, 0, 4, 1, 0x20, 0, 0xfb, 0x7f, 0x61, 0]
        );
        let both = set_stored_remap(
            &mut connect,
            &saved,
            4,
            Some(StoredRemapTarget::Key(6)),
            &backup,
        )
        .unwrap();
        std::fs::remove_file(&backup).unwrap();
        assert_eq!(both.simple_key_remap(4), Some(Some(6)));
        assert_eq!(both.activation_flags(), Some(vec![0x20, 0]));
        assert_eq!(
            both.simple_secondary_remap(4),
            Some(Some(StoredRemapTarget::Key(5)))
        );
        let media = set_remap(
            &mut connect,
            &both,
            4,
            Some(StoredRemapTarget::Media(StoredMediaKey::Mute)),
            &backup,
            true,
        )
        .unwrap();
        std::fs::remove_file(&backup).unwrap();
        assert_eq!(media.simple_key_remap(4), Some(Some(6)));
        assert_eq!(
            media.simple_secondary_remap(4),
            Some(Some(StoredRemapTarget::Media(StoredMediaKey::Mute)))
        );
        assert_eq!(media.key_map, both.key_map);
        let rows = &media.table.as_ref().unwrap().1;
        assert_eq!(&rows[6..8], &[0x20, 0]);
        assert_eq!(&rows[10..12], &[0x21, 0]);
        assert_eq!(&rows[12..18], &both.table.as_ref().unwrap().1[12..18]);
        let removed = set_remap(&mut connect, &media, 4, None, &backup, true).unwrap();
        std::fs::remove_file(&backup).unwrap();
        assert_eq!(removed.simple_key_remap(4), Some(Some(6)));
        assert_eq!(removed.simple_secondary_remap(4), Some(None));
        assert_eq!(removed.key_map, media.key_map);
        assert_eq!(files.borrow()[&0x6d6a], [0x30, 0, 1, 4, 0, 30]);
        assert_eq!(files.borrow()[&0x6d98], [0x30, 0, 1, 4, 0, 29]);
    }

    #[test]
    fn saves_multiple_sources_and_actuation_points_in_one_profile() {
        let mut initial = snapshot();
        initial.descriptor.resize(37, 0);
        initial.descriptor[26..28].copy_from_slice(&0x6d6a_u16.to_le_bytes());
        initial.descriptor[35..37].copy_from_slice(&0x6d98_u16.to_le_bytes());
        add_group(&mut initial, 8, 9, 0x41);
        let files = mock_files(&initial);
        {
            let mut raw = files.borrow_mut();
            raw.extend(initial.actions.clone());
            raw.insert(0x6d69, vec![0x30, 0, 1, 4, 1, 20]);
            raw.insert(0x6d6a, vec![0x30, 0, 1, 4, 0, 30]);
            raw.insert(0x6d98, vec![0x30, 0, 1, 4, 0, 29]);
        }
        let before = files.borrow().clone();
        let mut connect = connector(files.clone(), false);
        let expected = connect().unwrap().stored_assignments(1).unwrap();
        let backup =
            std::env::temp_dir().join(format!("spm-multi-remap-test-{}.txt", std::process::id()));
        let changes = [
            StoredRemapChange {
                source: 4,
                secondary: false,
                target: Some(StoredRemapTarget::Key(6)),
            },
            StoredRemapChange {
                source: 8,
                secondary: false,
                target: None,
            },
            StoredRemapChange {
                source: 4,
                secondary: true,
                target: Some(StoredRemapTarget::Media(StoredMediaKey::Mute)),
            },
        ];
        let duplicate = [changes[0], changes[0]];
        assert!(matches!(
            set_remaps(&mut connect, &expected, &duplicate, &backup),
            Err(Error::StoredRemapProposal)
        ));
        assert_eq!(*files.borrow(), before);
        let saved = set_remaps(&mut connect, &expected, &changes, &backup).unwrap();
        std::fs::remove_file(backup).unwrap();
        assert_eq!(saved.simple_key_remap(4), Some(Some(6)));
        assert_eq!(saved.simple_key_remap(8), Some(None));
        assert_eq!(saved.simple_secondary_remap(4), Some(changes[2].target));
        assert_eq!(saved.activation_flags(), Some(vec![0, 0x20]));
        assert_eq!(files.borrow().len(), before.len() + 4);
        for (id, bytes) in before {
            if id != expected.profile.descriptor_resource {
                assert_eq!(files.borrow()[&id], bytes);
            }
        }
    }

    #[test]
    fn stages_exact_simple_v2_record_payloads_for_an_empty_profile() {
        let old = snapshot();
        let source = 0x04;
        let target = 0x1a;
        assert_eq!(old.simple_key_remap(source), Some(None));
        let (plan, descriptor) = remap_payloads(
            &old,
            &[StoredRemapChange {
                source,
                secondary: false,
                target: Some(StoredRemapTarget::Key(target)),
            }],
            &[0x7ffc, 0x7ffb, 0x7ffa],
        )
        .unwrap();
        assert_eq!(
            plan[0],
            (0x7ffa, vec![0x6e, 7, 1, 0, 0, 0, 0, 0, 1, target])
        );
        assert_eq!(
            plan[1],
            (
                0x7ffc,
                vec![0x2d, 0, 0, 0, source, 1, 0, 0, 0xfa, 0x7f, 0x41, 0]
            )
        );
        let mut map = old.key_map.as_ref().unwrap().1.clone();
        map[6] = 0x3a;
        assert_eq!(plan[2], (0x7ffb, map));
        let mut expected = old.descriptor;
        expected[6..8].copy_from_slice(&[0xfc, 0x7f]);
        expected[14..16].copy_from_slice(&[0xfb, 0x7f]);
        assert_eq!(descriptor, expected);
    }

    #[test]
    fn stages_first_assignment_for_profiles_without_an_original_table() {
        let mut old = snapshot();
        old.descriptor[6..8].fill(0);
        old.table = None;
        old.key_map.as_mut().unwrap().1[6] = 0x39;
        let files = mock_files(&old);
        let mut connect = connector(files.clone(), false);
        let expected = connect().unwrap().stored_assignments(1).unwrap();
        assert_eq!(expected.simple_key_remap(4), Some(None));
        assert!(expected.table.is_none());
        let backup = std::env::temp_dir().join(format!(
            "spm-remap-no-table-test-{}.txt",
            std::process::id(),
        ));
        let result = set_stored_remap(
            connect,
            &expected,
            4,
            Some(StoredRemapTarget::Key(7)),
            &backup,
        );
        std::fs::remove_file(backup).unwrap();
        let actual = result.unwrap();
        assert_eq!(actual.simple_key_remap(4), Some(Some(7)));
        assert_eq!(actual.key_map.unwrap().1[6], 0x38);
        assert_eq!(
            actual.table.unwrap().1,
            [0x2d, 0, 0, 0, 4, 1, 0, 0, 0xfa, 0x7f, 0x41, 0]
        );
        assert_eq!(files.borrow()[&0x6d61][6..8], [0, 0]);
    }

    #[test]
    fn updates_and_restores_a_simple_group_without_touching_sibling_assignments() {
        let mut old = snapshot();
        add_group(&mut old, 4, 7, 0x41);
        add_group(&mut old, 8, 9, 0x21);
        old.key_map.as_mut().unwrap().1[6] = 0xba;
        assert_eq!(old.simple_key_remap(4), Some(Some(7)));
        assert_eq!(old.simple_key_remap(8), None);
        let old_table = &old.table.as_ref().unwrap().1;
        let old_map = &old.key_map.as_ref().unwrap().1;
        let (plan, _) = remap_payloads(
            &old,
            &[StoredRemapChange {
                source: 4,
                secondary: false,
                target: Some(StoredRemapTarget::Key(0x1f)),
            }],
            &[0x7ffc, 0x7ffb, 0x7ffa],
        )
        .unwrap();
        assert_eq!(&plan[1].1[12..], &old_table[12..]);
        assert_eq!(plan[1].1[8..10], [0xfa, 0x7f]);
        assert_eq!(&plan[2].1, old_map);

        let (plan, _) = remap_payloads(
            &old,
            &[StoredRemapChange {
                source: 4,
                secondary: false,
                target: None,
            }],
            &[0x7ffc, 0x7ffb],
        )
        .unwrap();
        assert_eq!(&plan[0].1[4..], &old_table[12..]);
        let mut restored = old_map.clone();
        restored[6] = 0xbb;
        assert_eq!(plan[1].1, restored);
    }

    #[test]
    fn refuses_unsupported_source_namespaces_and_key_maps() {
        let mut old = snapshot();
        assert_eq!(old.simple_key_remap(0xe7), None);
        assert_eq!(old.simple_key_remap(0x31), None);
        assert_eq!(old.simple_key_remap(0x46), None);
        assert_eq!(old.simple_key_remap(0x7a), None);
        old.key_map.as_mut().unwrap().1[6] &= !ORIGINAL_FUNCTION;
        assert_eq!(old.simple_key_remap(4), None);
        old.key_map.as_mut().unwrap().1[0] = 0xff;
        assert_eq!(old.simple_key_remap(8), None);
    }

    #[test]
    fn stages_modifiers_media_and_named_keys_using_distinct_wire_namespaces() {
        let files = mock_files(&snapshot());
        let mut connect = connector(files.clone(), false);
        let expected = connect().unwrap().stored_assignments(1).unwrap();
        for (physical, usage) in (0x69..=0x6f).zip(0xe0..=0xe6) {
            assert_eq!(stored_remap_source_usage(physical), usage);
            assert_eq!(expected.simple_remap(usage), Some(None));
        }
        let backup =
            std::env::temp_dir().join(format!("spm-remap-media-test-{}.txt", std::process::id(),));
        let result = set_stored_remap(
            connect,
            &expected,
            0xe1,
            Some(StoredRemapTarget::Media(StoredMediaKey::Mute)),
            &backup,
        );
        std::fs::remove_file(&backup).unwrap();
        let saved = result.unwrap();
        assert_eq!(
            saved.simple_remap(0xe1),
            Some(Some(StoredRemapTarget::Media(StoredMediaKey::Mute)))
        );
        assert_eq!(saved.simple_key_remap(0xe1), None);
        assert_eq!(saved.entries[0].position, 0x6a);
        let mut expected_map = expected.key_map.as_ref().unwrap().1.clone();
        expected_map[2 + 0x6a] = 0x3a;
        assert_eq!(saved.key_map.as_ref().unwrap().1, expected_map);
        assert_eq!(
            saved.table.as_ref().unwrap().1,
            [0x2d, 0, 0, 0, 0x6a, 1, 0, 0, 0xfa, 0x7f, 0x61, 0]
        );
        assert_eq!(
            files.borrow()[&0x7ffa],
            [0x6e, 7, 3, 0, 0, 0, 0, 0, 0xe2, 0]
        );

        let result = set_stored_remap(
            connector(files.clone(), false),
            &saved,
            0x49,
            Some(StoredRemapTarget::Key(0x45)),
            &backup,
        );
        std::fs::remove_file(&backup).unwrap();
        let saved = result.unwrap();
        assert_eq!(saved.simple_key_remap(0x49), Some(Some(0x45)));
        assert_eq!(
            saved.simple_remap(0xe1),
            Some(Some(StoredRemapTarget::Media(StoredMediaKey::Mute)))
        );

        let result = set_stored_remap(connector(files.clone(), false), &saved, 0xe1, None, &backup);
        std::fs::remove_file(&backup).unwrap();
        let restored = result.unwrap();
        assert_eq!(restored.simple_remap(0xe1), Some(None));
        assert_eq!(restored.simple_key_remap(0x49), Some(Some(0x45)));
        let position = 2 + 0x6a;
        assert_eq!(restored.key_map.unwrap().1[position], 0x3b);
    }

    #[test]
    fn treats_ordinary_and_consumer_output_codes_as_separate_actions() {
        let mut old = snapshot();
        add_group(&mut old, 0x64, 0xe2, 0x41);
        assert_eq!(
            old.simple_remap(0x64),
            Some(Some(StoredRemapTarget::Key(0xe2)))
        );
        let resource = old.entries[0].resource;
        let mut action = MEDIA_ACTION_PREFIX.to_vec();
        action.extend(0x00e2_u16.to_le_bytes());
        old.actions.insert(resource, action);
        assert_eq!(old.simple_remap(0x64), None);
        old.table.as_mut().unwrap().1[10] = 0x61;
        assert_eq!(
            old.simple_remap(0x64),
            Some(Some(StoredRemapTarget::Media(StoredMediaKey::Mute)))
        );
        assert_eq!(StoredMediaKey::from_usage(0x01e2), None);
        for media in StoredMediaKey::ALL {
            assert_eq!(StoredMediaKey::from_usage(media.usage()), Some(media));
        }
    }
}

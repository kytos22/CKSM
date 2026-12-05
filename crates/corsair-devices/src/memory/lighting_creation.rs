use super::lighting_recovery::save_lighting_recovery;
use super::{
    Device, Error, INDEX, MAX_DESCRIPTOR_BYTES, STATIC_BYTES, STATIC_HEADER, STATIC_KEYS,
    StaticLightingLayer, StoredLighting, lighting_index, mapped_lighting_key, parse_descriptor,
    profile_extension_offset, related_resource,
};
use crate::{KeyboardId, LightingPreset};
use corsair_hid::{Native, Transport};
use corsair_protocol::{REPORT_BYTES, Read};
use std::path::Path;

const MAX_LAYERS: usize = 20;
pub(super) const MAX_SMALL_RESOURCE: usize = REPORT_BYTES - 8;
const CANDIDATE_IDS: std::ops::RangeInclusive<u16> = 0x7f80..=0x7ffc;
const RESERVED_PROFILE_ID: u16 = 28049;

struct StaticLightingPlan {
    payloads: Vec<Vec<u8>>,
    resources: Vec<Option<u16>>,
}

impl StoredLighting {
    pub fn paintable_static_base(&self) -> Option<&StaticLightingLayer> {
        let (base, overlays) = self.editable_static_layers()?.split_last()?;
        (base.key_ids.len() == STATIC_KEYS
            && overlays.iter().all(|layer| {
                layer
                    .key_ids
                    .iter()
                    .all(|&key| mapped_lighting_key(key) && base.key_ids.contains(&key))
            }))
        .then_some(base)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct LightingLinks {
    pub(super) descriptor_id: u16,
    pub(super) descriptor: Vec<u8>,
    pub(super) index: Vec<u8>,
    pub(super) resources: Vec<u16>,
}

impl LightingLinks {
    pub(super) fn references(&self, resource: u16) -> bool {
        self.descriptor_id == resource
            || self.resources.contains(&resource)
            || self.descriptor[2..30]
                .as_chunks::<2>()
                .0
                .iter()
                .chain(
                    self.descriptor[profile_extension_offset(&self.descriptor)..]
                        .as_chunks::<2>()
                        .0,
                )
                .any(|&word| u16::from_le_bytes(word) == resource)
    }
}

impl Device<Native> {
    /// Stage edits to a static stack with a full-keyboard base.
    ///
    /// The draft is ordered from the top overlay to the base. Use resource ID
    /// zero for new overlays and retain IDs for unchanged layers. The recovery
    /// file must name a new file.
    pub fn create_static_lighting(
        keyboard: &KeyboardId,
        expected: &StoredLighting,
        proposed: &[StaticLightingLayer],
        backup: &Path,
    ) -> Result<StoredLighting, Error> {
        create_static_lighting(
            || Self::connect_for(keyboard),
            keyboard,
            expected,
            proposed,
            backup,
        )
    }

    /// Replace the selected slot's lighting stack with one preset.
    ///
    /// The original lighting resources remain available for recovery.
    pub fn replace_lighting_preset(
        keyboard: &KeyboardId,
        expected: &StoredLighting,
        preset: &LightingPreset,
        backup: &Path,
    ) -> Result<StoredLighting, Error> {
        replace_lighting_preset(
            || Self::connect_for(keyboard),
            keyboard,
            expected,
            preset,
            backup,
        )
    }
}

fn replace_lighting_preset<T: Transport>(
    mut connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    expected: &StoredLighting,
    preset: &LightingPreset,
    backup: &Path,
) -> Result<StoredLighting, Error> {
    let bytes = preset.preset_bytes()?;
    if bytes.is_empty() || bytes.len() > MAX_SMALL_RESOURCE {
        return Err(Error::LightingPresetProposal);
    }
    if let ([layer], [existing]) = (
        expected.layers.as_slice(),
        expected.resource_bytes.as_slice(),
    ) && layer.activation_flags == 8
        && existing == &bytes
    {
        let mut device = connect()?;
        require_hardware_mode(&mut device)?;
        let current = device.stored_lighting(expected.profile.slot)?;
        if &current != expected {
            return Err(Error::StaticLightingChanged);
        }
        return Ok(current);
    }
    stage_lighting(
        connect,
        keyboard,
        expected,
        vec![bytes],
        |effect_ids| {
            let [lo, hi] = effect_ids[0].to_le_bytes();
            vec![0x69, 0x6c, 1, 0, 8, 0, lo, hi]
        },
        backup,
    )
}

fn create_static_lighting<T: Transport>(
    connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    expected: &StoredLighting,
    proposed: &[StaticLightingLayer],
    backup: &Path,
) -> Result<StoredLighting, Error> {
    let StaticLightingPlan {
        payloads,
        resources,
    } = creation_payloads(expected, proposed)?;
    stage_lighting(
        connect,
        keyboard,
        expected,
        payloads,
        |effect_ids| {
            let mut effect_ids = effect_ids.iter().copied();
            let mut index = vec![0x69, 0x6c, resources.len() as u8, 0];
            for resource in resources {
                let resource = resource.unwrap_or_else(|| effect_ids.next().unwrap());
                index.extend([8, 0]);
                index.extend(resource.to_le_bytes());
            }
            index
        },
        backup,
    )
}

pub(super) fn stage_animated_lighting<T: Transport>(
    connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    expected: &StoredLighting,
    index: usize,
    bytes: Vec<u8>,
    backup: &Path,
) -> Result<StoredLighting, Error> {
    let layer = expected
        .layers
        .get(index)
        .ok_or(Error::AnimatedLightingProposal)?;
    let entry = expected
        .index
        .get(4..)
        .and_then(|entries| entries.as_chunks::<4>().0.get(index))
        .ok_or(Error::AnimatedLightingProposal)?;
    if entry[2..4] != layer.resource.to_le_bytes()
        || expected.descriptor.len() > MAX_SMALL_RESOURCE
        || expected.index.len() > MAX_SMALL_RESOURCE
        || bytes.len() > MAX_SMALL_RESOURCE
    {
        return Err(Error::AnimatedLightingProposal);
    }
    stage_lighting(
        connect,
        keyboard,
        expected,
        vec![bytes],
        |effect_ids| {
            let mut new_index = expected.index.clone();
            let offset = 4 + 4 * index;
            new_index[offset + 2..offset + 4].copy_from_slice(&effect_ids[0].to_le_bytes());
            new_index
        },
        backup,
    )
}

fn stage_lighting<T: Transport>(
    mut connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    expected: &StoredLighting,
    mut payloads: Vec<Vec<u8>>,
    build_index: impl FnOnce(&[u16]) -> Vec<u8>,
    backup: &Path,
) -> Result<StoredLighting, Error> {
    if expected.descriptor.len() > MAX_SMALL_RESOURCE {
        return Err(Error::LightingCreationProposal);
    }
    let slot = expected.profile.slot;
    let mut device = connect()?;
    require_hardware_mode(&mut device)?;
    if &device.stored_lighting(slot)? != expected {
        return Err(Error::StaticLightingChanged);
    }
    let links = device.lighting_links()?;
    drop(device);
    let selected = usize::from(slot - 1);
    let original_descriptor = &links[selected];
    if original_descriptor.descriptor != expected.descriptor
        || original_descriptor.index != expected.index
    {
        return Err(Error::StaticLightingChanged);
    }
    for (index, link) in links.iter().enumerate() {
        if index != selected && link.references(original_descriptor.descriptor_id) {
            return Err(Error::StaticLightingShared(index as u8 + 1));
        }
    }

    let mut candidates = Vec::new();
    for candidate in CANDIDATE_IDS.rev() {
        if candidate == RESERVED_PROFILE_ID || links.iter().any(|link| link.references(candidate)) {
            continue;
        }
        let mut probe = connect()?;
        if probe
            .session
            .read_resource(original_descriptor.descriptor_id, MAX_DESCRIPTOR_BYTES)?
            != original_descriptor.descriptor
        {
            return Err(Error::StaticLightingChanged);
        }
        if !probe.session.probe_resource_exists(candidate)? {
            candidates.push(candidate);
        }
        // An absent OPEN invalidates this HID session. Every probe gets a new one.
        drop(probe);
        if candidates.len() == payloads.len() + 1 {
            break;
        }
    }
    if candidates.len() != payloads.len() + 1 {
        return Err(Error::LightingCreationCapacity);
    }
    let (&new_index, effect_ids) = candidates
        .split_last()
        .ok_or(Error::LightingCreationCapacity)?;
    let new_index_bytes = build_index(effect_ids);
    if new_index_bytes.len() > MAX_SMALL_RESOURCE {
        return Err(Error::LightingCreationProposal);
    }
    let effects: Vec<_> = lighting_index(new_index, &new_index_bytes)?
        .into_iter()
        .map(|(_, resource)| resource)
        .collect();
    let verified_bytes = effects
        .iter()
        .map(|resource| {
            if let Some(position) = effect_ids
                .iter()
                .position(|candidate| candidate == resource)
            {
                return Ok(payloads[position].clone());
            }
            expected
                .layers
                .iter()
                .position(|layer| &layer.resource == resource)
                .and_then(|position| expected.resource_bytes.get(position))
                .cloned()
                .ok_or(Error::LightingCreationProposal)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut new_descriptor = original_descriptor.descriptor.clone();
    new_descriptor[12..14].copy_from_slice(&new_index.to_le_bytes());
    save_lighting_recovery(backup, keyboard, expected, &candidates, &new_descriptor)?;
    payloads.push(new_index_bytes.clone());

    for (&resource, bytes) in candidates.iter().zip(&payloads) {
        let result = (|| {
            // Recheck the candidate immediately before staging without reusing
            // the session whose absent OPEN was just observed.
            let mut probe = connect()?;
            if probe
                .session
                .read_resource(original_descriptor.descriptor_id, MAX_DESCRIPTOR_BYTES)?
                != original_descriptor.descriptor
            {
                return Err(Error::StaticLightingChanged);
            }
            if probe.session.probe_resource_exists(resource)? {
                return Err(Error::StaticLightingShared(slot));
            }
            drop(probe);
            let mut device = connect()?;
            require_hardware_mode(&mut device)?;
            if device.lighting_links()? != links {
                return Err(Error::StaticLightingChanged);
            }
            device.session.create_small_resource(resource, bytes)?;
            if device
                .session
                .read_resource(resource, MAX_SMALL_RESOURCE as u16)?
                != *bytes
            {
                return Err(Error::StaticLightingReadback);
            }
            Ok(())
        })();
        result.map_err(|source| Error::LightingCreationStage {
            resource,
            candidates: candidates.clone(),
            backup: backup.to_owned(),
            source: Box::new(source),
        })?;
    }

    let commit = (|| {
        let mut device = connect()?;
        require_hardware_mode(&mut device)?;
        for (&resource, bytes) in candidates.iter().zip(&payloads) {
            if device
                .session
                .read_resource(resource, MAX_SMALL_RESOURCE as u16)?
                != *bytes
            {
                return Err(Error::StaticLightingReadback);
            }
        }
        if &device.stored_lighting(slot)? != expected || device.lighting_links()? != links {
            return Err(Error::StaticLightingChanged);
        }
        device
            .session
            .replace_small_resource(original_descriptor.descriptor_id, &new_descriptor)?;
        drop(device);

        let mut device = connect()?;
        let actual = device.stored_lighting(slot)?;
        let mut after = links.clone();
        after[selected].descriptor = new_descriptor;
        after[selected].index = new_index_bytes;
        after[selected].resources = effects;
        if device.lighting_links()? != after {
            return Err(Error::StaticLightingReadback);
        }
        let old_index = u16::from_le_bytes([expected.descriptor[12], expected.descriptor[13]]);
        if actual.profile != expected.profile
            || actual.resource_bytes != verified_bytes
            || old_index != 0 && device.session.read_resource(old_index, 260)? != expected.index
        {
            return Err(Error::StaticLightingReadback);
        }
        for (layer, bytes) in expected.layers.iter().zip(&expected.resource_bytes) {
            if device.session.read_resource(layer.resource, 2048)? != *bytes {
                return Err(Error::StaticLightingReadback);
            }
        }
        Ok(actual)
    })();
    commit.map_err(|source| Error::LightingCreationCommit {
        slot,
        candidates,
        backup: backup.to_owned(),
        source: Box::new(source),
    })
}

fn creation_payloads(
    expected: &StoredLighting,
    proposed: &[StaticLightingLayer],
) -> Result<StaticLightingPlan, Error> {
    let Some(base) = expected.paintable_static_base() else {
        return Err(Error::LightingCreationProposal);
    };
    let Some((new_base, overlays)) = proposed.split_last() else {
        return Err(Error::LightingCreationProposal);
    };
    let original_base = expected
        .resource_bytes
        .last()
        .ok_or(Error::LightingCreationProposal)?;
    if proposed.len() > MAX_LAYERS
        || expected.descriptor.len() > MAX_SMALL_RESOURCE
        || original_base.len() != usize::from(STATIC_BYTES)
        || new_base.resource != base.resource
        || new_base.key_ids != base.key_ids
    {
        return Err(Error::LightingCreationProposal);
    }
    let mut seen = [false; 256];
    let mut payloads = Vec::with_capacity(proposed.len());
    let mut resources = Vec::with_capacity(proposed.len());
    let current = expected.editable_static_layers().unwrap();
    for overlay in overlays {
        if overlay.key_ids.is_empty()
            || overlay.key_ids.iter().any(|&key| {
                !mapped_lighting_key(key)
                    || !base.key_ids.contains(&key)
                    || std::mem::replace(&mut seen[usize::from(key)], true)
            })
        {
            return Err(Error::LightingCreationProposal);
        }
        if overlay.resource != 0 {
            if !current[..current.len() - 1].contains(overlay) {
                return Err(Error::LightingCreationProposal);
            }
            resources.push(Some(overlay.resource));
            continue;
        }
        let [r, g, b] = overlay.rgb;
        let mut bytes = STATIC_HEADER.to_vec();
        bytes.extend([b, g, r, overlay.key_ids.len() as u8]);
        bytes.extend(&overlay.key_ids);
        payloads.push(bytes);
        resources.push(None);
    }
    if new_base.rgb == base.rgb {
        resources.push(Some(base.resource));
    } else {
        let [r, g, b] = new_base.rgb;
        let mut bytes = original_base.clone();
        bytes[8..11].copy_from_slice(&[b, g, r]);
        payloads.push(bytes);
        resources.push(None);
    }
    Ok(StaticLightingPlan {
        payloads,
        resources,
    })
}

pub(super) fn require_hardware_mode<T: Transport>(device: &mut Device<T>) -> Result<(), Error> {
    device.require_onboard_memory()?;
    if device.session.read(Read::DeviceMode)?.value() != 1 {
        return Err(Error::LightingMode);
    }
    Ok(())
}

impl<T: Transport> Device<T> {
    pub(super) fn lighting_links(&mut self) -> Result<Vec<LightingLinks>, Error> {
        let descriptors = self.slot_index()?;
        let mut links = Vec::new();
        for (index, descriptor_id) in descriptors.into_iter().enumerate() {
            let descriptor = self
                .session
                .read_resource(descriptor_id, MAX_DESCRIPTOR_BYTES)?;
            let profile = parse_descriptor(index as u8 + 1, descriptor_id, &descriptor)?;
            let (index, resources) =
                if let Some(reference) = related_resource(&profile, &descriptor, 12)? {
                    if descriptors.contains(&reference) || reference == INDEX {
                        return Err(Error::StaticLightingUnverified(profile.slot));
                    }
                    let bytes = self.session.read_resource(reference, 260)?;
                    let resources = lighting_index(reference, &bytes)?
                        .into_iter()
                        .map(|(_, resource)| resource)
                        .collect();
                    (bytes, resources)
                } else {
                    (Vec::new(), Vec::new())
                };
            links.push(LightingLinks {
                descriptor_id,
                descriptor,
                index,
                resources,
            });
        }
        Ok(links)
    }
}

#[cfg(test)]
mod tests {
    use super::super::lighting_recovery::restore_lighting;
    use super::*;
    use crate::{Identity, KNOWN_FIRMWARE, LightingRecovery, PID, Region, VID};
    use corsair_hid::UsbSerial;
    use corsair_protocol::Session;
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        path::PathBuf,
        rc::Rc,
        sync::atomic::{AtomicU64, Ordering},
        time::Duration,
    };

    type Resources = Rc<RefCell<BTreeMap<u16, Vec<u8>>>>;
    const DESCRIPTOR: u16 = 0x6d60;
    const ORIGINAL_INDEX: u16 = 0x6d90;
    const ORIGINAL_BASE: u16 = 0x6d91;

    fn keyboard() -> KeyboardId {
        KeyboardId {
            vid: VID,
            pid: PID,
            serial: UsbSerial::parse("test-unit-0001").unwrap(),
        }
    }

    struct MockHid {
        resources: Resources,
        open: Option<u16>,
        fail_creation: Option<u16>,
    }

    impl Transport for MockHid {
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
                    if self.fail_creation == Some(id) {
                        reply[3] = 5;
                    } else {
                        assert!(self.resources.borrow_mut().insert(id, Vec::new()).is_none());
                    }
                }
                [0x0d, 0 | 2, lo, hi] => {
                    let id = u16::from_le_bytes([lo, hi]);
                    assert!(self.open.is_none());
                    if self.resources.borrow().contains_key(&id) {
                        self.open = Some(id);
                    } else {
                        reply[3] = 6;
                    }
                }
                [0x09, 0 | 2, _, _] => {
                    let len = self.resources.borrow()[&self.open.unwrap()].len() as u32;
                    reply[6..10].copy_from_slice(&len.to_le_bytes());
                }
                [0x08, 0, _, _] => {
                    let resources = self.resources.borrow();
                    let bytes = &resources[&self.open.unwrap()];
                    reply[4..4 + bytes.len()].copy_from_slice(bytes);
                }
                [0x06, 2, _, _] => {
                    let id = self.open.unwrap();
                    assert!(id == DESCRIPTOR || CANDIDATE_IDS.contains(&id));
                    let len = u32::from_le_bytes(request[4..8].try_into().unwrap()) as usize;
                    self.resources
                        .borrow_mut()
                        .insert(id, request[8..8 + len].to_vec());
                }
                [0x05, 0x01, 0 | 2, _] => assert!(self.open.take().is_some()),
                _ => panic!("unexpected report {:?}", &request[..8]),
            }
            Ok(())
        }
    }

    fn connector(
        resources: Resources,
        fail_creation: Option<u16>,
    ) -> impl FnMut() -> Result<Device<MockHid>, Error> {
        move || {
            Ok(Device {
                session: Session::new(MockHid {
                    resources: resources.clone(),
                    open: None,
                    fail_creation,
                }),
                identity: Identity {
                    vid: VID,
                    pid: PID,
                    firmware: KNOWN_FIRMWARE,
                    region: Region::Iso,
                },
            })
        }
    }

    fn resources() -> Resources {
        let mut resources = BTreeMap::new();
        let mut index = vec![0x13, 0, 5, 0];
        for id in DESCRIPTOR..DESCRIPTOR + 5 {
            index.extend(id.to_le_bytes());
            let mut descriptor = vec![0; 33];
            descriptor[..2].copy_from_slice(&[0x1e, 0xf1]);
            // Sharing the original lighting index and base is safe for this edit.
            descriptor[12..14].copy_from_slice(&ORIGINAL_INDEX.to_le_bytes());
            descriptor[24..26].copy_from_slice(&0x6d69_u16.to_le_bytes());
            resources.insert(id, descriptor);
        }
        resources.insert(INDEX, index);
        resources.insert(ORIGINAL_INDEX, vec![0x69, 0x6c, 1, 0, 8, 0, 0x91, 0x6d]);
        let mut base = STATIC_HEADER.to_vec();
        base.extend([0xd4, 0x69, 0x12, 87]);
        base.extend(
            (0..=u8::MAX).filter(|&key| mapped_lighting_key(key) || matches!(key, 0x7c | 0x82)),
        );
        resources.insert(ORIGINAL_BASE, base);
        resources.insert(0x7ffc, vec![0xa5]);
        Rc::new(RefCell::new(resources))
    }

    fn draft(expected: &StoredLighting) -> Vec<StaticLightingLayer> {
        let mut base = expected.editable_static_layers().unwrap()[0].clone();
        base.rgb = [0x30, 0x20, 0x10];
        vec![
            StaticLightingLayer {
                resource: 0,
                rgb: [0xff; 3],
                key_ids: vec![0x21, 0x08],
            },
            base,
        ]
    }

    struct RecoveryFile(PathBuf);

    impl RecoveryFile {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            Self(std::env::temp_dir().join(format!(
                "spm-lighting-creation-test-{}-{}.txt",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }

    impl Drop for RecoveryFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn stages_new_effects_and_index_then_patches_only_the_selected_descriptor() {
        let resources = resources();
        let before = resources.borrow().clone();
        let mut connect = connector(resources.clone(), None);
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        let proposed = draft(&expected);
        let recovery = RecoveryFile::new();
        let saved = create_static_lighting(connect, &keyboard(), &expected, &proposed, &recovery.0)
            .unwrap();
        let layers = saved.editable_static_layers().unwrap();
        assert_eq!(layers[0].resource, 0x7ffb);
        assert_eq!(layers[0].key_ids, [0x21, 0x08]);
        assert_eq!(layers[1].resource, 0x7ffa);
        assert_eq!(layers[1].key_ids, proposed[1].key_ids);
        assert_eq!(layers[1].rgb, proposed[1].rgb);
        let mut descriptor = before[&DESCRIPTOR].clone();
        descriptor[12..14].copy_from_slice(&0x7ff9_u16.to_le_bytes());
        assert_eq!(resources.borrow()[&DESCRIPTOR], descriptor);
        assert_eq!(
            resources.borrow()[&0x7ff9],
            [0x69, 0x6c, 2, 0, 8, 0, 0xfb, 0x7f, 8, 0, 0xfa, 0x7f]
        );
        for (&id, bytes) in &before {
            if id != DESCRIPTOR {
                assert_eq!(&resources.borrow()[&id], bytes);
            }
        }
        let backup = LightingRecovery::load(&recovery.0).unwrap();
        assert!(backup.is_current(&expected));
        let metadata: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&recovery.0).unwrap()).unwrap();
        assert_eq!(
            metadata["candidate_resources"],
            serde_json::json!([0x7ffb, 0x7ffa, 0x7ff9])
        );
    }

    #[test]
    fn failed_index_staging_leaves_original_profile_active_and_records_allocations() {
        let resources = resources();
        let before = resources.borrow().clone();
        let mut connect = connector(resources.clone(), Some(0x7ff9));
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        let recovery = RecoveryFile::new();
        let error = create_static_lighting(
            connect,
            &keyboard(),
            &expected,
            &draft(&expected),
            &recovery.0,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            Error::LightingCreationStage {
                resource: 0x7ff9,
                backup,
                ..
            } if backup == recovery.0
        ));
        let resources = resources.borrow();
        assert!(resources.contains_key(&0x7ffb));
        assert!(!resources.contains_key(&0x7ff9));
        for (id, bytes) in before {
            assert_eq!(resources[&id], bytes);
        }
    }

    #[test]
    fn repaints_existing_overlays_and_collapses_to_base_without_overwriting_resources() {
        let files = resources();
        let mut connect = connector(files.clone(), None);
        let original = connect().unwrap().stored_lighting(1).unwrap();
        let mut proposal = draft(&original);
        proposal.insert(
            1,
            StaticLightingLayer {
                resource: 0,
                rgb: [0x12, 0x69, 0xd4],
                key_ids: vec![0x1a],
            },
        );
        let recovery = RecoveryFile::new();
        let painted =
            create_static_lighting(&mut connect, &keyboard(), &original, &proposal, &recovery.0)
                .unwrap();

        // Share the now-painted stack with another slot before repainting it.
        let reference = files.borrow()[&DESCRIPTOR][12..14].to_vec();
        files.borrow_mut().get_mut(&(DESCRIPTOR + 1)).unwrap()[12..14].copy_from_slice(&reference);
        let before = files.borrow().clone();
        let other_slot = connect().unwrap().stored_lighting(2).unwrap();
        let mut proposal = painted.editable_static_layers().unwrap().to_vec();
        proposal[0].resource = 0;
        proposal[0].key_ids = vec![0x21];
        let recovery = RecoveryFile::new();
        let repainted =
            create_static_lighting(&mut connect, &keyboard(), &painted, &proposal, &recovery.0)
                .unwrap();

        let layers = repainted.editable_static_layers().unwrap();
        assert_eq!(layers[0].rgb, proposal[0].rgb);
        assert_eq!(layers[0].key_ids, proposal[0].key_ids);
        assert_eq!(layers[1..], proposal[1..]);
        assert_eq!(files.borrow().len(), before.len() + 2);
        assert_eq!(connect().unwrap().stored_lighting(2).unwrap(), other_slot);
        assert!(
            LightingRecovery::load(&recovery.0)
                .unwrap()
                .is_current(&painted)
        );

        let recovery = RecoveryFile::new();
        let base_only =
            create_static_lighting(connect, &keyboard(), &repainted, &layers[2..], &recovery.0)
                .unwrap();
        assert_eq!(base_only.editable_static_layers().unwrap(), &layers[2..]);
        assert_eq!(files.borrow().len(), before.len() + 3);
        for (&id, bytes) in &before {
            if id != DESCRIPTOR {
                assert_eq!(&files.borrow()[&id], bytes);
            }
        }
    }

    fn animation_resources() -> Resources {
        let files = resources();
        {
            let mut files = files.borrow_mut();
            files.insert(
                ORIGINAL_INDEX,
                vec![0x69, 0x6c, 2, 0, 8, 0x10, 0x91, 0x6d, 8, 0, 0x92, 0x6d],
            );
            files.insert(0x6d92, vec![0xff, 0x7b, 2, 4, 4, 0, 0, 2, 4, 5]);
        }
        files
    }

    const SPECIFIED_ANIMATION: [u8; 18] = [
        0xff, 0x7b, 1, 5, 2, 0, 2, 0xff, 0x33, 0x22, 0x11, 0xff, 0x66, 0x55, 0x44, 2, 4, 5,
    ];

    #[test]
    fn resizes_only_the_selected_animation_and_preserves_layer_flags_and_other_slots() {
        let files = animation_resources();
        let before = files.borrow().clone();
        let mut device = connector(files.clone(), None)().unwrap();
        let expected = device.stored_lighting(1).unwrap();
        let mut draft = expected.editable_animation(1).unwrap();
        draft.speed = 5;
        draft.direction = Some(2);
        draft.random_colors = Some(false);
        draft.colors = Some(vec![[0x11, 0x22, 0x33], [0x44, 0x55, 0x66]]);
        let backup = RecoveryFile::new();
        assert!(matches!(
            device.set_animated_lighting(&expected, 1, &draft, &backup.0),
            Err(Error::AnimatedLightingProposal)
        ));
        assert!(!backup.0.exists());
        drop(device);
        let bytes = expected.patch_animation(1, &draft).unwrap();
        assert_eq!(bytes, SPECIFIED_ANIMATION);
        let actual = stage_animated_lighting(
            connector(files.clone(), None),
            &keyboard(),
            &expected,
            1,
            bytes,
            &backup.0,
        )
        .unwrap();
        assert_eq!(actual.layers[0], expected.layers[0]);
        assert_eq!(
            actual.layers[1].activation_flags,
            expected.layers[1].activation_flags
        );
        assert_eq!(actual.layers[1].resource, 0x7ffb);
        assert_eq!(actual.resource_bytes[1], SPECIFIED_ANIMATION);
        let mut index = before[&ORIGINAL_INDEX].clone();
        index[10..12].copy_from_slice(&0x7ffb_u16.to_le_bytes());
        let mut descriptor = before[&DESCRIPTOR].clone();
        descriptor[12..14].copy_from_slice(&0x7ffa_u16.to_le_bytes());
        let files = files.borrow();
        assert_eq!(files[&0x7ffa], index);
        assert_eq!(files[&DESCRIPTOR], descriptor);
        for (&id, bytes) in &before {
            if id != DESCRIPTOR {
                assert_eq!(&files[&id], bytes);
            }
        }
        assert!(
            LightingRecovery::load(&backup.0)
                .unwrap()
                .is_current(&expected)
        );
        let metadata: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&backup.0).unwrap()).unwrap();
        assert_eq!(
            metadata["candidate_resources"],
            serde_json::json!([0x7ffb, 0x7ffa])
        );
    }

    #[test]
    fn stages_inverse_resize_and_retains_the_original_palette_resource() {
        let files = animation_resources();
        files
            .borrow_mut()
            .insert(0x6d92, SPECIFIED_ANIMATION.to_vec());
        let mut connect = connector(files.clone(), None);
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        let mut draft = expected.editable_animation(1).unwrap();
        draft.random_colors = Some(true);
        draft.colors = None;
        let resized = expected.patch_animation(1, &draft).unwrap();
        assert_eq!(resized, [0xff, 0x7b, 2, 5, 2, 0, 0, 2, 4, 5]);
        let backup = RecoveryFile::new();
        let actual =
            stage_animated_lighting(connect, &keyboard(), &expected, 1, resized, &backup.0)
                .unwrap();
        assert_eq!(actual.editable_animation(1).unwrap(), draft);
        assert_eq!(files.borrow()[&0x6d92], SPECIFIED_ANIMATION);
    }

    #[test]
    fn failed_animation_staging_keeps_original_descriptors_and_rejects_stale_layers() {
        let files = animation_resources();
        let before = files.borrow().clone();
        let mut connect = connector(files.clone(), Some(0x7ffa));
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        let backup = RecoveryFile::new();
        assert!(matches!(
            stage_animated_lighting(
                connect,
                &keyboard(),
                &expected,
                1,
                SPECIFIED_ANIMATION.to_vec(),
                &backup.0
            ),
            Err(Error::LightingCreationStage {
                resource: 0x7ffa,
                ..
            })
        ));
        assert_eq!(files.borrow()[&0x7ffb], SPECIFIED_ANIMATION);
        for (&id, bytes) in &before {
            assert_eq!(&files.borrow()[&id], bytes);
        }

        files.borrow_mut().get_mut(&ORIGINAL_BASE).unwrap()[8] ^= 1;
        let backup = RecoveryFile::new();
        assert!(matches!(
            stage_animated_lighting(
                connector(files, None),
                &keyboard(),
                &expected,
                1,
                SPECIFIED_ANIMATION.to_vec(),
                &backup.0,
            ),
            Err(Error::StaticLightingChanged)
        ));
        assert!(!backup.0.exists());
    }

    #[test]
    fn replaces_a_multilayer_stack_and_preserves_every_original_resource() {
        let files = animation_resources();
        let before = files.borrow().clone();
        let mut connect = connector(files.clone(), None);
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        let backup = RecoveryFile::new();
        let preset = LightingPreset::Static {
            rgb: [0x12, 0x34, 0x56],
        };
        let actual =
            replace_lighting_preset(connect, &keyboard(), &expected, &preset, &backup.0).unwrap();
        assert_eq!(actual.editable_color().unwrap().color(), [0x12, 0x34, 0x56]);
        assert_eq!(actual.resource_bytes, [preset.preset_bytes().unwrap()]);
        let files = files.borrow();
        assert_eq!(files[&0x7ffa], [0x69, 0x6c, 1, 0, 8, 0, 0xfb, 0x7f]);
        let mut descriptor = before[&DESCRIPTOR].clone();
        descriptor[12..14].copy_from_slice(&0x7ffa_u16.to_le_bytes());
        assert_eq!(files[&DESCRIPTOR], descriptor);
        for (&id, bytes) in &before {
            if id != DESCRIPTOR {
                assert_eq!(&files[&id], bytes);
            }
        }
    }

    #[test]
    fn presets_accept_empty_lighting_references_and_reject_stale_snapshots() {
        let files = resources();
        for descriptor in [DESCRIPTOR, DESCRIPTOR + 1] {
            files.borrow_mut().get_mut(&descriptor).unwrap()[12..14].fill(0);
        }
        let before = files.borrow().clone();
        let mut connect = connector(files.clone(), None);
        let expected = connect().unwrap().stored_lighting(1).unwrap();
        assert!(expected.layers.is_empty());
        assert!(expected.index.is_empty());
        let preset = LightingPreset::Static { rgb: [4, 5, 6] };
        let backup = RecoveryFile::new();
        let actual =
            replace_lighting_preset(connect, &keyboard(), &expected, &preset, &backup.0).unwrap();
        assert_eq!(actual.editable_color().unwrap().color(), [4, 5, 6]);
        for (&id, bytes) in &before {
            if id != DESCRIPTOR {
                assert_eq!(&files.borrow()[&id], bytes);
            }
        }
        let repeated_backup = RecoveryFile::new();
        assert_eq!(
            replace_lighting_preset(
                connector(files.clone(), None),
                &keyboard(),
                &actual,
                &preset,
                &repeated_backup.0,
            )
            .unwrap(),
            actual
        );
        assert!(!repeated_backup.0.exists());
        let stale_backup = RecoveryFile::new();
        assert!(matches!(
            replace_lighting_preset(
                connector(files, None),
                &keyboard(),
                &expected,
                &preset,
                &stale_backup.0
            ),
            Err(Error::StaticLightingChanged)
        ));
        assert!(!stale_backup.0.exists());
    }

    #[test]
    fn restores_prior_stack_then_redoes_without_new_device_allocations() {
        let files = animation_resources();
        let mut connect = connector(files.clone(), None);
        let original = connect().unwrap().stored_lighting(1).unwrap();
        let old_archive = RecoveryFile::new();
        let preset = LightingPreset::Static { rgb: [4, 5, 6] };
        let installed = replace_lighting_preset(
            connector(files.clone(), None),
            &keyboard(),
            &original,
            &preset,
            &old_archive.0,
        )
        .unwrap();
        let archive = LightingRecovery::load(&old_archive.0).unwrap();
        assert_eq!(archive.slot(), 1);
        assert_eq!(archive.layers(), original.layers);
        assert!(archive.matches(&keyboard(), &installed));
        assert!(!archive.is_current(&installed));
        // Simulate an independent profile-cookie edit after the archive was made.
        files.borrow_mut().get_mut(&DESCRIPTOR).unwrap()[2] = 0x31;
        let installed = connect().unwrap().stored_lighting(1).unwrap();
        assert!(archive.matches(&keyboard(), &installed));
        let before = files.borrow().clone();
        let displaced = RecoveryFile::new();
        let restored = restore_lighting(
            connector(files.clone(), None),
            &keyboard(),
            &installed,
            &archive,
            &displaced.0,
        )
        .unwrap();
        assert!(archive.is_current(&restored));
        assert_eq!(restored.descriptor[2], 0x31);
        assert_eq!(restored.descriptor[12..14], ORIGINAL_INDEX.to_le_bytes());
        let redo = LightingRecovery::load(&displaced.0).unwrap();
        assert!(redo.is_current(&installed));
        let undo = RecoveryFile::new();
        let redone = restore_lighting(
            connector(files.clone(), None),
            &keyboard(),
            &restored,
            &redo,
            &undo.0,
        )
        .unwrap();
        assert_eq!(redone, installed);
        assert_eq!(*files.borrow(), before);
    }

    #[test]
    fn restores_a_genuinely_empty_slot_and_rejects_mismatched_archives() {
        let files = resources();
        files.borrow_mut().get_mut(&DESCRIPTOR).unwrap()[12..14].fill(0);
        let mut connect = connector(files.clone(), None);
        let original = connect().unwrap().stored_lighting(1).unwrap();
        let archive = RecoveryFile::new();
        let installed = replace_lighting_preset(
            connector(files.clone(), None),
            &keyboard(),
            &original,
            &LightingPreset::Static { rgb: [1, 2, 3] },
            &archive.0,
        )
        .unwrap();
        let archive = LightingRecovery::load(&archive.0).unwrap();
        assert!(archive.layers().is_empty());
        let displaced = RecoveryFile::new();
        let wrong_keyboard = KeyboardId {
            serial: UsbSerial::parse("test-unit-0002").unwrap(),
            ..keyboard()
        };
        assert!(matches!(
            restore_lighting(
                connector(files.clone(), None),
                &wrong_keyboard,
                &installed,
                &archive,
                &displaced.0
            ),
            Err(Error::LightingRecoveryMismatch)
        ));
        assert!(!displaced.0.exists());
        let restored = restore_lighting(
            connector(files, None),
            &keyboard(),
            &installed,
            &archive,
            &displaced.0,
        )
        .unwrap();
        assert_eq!(restored, original);
    }

    #[test]
    fn rejects_changed_archived_resource_and_identifies_legacy_files_without_writing() {
        let files = animation_resources();
        let mut connect = connector(files.clone(), None);
        let original = connect().unwrap().stored_lighting(1).unwrap();
        let archive = RecoveryFile::new();
        let installed = replace_lighting_preset(
            connector(files.clone(), None),
            &keyboard(),
            &original,
            &LightingPreset::Static { rgb: [1, 2, 3] },
            &archive.0,
        )
        .unwrap();
        let archive = LightingRecovery::load(&archive.0).unwrap();
        let stale_backup = RecoveryFile::new();
        assert!(matches!(
            restore_lighting(
                connector(files.clone(), None),
                &keyboard(),
                &original,
                &archive,
                &stale_backup.0
            ),
            Err(Error::StaticLightingChanged)
        ));
        assert!(!stale_backup.0.exists());
        files.borrow_mut().get_mut(&ORIGINAL_BASE).unwrap()[8] ^= 1;
        let before = files.borrow().clone();
        let displaced = RecoveryFile::new();
        assert!(matches!(
            restore_lighting(
                connector(files.clone(), None),
                &keyboard(),
                &installed,
                &archive,
                &displaced.0
            ),
            Err(Error::LightingRecoveryResourceChanged {
                resource: ORIGINAL_BASE
            })
        ));
        assert!(!displaced.0.exists());
        assert_eq!(*files.borrow(), before);
        files.borrow_mut().remove(&ORIGINAL_BASE);
        let before = files.borrow().clone();
        assert!(matches!(
            restore_lighting(
                connector(files.clone(), None),
                &keyboard(),
                &installed,
                &archive,
                &displaced.0
            ),
            Err(Error::LightingRecoveryResource {
                resource: ORIGINAL_BASE,
                ..
            })
        ));
        assert!(!displaced.0.exists());
        assert_eq!(*files.borrow(), before);
        let legacy = RecoveryFile::new();
        std::fs::write(
            &legacy.0,
            b"SPM lighting recovery version 1\nOriginal descriptor",
        )
        .unwrap();
        assert!(matches!(
            LightingRecovery::load(&legacy.0),
            Err(Error::LightingRecoveryLegacy)
        ));
    }
}

use super::{
    Device, Error, MAX_DESCRIPTOR_BYTES, StoredLighting,
    lighting_creation::{LightingLinks, MAX_SMALL_RESOURCE, require_hardware_mode},
    lighting_index, lighting_layer, parse_descriptor, profile_extension_offset,
};
use crate::{KeyboardId, LightingLayer};
use corsair_hid::{Native, Transport};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const FORMAT: &str = "spm-lighting-recovery";
const VERSION: u8 = 2;
const MAX_INDEX_BYTES: u16 = 260;
const MAX_EFFECT_BYTES: u16 = 2048;
const MAX_FILE_BYTES: usize = 600 * 1024;
const LIGHTING_OFFSET: usize = 12;

#[derive(Clone, Debug)]
pub struct LightingRecovery {
    archive: RecoveryArchive,
    layers: Vec<LightingLayer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecoveryArchive {
    format: String,
    version: u8,
    keyboard: KeyboardId,
    slot: u8,
    descriptor_resource: u16,
    original_descriptor: Vec<u8>,
    index_resource: u16,
    index: Vec<u8>,
    effects: Vec<RecoveryEffect>,
    candidate_resources: Vec<u16>,
    proposed_descriptor: Vec<u8>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecoveryEffect {
    resource: u16,
    bytes: Vec<u8>,
}

impl LightingRecovery {
    pub fn load(path: &Path) -> Result<Self, Error> {
        let file = File::open(path).map_err(Error::LightingRecoveryLoad)?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(Error::LightingRecoveryLoad)?;
        if bytes.starts_with(b"SPM lighting recovery version 1")
            || bytes.starts_with(b"SPM animated lighting recovery version 1")
        {
            return Err(Error::LightingRecoveryLegacy);
        }
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::LightingRecoveryInvalid);
        }
        let archive = serde_json::from_slice(&bytes).map_err(|_| Error::LightingRecoveryInvalid)?;
        Self::from_archive(archive)
    }

    pub fn slot(&self) -> u8 {
        self.archive.slot
    }

    pub fn matches(&self, keyboard: &KeyboardId, current: &StoredLighting) -> bool {
        &self.archive.keyboard == keyboard && self.matches_slot(current)
    }

    pub fn is_current(&self, current: &StoredLighting) -> bool {
        self.matches_slot(current)
            && descriptor_index(&current.descriptor) == Some(self.archive.index_resource)
            && current.index == self.archive.index
            && current.layers == self.layers
            && current.resource_bytes.len() == self.archive.effects.len()
            && current
                .resource_bytes
                .iter()
                .zip(&self.archive.effects)
                .all(|(bytes, effect)| bytes == &effect.bytes)
    }

    pub fn layers(&self) -> &[LightingLayer] {
        &self.layers
    }

    fn matches_slot(&self, current: &StoredLighting) -> bool {
        self.archive.slot == current.profile.slot
            && self.archive.descriptor_resource == current.profile.descriptor_resource
    }

    fn from_archive(archive: RecoveryArchive) -> Result<Self, Error> {
        if archive.format != FORMAT
            || archive.version != VERSION
            || !archive.keyboard.is_supported()
            || !(1..=5).contains(&archive.slot)
            || !user_resource(archive.descriptor_resource)
            || archive.original_descriptor.len() > usize::from(MAX_DESCRIPTOR_BYTES)
            || descriptor_index(&archive.original_descriptor) != Some(archive.index_resource)
            || archive.proposed_descriptor.len() != archive.original_descriptor.len()
            || archive.proposed_descriptor[..LIGHTING_OFFSET]
                != archive.original_descriptor[..LIGHTING_OFFSET]
            || archive.proposed_descriptor[LIGHTING_OFFSET + 2..]
                != archive.original_descriptor[LIGHTING_OFFSET + 2..]
            || archive.index.len() > usize::from(MAX_INDEX_BYTES)
        {
            return Err(Error::LightingRecoveryInvalid);
        }
        let profile = parse_descriptor(
            archive.slot,
            archive.descriptor_resource,
            &archive.original_descriptor,
        )
        .map_err(|_| Error::LightingRecoveryInvalid)?;
        let reserved = [
            profile.descriptor_resource,
            profile.primary_actuation_resource,
        ];
        let layers = if archive.index_resource == 0 {
            if !archive.index.is_empty() || !archive.effects.is_empty() {
                return Err(Error::LightingRecoveryInvalid);
            }
            Vec::new()
        } else {
            if !user_resource(archive.index_resource) || reserved.contains(&archive.index_resource)
            {
                return Err(Error::LightingRecoveryInvalid);
            }
            let entries = lighting_index(archive.index_resource, &archive.index)
                .map_err(|_| Error::LightingRecoveryInvalid)?;
            if entries.len() != archive.effects.len() {
                return Err(Error::LightingRecoveryInvalid);
            }
            entries
                .into_iter()
                .zip(&archive.effects)
                .map(|((flags, id), effect)| {
                    if id != effect.resource
                        || !user_resource(id)
                        || reserved.contains(&id)
                        || id == archive.index_resource
                        || effect.bytes.len() > usize::from(MAX_EFFECT_BYTES)
                    {
                        return Err(Error::LightingRecoveryInvalid);
                    }
                    lighting_layer(id, flags, &effect.bytes)
                        .map_err(|_| Error::LightingRecoveryInvalid)
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        Ok(Self { archive, layers })
    }

    fn verify_resources<T: Transport>(&self, device: &mut Device<T>) -> Result<(), Error> {
        if self.archive.index_resource != 0 {
            verify_resource(
                device,
                self.archive.index_resource,
                MAX_INDEX_BYTES,
                &self.archive.index,
            )?;
        }
        for effect in &self.archive.effects {
            verify_resource(device, effect.resource, MAX_EFFECT_BYTES, &effect.bytes)?;
        }
        Ok(())
    }
}

fn descriptor_index(descriptor: &[u8]) -> Option<u16> {
    Some(u16::from_le_bytes(
        descriptor
            .get(LIGHTING_OFFSET..LIGHTING_OFFSET + 2)?
            .try_into()
            .ok()?,
    ))
}

fn user_resource(resource: u16) -> bool {
    (28_000..=32_767).contains(&resource)
}

pub(super) fn save_lighting_recovery(
    path: &Path,
    keyboard: &KeyboardId,
    current: &StoredLighting,
    candidates: &[u16],
    proposed_descriptor: &[u8],
) -> Result<LightingRecovery, Error> {
    if current.layers.len() != current.resource_bytes.len() {
        return Err(Error::LightingRecoveryInvalid);
    }
    let archive = RecoveryArchive {
        format: FORMAT.to_owned(),
        version: VERSION,
        keyboard: keyboard.clone(),
        slot: current.profile.slot,
        descriptor_resource: current.profile.descriptor_resource,
        original_descriptor: current.descriptor.clone(),
        index_resource: descriptor_index(&current.descriptor)
            .ok_or(Error::LightingRecoveryInvalid)?,
        index: current.index.clone(),
        effects: current
            .layers
            .iter()
            .zip(&current.resource_bytes)
            .map(|(layer, bytes)| RecoveryEffect {
                resource: layer.resource,
                bytes: bytes.clone(),
            })
            .collect(),
        candidate_resources: candidates.to_vec(),
        proposed_descriptor: proposed_descriptor.to_vec(),
    };
    let recovery = LightingRecovery::from_archive(archive)?;
    let saved = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        serde_json::to_writer(&mut file, &recovery.archive).map_err(std::io::Error::other)?;
        file.write_all(b"\n")?;
        file.sync_all()
    })();
    saved.map_err(|source| Error::LightingCreationBackup {
        path: path.to_owned(),
        source,
    })?;
    Ok(recovery)
}

impl Device<Native> {
    /// Restore a prior lighting stack using its original, independently verified resources.
    pub fn restore_lighting(
        keyboard: &KeyboardId,
        current: &StoredLighting,
        recovery: &LightingRecovery,
        backup: &Path,
    ) -> Result<StoredLighting, Error> {
        restore_lighting(
            || Self::connect_for(keyboard),
            keyboard,
            current,
            recovery,
            backup,
        )
    }
}

pub(super) fn restore_lighting<T: Transport>(
    mut connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    current: &StoredLighting,
    recovery: &LightingRecovery,
    backup: &Path,
) -> Result<StoredLighting, Error> {
    if !recovery.matches(keyboard, current) {
        return Err(Error::LightingRecoveryMismatch);
    }
    if current.descriptor.len() > MAX_SMALL_RESOURCE {
        return Err(Error::LightingRecoveryInvalid);
    }
    let mut device = connect()?;
    require_hardware_mode(&mut device)?;
    let slot = current.profile.slot;
    if &device.stored_lighting(slot)? != current {
        return Err(Error::StaticLightingChanged);
    }
    let links = device.lighting_links()?;
    let selected = usize::from(slot - 1);
    check_recovery_links(recovery, current, &links, selected)?;
    recovery.verify_resources(&mut device)?;
    if recovery.is_current(current) {
        return Ok(current.clone());
    }
    let mut new_descriptor = current.descriptor.clone();
    new_descriptor[LIGHTING_OFFSET..LIGHTING_OFFSET + 2]
        .copy_from_slice(&recovery.archive.index_resource.to_le_bytes());
    let displaced = save_lighting_recovery(backup, keyboard, current, &[], &new_descriptor)?;
    recovery.verify_resources(&mut device)?;
    if device.lighting_links()? != links || &device.stored_lighting(slot)? != current {
        return Err(Error::StaticLightingChanged);
    }
    require_hardware_mode(&mut device)?;
    let restored = (|| {
        device
            .session
            .replace_small_resource(current.profile.descriptor_resource, &new_descriptor)?;
        drop(device);
        let mut device = connect()?;
        let actual = device.stored_lighting(slot)?;
        let mut after = links;
        after[selected].descriptor = new_descriptor.clone();
        after[selected].index.clone_from(&recovery.archive.index);
        after[selected].resources = recovery.layers.iter().map(|layer| layer.resource).collect();
        if device.lighting_links()? != after
            || actual.profile != current.profile
            || actual.descriptor != new_descriptor
            || !recovery.is_current(&actual)
        {
            return Err(Error::StaticLightingReadback);
        }
        displaced.verify_resources(&mut device)?;
        Ok(actual)
    })();
    restored.map_err(|source| Error::LightingRecoveryCommit {
        backup: backup.to_owned(),
        source: Box::new(source),
    })
}

fn check_recovery_links(
    recovery: &LightingRecovery,
    current: &StoredLighting,
    links: &[LightingLinks],
    selected: usize,
) -> Result<(), Error> {
    if links[selected].descriptor != current.descriptor
        || links[selected].descriptor_id != current.profile.descriptor_resource
        || links[selected].index != current.index
    {
        return Err(Error::StaticLightingChanged);
    }
    if let Some(other) = links.iter().enumerate().find(|&(index, link)| {
        index != selected && link.references(current.profile.descriptor_resource)
    }) {
        return Err(Error::StaticLightingShared(other.0 as u8 + 1));
    }
    let targets = std::iter::once((recovery.archive.index_resource, true))
        .chain(recovery.layers.iter().map(|layer| (layer.resource, false)))
        .filter(|&(id, _)| id != 0);
    for (resource, is_index) in targets {
        for (index, link) in links.iter().enumerate() {
            let descriptor = &link.descriptor;
            let unrelated = descriptor[2..30]
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter(|&(offset, _)| 2 + offset * 2 != LIGHTING_OFFSET)
                .map(|(_, pair)| pair)
                .chain(
                    descriptor[profile_extension_offset(descriptor)..]
                        .as_chunks::<2>()
                        .0,
                );
            let incompatible_lighting_role = if is_index {
                link.resources.contains(&resource)
            } else {
                descriptor_index(descriptor) == Some(resource)
            };
            if link.descriptor_id == resource
                || incompatible_lighting_role
                || unrelated
                    .into_iter()
                    .any(|pair| *pair == resource.to_le_bytes())
            {
                return Err(Error::StaticLightingShared(index as u8 + 1));
            }
        }
    }
    Ok(())
}

fn verify_resource<T: Transport>(
    device: &mut Device<T>,
    id: u16,
    max: u16,
    bytes: &[u8],
) -> Result<(), Error> {
    let actual = device.session.read_resource(id, max).map_err(|source| {
        Error::LightingRecoveryResource {
            resource: id,
            source,
        }
    })?;
    if actual != bytes {
        return Err(Error::LightingRecoveryResourceChanged { resource: id });
    }
    Ok(())
}

use super::lighting_creation::stage_animated_lighting;
use crate::{AnimatedLightingControls, Device, Error, KeyboardId, LightingMode, StoredLighting};
use corsair_hid::{Native, Transport};
use std::{fs::OpenOptions, io::Write, path::Path};

impl Device<Native> {
    /// Save a known onboard animation, staging a new resource when its palette changes size.
    pub fn save_animated_lighting(
        keyboard: &KeyboardId,
        expected: &StoredLighting,
        index: usize,
        proposed: &AnimatedLightingControls,
        backup: &Path,
    ) -> Result<StoredLighting, Error> {
        let updated = expected.patch_animation(index, proposed)?;
        if updated.len() == expected.resource_bytes[index].len() {
            return Self::connect_for(keyboard)?
                .set_animated_lighting(expected, index, proposed, backup);
        }
        stage_animated_lighting(
            || Self::connect_for(keyboard),
            keyboard,
            expected,
            index,
            updated,
            backup,
        )
    }
}

impl<T: Transport> Device<T> {
    /// Edit one known onboard animation in its existing resource.
    pub fn set_animated_lighting(
        &mut self,
        expected: &StoredLighting,
        index: usize,
        proposed: &AnimatedLightingControls,
        backup: &Path,
    ) -> Result<StoredLighting, Error> {
        let updated = expected.patch_animation(index, proposed)?;
        let original = &expected.resource_bytes[index];
        if updated.len() != original.len() {
            return Err(Error::AnimatedLightingProposal);
        }
        let slot = expected.profile.slot;
        if self.lighting_status()?.mode != LightingMode::Hardware {
            return Err(Error::LightingMode);
        }
        if &self.stored_lighting(slot)? != expected {
            return Err(Error::StaticLightingChanged);
        }
        if *original == updated {
            return Ok(expected.clone());
        }
        let resource = expected.layers[index].resource;
        self.check_lighting_ownership(slot, &[resource])?;
        save_recovery(backup, slot, resource, original, &updated)?;
        if &self.stored_lighting(slot)? != expected {
            return Err(Error::StaticLightingChanged);
        }
        let write_and_verify = (|| {
            self.session.replace_small_resource(resource, &updated)?;
            let actual = self.stored_lighting(slot)?;
            let mut verified_bytes = expected.resource_bytes.clone();
            verified_bytes[index] = updated;
            if actual.profile != expected.profile
                || actual.descriptor != expected.descriptor
                || actual.index != expected.index
                || actual.resource_bytes != verified_bytes
            {
                return Err(Error::StaticLightingReadback);
            }
            Ok(actual)
        })();
        write_and_verify.map_err(|source| Error::AnimatedLightingWrite {
            backup: backup.to_owned(),
            source: Box::new(source),
        })
    }
}

fn save_recovery(
    path: &Path,
    slot: u8,
    resource: u16,
    original: &[u8],
    proposed: &[u8],
) -> Result<(), Error> {
    let write = || {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        writeln!(file, "SPM animated lighting recovery version 1")?;
        writeln!(file, "Slot {slot}")?;
        writeln!(file, "Effect resource {resource:04X}")?;
        writeln!(file, "Original effect {original:02X?}")?;
        writeln!(file, "Proposed effect {proposed:02X?}")?;
        file.sync_all()
    };
    write().map_err(|source| Error::LightingCreationBackup {
        path: path.to_owned(),
        source,
    })
}

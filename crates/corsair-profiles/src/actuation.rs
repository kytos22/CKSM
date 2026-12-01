use super::{read_json, write_json};
use corsair_devices::{
    ActuationTable, Identity, KNOWN_FIRMWARE, PID, Region, VID, iso_actuation_usage,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActuationBackup {
    schema_version: u32,
    identity: Identity,
    table: ActuationTable,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    File(#[from] super::Error),
    #[error(transparent)]
    Table(#[from] corsair_devices::Error),
    #[error("Unsupported actuation backup version {0}")]
    Schema(u32),
    #[error("This backup requires the wired ISO K70 PRO TKL on firmware {KNOWN_FIRMWARE}")]
    Identity,
    #[error("The live device or actuation table differs from the backup")]
    Mismatch,
    #[error("Key ID 0x{0:02X} has no enabled primary actuation entry")]
    Key(u8),
    #[error("Actuation must be between 0.1 and 4.0 mm")]
    Range,
}

impl ActuationBackup {
    pub fn new(identity: Identity, table: ActuationTable) -> Result<Self, Error> {
        let backup = Self {
            schema_version: SCHEMA,
            identity,
            table,
        };
        backup.validate()?;
        Ok(backup)
    }

    fn validate(&self) -> Result<(), Error> {
        if self.schema_version != SCHEMA {
            return Err(Error::Schema(self.schema_version));
        }
        let identity = &self.identity;
        if identity.vid != VID
            || identity.pid != PID
            || identity.firmware != KNOWN_FIRMWARE
            || identity.region != Region::Iso
        {
            return Err(Error::Identity);
        }
        self.table.validate()?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, Error> {
        let backup: Self = read_json(path)?;
        backup.validate()?;
        Ok(backup)
    }

    pub fn export(&self, path: &Path) -> Result<(), Error> {
        self.validate()?;
        Ok(write_json(path, self)?)
    }

    pub fn table(&self) -> &ActuationTable {
        &self.table
    }

    /// Return whether the bytes also match in their original order.
    pub fn verify(&self, identity: &Identity, live: &ActuationTable) -> Result<bool, Error> {
        self.validate()?;
        if identity != &self.identity || live.profile != self.table.profile {
            return Err(Error::Mismatch);
        }
        let saved_bytes = self.table.primary_bytes()?;
        let live_bytes = live.primary_bytes()?;
        let exact = saved_bytes == live_bytes;
        if !exact {
            let mut saved = self.table.entries.clone();
            let mut current = live.entries.clone();
            saved.sort_unstable_by_key(|entry| entry.key_id);
            current.sort_unstable_by_key(|entry| entry.key_id);
            if saved != current {
                return Err(Error::Mismatch);
            }
        }
        Ok(exact)
    }

    pub fn preview(&self, key_id: u8, tenths_mm: u8) -> Result<ActuationTable, Error> {
        self.validate()?;
        if !(1..=40).contains(&tenths_mm) {
            return Err(Error::Range);
        }
        if iso_actuation_usage(key_id).is_none() {
            return Err(Error::Key(key_id));
        }
        let mut proposed = self.table.clone();
        let entry = proposed
            .entries
            .iter_mut()
            .find(|entry| entry.key_id == key_id && entry.enabled)
            .ok_or(Error::Key(key_id))?;
        entry.tenths_mm = tenths_mm;
        Ok(proposed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corsair_devices::{ActuationEntry, ProfileSlot};

    #[test]
    fn previews_one_key_preserving_unknown_records_and_verifies_readback() {
        let identity = Identity {
            vid: VID,
            pid: PID,
            firmware: KNOWN_FIRMWARE,
            region: Region::Iso,
        };
        let table = ActuationTable {
            profile: ProfileSlot {
                slot: 1,
                name: "Captured slot".into(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            entries: vec![
                ActuationEntry {
                    key_id: 0,
                    enabled: false,
                    tenths_mm: 255,
                },
                ActuationEntry {
                    key_id: 0x1a,
                    enabled: true,
                    tenths_mm: 20,
                },
                ActuationEntry {
                    key_id: 0x27,
                    enabled: true,
                    tenths_mm: 20,
                },
            ],
        };
        let backup = ActuationBackup::new(identity.clone(), table.clone()).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("actuation.json");
        backup.export(&path).unwrap();
        let loaded = ActuationBackup::load(&path).unwrap();
        assert_eq!(loaded, backup);
        assert!(loaded.verify(&identity, &table).unwrap());
        let mut reordered = table.clone();
        reordered.entries.reverse();
        assert!(!loaded.verify(&identity, &reordered).unwrap());
        let proposed = loaded.preview(0x1a, 19).unwrap();
        assert_eq!(
            proposed.primary_bytes().unwrap(),
            [0x30, 0, 3, 0, 0, 255, 0x1a, 1, 19, 0x27, 1, 20]
        );
        assert_eq!(loaded.table(), &table);
        assert!(matches!(
            loaded.verify(&identity, &proposed),
            Err(Error::Mismatch)
        ));
        assert!(matches!(loaded.preview(0, 19), Err(Error::Key(0))));
        assert!(matches!(loaded.preview(0x1a, 41), Err(Error::Range)));
        assert!(matches!(
            loaded.export(&path),
            Err(Error::File(super::super::Error::Exists))
        ));
    }
}

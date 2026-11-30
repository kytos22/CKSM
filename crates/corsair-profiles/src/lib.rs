#![forbid(unsafe_code)]

use corsair_devices::{Identity, PID, VID};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};
use thiserror::Error;

const SCHEMA: u32 = 1;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Ansi,
    #[default]
    IsoEs,
    Jis,
}

impl Layout {
    pub const ALL: [Self; 3] = [Self::Ansi, Self::IsoEs, Self::Jis];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ansi => "ANSI US",
            Self::IsoEs => "ISO español",
            Self::Jis => "JIS",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceProfile {
    schema_version: u32,
    pub name: String,
    pub layout: Layout,
    pub selected_usages: BTreeSet<u16>,
    pub device_snapshot: Option<DeviceSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSnapshot {
    pub identity: Identity,
    pub polling_hz: Option<u16>,
}

impl Default for WorkspaceProfile {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA,
            name: "Mi perfil".into(),
            layout: Layout::IsoEs,
            selected_usages: BTreeSet::new(),
            device_snapshot: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("la versión {0} del perfil JSON no es compatible")]
    Schema(u32),
    #[error(
        "el nombre del perfil debe tener entre 1 y 80 caracteres y carecer de caracteres de control"
    )]
    Name,
    #[error("la selección de teclas contiene usos fuera de rango")]
    Keys,
    #[error("la identidad o el polling rate guardado no son válidos para este modelo")]
    Device,
    #[error("el perfil supera el límite de {MAX_BYTES} bytes")]
    Size,
    #[error("ya existe el archivo de destino")]
    Exists,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl WorkspaceProfile {
    pub fn validate(&self) -> Result<(), Error> {
        if self.schema_version != SCHEMA {
            return Err(Error::Schema(self.schema_version));
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > 80
            || self.name.chars().any(char::is_control)
        {
            return Err(Error::Name);
        }
        if self.selected_usages.len() > 100
            || self
                .selected_usages
                .iter()
                .any(|usage| !matches!(usage, 0x04..=0x90 | 0xe0..=0xe7 | 0x409))
        {
            return Err(Error::Keys);
        }
        if self.device_snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.identity.vid != VID
                || snapshot.identity.pid != PID
                || snapshot
                    .polling_hz
                    .is_some_and(|hz| !matches!(hz, 125 | 250 | 500 | 1000 | 2000 | 4000 | 8000))
        }) {
            return Err(Error::Device);
        }
        Ok(())
    }
}

pub fn load(path: &Path) -> Result<WorkspaceProfile, Error> {
    let mut content = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut content)?;
    if content.len() as u64 > MAX_BYTES {
        return Err(Error::Size);
    }
    let profile: WorkspaceProfile = serde_json::from_slice(&content)?;
    profile.validate()?;
    Ok(profile)
}

pub fn export(path: &Path, profile: &WorkspaceProfile) -> Result<(), Error> {
    profile.validate()?;
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, profile)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            Error::Exists
        } else {
            Error::Io(error.error)
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_preserve_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.json");
        let profile = WorkspaceProfile {
            name: "ISO España".into(),
            ..Default::default()
        };
        export(&path, &profile).unwrap();
        assert_eq!(load(&path).unwrap(), profile);
        let revised = WorkspaceProfile {
            name: "Otro".into(),
            ..profile.clone()
        };
        assert!(matches!(export(&path, &revised), Err(Error::Exists)));
        assert_eq!(load(&path).unwrap(), profile);
    }

    #[test]
    fn reject_invalid_versions_and_fields() {
        let mut profile = WorkspaceProfile {
            schema_version: 2,
            ..Default::default()
        };
        assert!(matches!(profile.validate(), Err(Error::Schema(2))));
        profile.schema_version = 1;
        profile.name.clear();
        assert!(matches!(profile.validate(), Err(Error::Name)));
        profile.name.push_str("Perfil");
        profile.selected_usages.insert(0xffff);
        assert!(matches!(profile.validate(), Err(Error::Keys)));
    }
}

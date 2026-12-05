use crate::{language::Language, peripherals::AstroEqBand};
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const FILE_LIMIT: u64 = 1024 * 1024;
const PRESET_LIMIT: usize = 128;
const NAME_CHAR_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum EqTarget {
    Headphones,
    Microphone,
}

impl EqTarget {
    pub(super) fn name(self, lang: Language) -> &'static str {
        match self {
            Self::Headphones => lang.text("Headphones", "Auriculares"),
            Self::Microphone => lang.text("Microphone", "Micrófono"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct EqPreset {
    pub(super) name: String,
    pub(super) bands: [AstroEqBand; 10],
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct PresetFile {
    version: u8,
    headphones: Vec<EqPreset>,
    microphone: Vec<EqPreset>,
}

#[derive(Debug)]
pub(super) enum EqPresetError {
    LocalAppDataUnavailable,
    InvalidFormat,
    InvalidName,
    DuplicateName,
    PresetNotFound,
    PresetChanged,
    InvalidBands,
    LockBusy,
    Io(io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for EqPresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LocalAppDataUnavailable => "Local application data is unavailable",
            Self::InvalidFormat => "The EQ preset file has an unsupported or invalid format",
            Self::InvalidName => "Choose a name without control characters and up to 64 characters",
            Self::DuplicateName => "A preset with that name already exists",
            Self::PresetNotFound => "The selected preset no longer exists",
            Self::PresetChanged => "The selected preset changed; review it again before deleting",
            Self::InvalidBands => {
                "The EQ preset contains values outside supported frequency or gain ranges"
            }
            Self::LockBusy => "EQ presets are being changed by another SPM session; try again",
            Self::Io(_) => "Could not read or save EQ presets",
            Self::Json(_) => "Could not parse the EQ preset file",
        })
    }
}

impl Error for EqPresetError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for EqPresetError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for EqPresetError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

pub(super) struct EqPresetLibrary {
    path: PathBuf,
    data: PresetFile,
}

impl EqPresetLibrary {
    #[cfg(test)]
    pub(super) fn with_test_headphone_preset(preset: EqPreset) -> Self {
        Self {
            path: PathBuf::new(),
            data: PresetFile {
                headphones: vec![preset],
                ..Default::default()
            },
        }
    }

    pub(super) fn load() -> Result<Self, EqPresetError> {
        let local = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .ok_or(EqPresetError::LocalAppDataUnavailable)?;
        let path = PathBuf::from(local).join("SPM").join("a50-eq-presets.json");
        Self::load_at(path)
    }

    pub(super) fn load_at(path: PathBuf) -> Result<Self, EqPresetError> {
        let data = read_file(&path)?;
        Ok(Self { path, data })
    }

    pub(super) fn presets(&self, target: EqTarget) -> &[EqPreset] {
        match target {
            EqTarget::Headphones => &self.data.headphones,
            EqTarget::Microphone => &self.data.microphone,
        }
    }

    pub(super) fn add(
        &mut self,
        target: EqTarget,
        name: &str,
        bands: [AstroEqBand; 10],
    ) -> Result<(), EqPresetError> {
        let name = validate_name(name)?;
        validate_bands(&bands)?;
        let _lock = FileLock::acquire(&self.path)?;
        let mut data = read_file(&self.path)?;
        let presets = presets_mut(&mut data, target);
        if presets
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(&name))
        {
            return Err(EqPresetError::DuplicateName);
        }
        if presets.len() >= PRESET_LIMIT {
            return Err(EqPresetError::InvalidFormat);
        }
        presets.push(EqPreset { name, bands });
        persist_file(&self.path, &data)?;
        self.data = data;
        Ok(())
    }

    pub(super) fn remove(
        &mut self,
        target: EqTarget,
        expected: &EqPreset,
    ) -> Result<(), EqPresetError> {
        validate_name(&expected.name)?;
        let _lock = FileLock::acquire(&self.path)?;
        let mut data = read_file(&self.path)?;
        let presets = presets_mut(&mut data, target);
        let Some(index) = presets
            .iter()
            .position(|preset| preset.name.eq_ignore_ascii_case(&expected.name))
        else {
            return Err(EqPresetError::PresetNotFound);
        };
        if presets[index] != *expected {
            return Err(EqPresetError::PresetChanged);
        }
        presets.remove(index);
        persist_file(&self.path, &data)?;
        self.data = data;
        Ok(())
    }
}

fn presets_mut(data: &mut PresetFile, target: EqTarget) -> &mut Vec<EqPreset> {
    match target {
        EqTarget::Headphones => &mut data.headphones,
        EqTarget::Microphone => &mut data.microphone,
    }
}

fn validate_name(value: &str) -> Result<String, EqPresetError> {
    let name = value.trim();
    if name.is_empty()
        || name.chars().count() > NAME_CHAR_LIMIT
        || name.chars().any(char::is_control)
        || name.len() > 256
    {
        return Err(EqPresetError::InvalidName);
    }
    Ok(name.to_owned())
}

fn validate_bands(bands: &[AstroEqBand; 10]) -> Result<(), EqPresetError> {
    if bands.iter().any(|band| {
        !(20..=20_000).contains(&band.frequency) || !(-120..=120).contains(&band.gain_steps)
    }) {
        return Err(EqPresetError::InvalidBands);
    }
    Ok(())
}

fn validate_file(data: &PresetFile) -> Result<(), EqPresetError> {
    if data.version != 1
        || data.headphones.len() > PRESET_LIMIT
        || data.microphone.len() > PRESET_LIMIT
    {
        return Err(EqPresetError::InvalidFormat);
    }
    for presets in [&data.headphones, &data.microphone] {
        for (index, preset) in presets.iter().enumerate() {
            let Ok(name) = validate_name(&preset.name) else {
                return Err(EqPresetError::InvalidFormat);
            };
            if name.as_str() != preset.name.as_str() {
                return Err(EqPresetError::InvalidFormat);
            }
            validate_bands(&preset.bands).map_err(|_| EqPresetError::InvalidFormat)?;
            if presets[..index]
                .iter()
                .any(|other| other.name.eq_ignore_ascii_case(&preset.name))
            {
                return Err(EqPresetError::InvalidFormat);
            }
        }
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<PresetFile, EqPresetError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PresetFile {
                version: 1,
                ..PresetFile::default()
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    let mut limited = file.take(FILE_LIMIT + 1);
    limited.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(EqPresetError::InvalidFormat);
    }
    let data: PresetFile = serde_json::from_slice(&bytes)?;
    validate_file(&data)?;
    Ok(data)
}

fn persist_file(path: &Path, data: &PresetFile) -> Result<(), EqPresetError> {
    let parent = path.parent().ok_or(EqPresetError::InvalidFormat)?;
    fs::create_dir_all(parent)?;
    validate_file(data)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), data)?;
    temporary.as_file_mut().write_all(b"\n")?;
    temporary.as_file_mut().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| EqPresetError::Io(error.error))?;
    if let Ok(directory) = File::open(parent) {
        let _ = directory.sync_all();
    }
    Ok(())
}

struct FileLock {
    _file: File,
}

impl FileLock {
    fn acquire(data_path: &Path) -> Result<Self, EqPresetError> {
        if let Some(parent) = data_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut lock_path = data_path.as_os_str().to_owned();
        lock_path.push(".lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(PathBuf::from(lock_path))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(EqPresetError::LockBusy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bands() -> [AstroEqBand; 10] {
        std::array::from_fn(|index| AstroEqBand {
            frequency: 40 + index as u16 * 100,
            q_steps: 300 + index as u16,
            gain_steps: index as i8 - 5,
        })
    }

    #[test]
    fn add_is_separate_by_target_and_round_trips_full_q_precision() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a50-eq-presets.json");
        let mut library = EqPresetLibrary::load_at(path.clone()).unwrap();
        let bands = sample_bands();
        library
            .add(EqTarget::Headphones, "  Clear  ", bands)
            .unwrap();
        let reloaded = EqPresetLibrary::load_at(path).unwrap();
        assert_eq!(reloaded.presets(EqTarget::Headphones)[0].name, "Clear");
        assert_eq!(reloaded.presets(EqTarget::Headphones)[0].bands, bands);
        assert!(reloaded.presets(EqTarget::Microphone).is_empty());
        assert_eq!(
            reloaded.presets(EqTarget::Headphones)[0].bands[0].q_steps,
            300
        );
    }

    #[test]
    fn add_refuses_case_insensitive_overwrite_and_remove_is_explicit() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a50-eq-presets.json");
        let mut first = EqPresetLibrary::load_at(path.clone()).unwrap();
        let mut second = EqPresetLibrary::load_at(path).unwrap();
        first
            .add(EqTarget::Microphone, "Broadcast", sample_bands())
            .unwrap();
        assert!(matches!(
            second.add(EqTarget::Microphone, "broadcast", sample_bands()),
            Err(EqPresetError::DuplicateName)
        ));
        second
            .remove(
                EqTarget::Microphone,
                &first.presets(EqTarget::Microphone)[0],
            )
            .unwrap();
        assert!(second.presets(EqTarget::Microphone).is_empty());
    }

    #[test]
    fn remove_refuses_to_delete_a_replaced_preset() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a50-eq-presets.json");
        let mut original_writer = EqPresetLibrary::load_at(path.clone()).unwrap();
        original_writer
            .add(EqTarget::Headphones, "Studio", sample_bands())
            .unwrap();
        let stale_copy = original_writer.presets(EqTarget::Headphones)[0].clone();
        let mut competing_session = EqPresetLibrary::load_at(path).unwrap();
        competing_session
            .remove(EqTarget::Headphones, &stale_copy)
            .unwrap();
        let mut replacement_bands = sample_bands();
        replacement_bands[0].gain_steps = 24;
        competing_session
            .add(EqTarget::Headphones, "Studio", replacement_bands)
            .unwrap();
        assert!(matches!(
            original_writer.remove(EqTarget::Headphones, &stale_copy),
            Err(EqPresetError::PresetChanged)
        ));
    }
}

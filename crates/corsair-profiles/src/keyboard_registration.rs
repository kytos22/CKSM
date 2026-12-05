use corsair_devices::KeyboardId;
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const SETTINGS_DIRECTORY: &str = "SPM";
const PAIRING_FILE: &str = "paired-keyboard.json";

fn local_app_data() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| io::Error::other("Windows local application data is unavailable"))
}

pub fn load() -> io::Result<Option<KeyboardId>> {
    load_from(&local_app_data()?)
}

fn load_from(root: &Path) -> io::Result<Option<KeyboardId>> {
    for folder in [SETTINGS_DIRECTORY, "CKSM"] {
        match read_pairing(&root.join(folder).join(PAIRING_FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => return result,
        }
    }
    Ok(None)
}

fn read_pairing(path: &Path) -> io::Result<Option<KeyboardId>> {
    let file = fs::File::open(path)?;
    let mut buffer = Vec::new();
    file.take(4097).read_to_end(&mut buffer)?;
    if buffer.len() > 4096 {
        return Err(io::Error::other("The local pairing file is too large"));
    }
    let key: Option<KeyboardId> = serde_json::from_slice(&buffer)
        .map_err(|_| io::Error::other("Invalid local pairing file"))?;
    if key.as_ref().is_some_and(|key| !key.is_supported()) {
        return Err(io::Error::other(
            "Unsupported model or serial in the local pairing file",
        ));
    }
    Ok(key)
}

pub fn save(key: Option<&KeyboardId>) -> io::Result<()> {
    save_to(&local_app_data()?, key)
}

fn save_to(root: &Path, key: Option<&KeyboardId>) -> io::Result<()> {
    if key.is_some_and(|key| !key.is_supported()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported model or serial for local pairing",
        ));
    }
    let directory = root.join(SETTINGS_DIRECTORY);
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::NamedTempFile::new_in(&directory)?;
    serde_json::to_writer(&mut file, &key)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(directory.join(PAIRING_FILE))
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_link_is_used_until_spm_saves_its_own_setting() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let legacy = root.path().join("CKSM");
        let legacy_setting = br#"{"vid":6940,"pid":11028,"serial":"K70-TEST-1234"}"#;
        fs::create_dir(&legacy)?;
        fs::write(legacy.join(PAIRING_FILE), legacy_setting)?;

        let existing = load_from(root.path())?.expect("legacy pairing is available");
        save_to(root.path(), Some(&existing))?;
        let unsupported: KeyboardId =
            serde_json::from_slice(br#"{"vid":6940,"pid":11028,"serial":""}"#)?;
        let error = save_to(root.path(), Some(&unsupported)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(load_from(root.path())?, Some(existing));

        save_to(root.path(), None)?;
        assert_eq!(load_from(root.path())?, None);
        assert_eq!(fs::read(legacy.join(PAIRING_FILE))?, legacy_setting);
        Ok(())
    }
}

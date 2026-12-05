use super::{Device, Error, StoredProfileSettings};
use crate::{KeyboardId, ProfileSlot};
use corsair_hid::{Native, Transport};
use corsair_protocol::{REPORT_BYTES, Read};
use serde::Serialize;
use std::{
    fs::OpenOptions,
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const COOKIE_OFFSET: usize = 2;
const REFERENCES_OFFSET: usize = 6;
const NAME_LENGTH_OFFSET: usize = 30;
const NAME_OFFSET: usize = 32;
const MAX_DESCRIPTOR_WRITE: usize = REPORT_BYTES - 8;

impl StoredProfileSettings {
    /// Maximum UTF-8 bytes that fit the descriptor's one-block write budget.
    pub fn profile_name_limit(&self) -> Option<usize> {
        let (_, suffix) = descriptor_name_parts(&self.descriptor)?;
        MAX_DESCRIPTOR_WRITE
            .checked_sub(NAME_OFFSET + 1 + suffix.len())
            .filter(|&limit| limit > 0)
    }

    pub fn valid_profile_name(&self, name: &str) -> bool {
        let trimmed = name.trim();
        !trimmed.is_empty()
            && !name.chars().any(char::is_control)
            && self
                .profile_name_limit()
                .is_some_and(|limit| trimmed.len() <= limit)
    }

    /// Compare the stored settings independently of the name and descriptor cookie.
    pub fn same_settings_as(&self, other: &Self) -> bool {
        let Some((_, suffix)) = descriptor_name_parts(&self.descriptor) else {
            return false;
        };
        let Some((_, other_suffix)) = descriptor_name_parts(&other.descriptor) else {
            return false;
        };
        self.profile.slot == other.profile.slot
            && self.profile.descriptor_resource == other.profile.descriptor_resource
            && self.profile.primary_actuation_resource == other.profile.primary_actuation_resource
            && self.descriptor[..COOKIE_OFFSET] == other.descriptor[..COOKIE_OFFSET]
            && self.descriptor[REFERENCES_OFFSET..NAME_LENGTH_OFFSET]
                == other.descriptor[REFERENCES_OFFSET..NAME_LENGTH_OFFSET]
            && suffix == other_suffix
            && self.property_map == other.property_map
            && self.dial_table == other.dial_table
            && self.dial_modes == other.dial_modes
            && self.indicators == other.indicators
            && self.stored_dial_mode_index == other.stored_dial_mode_index
            && self.shortcut_mask == other.shortcut_mask
            && self.flash_tap == other.flash_tap
    }
}

impl Device<Native> {
    /// Rename only the selected onboard descriptor on the registered keyboard.
    pub fn rename_stored_profile(
        keyboard: &KeyboardId,
        expected: &StoredProfileSettings,
        name: &str,
        backup: &Path,
    ) -> Result<StoredProfileSettings, Error> {
        rename_stored_profile(
            || Self::connect_for(keyboard),
            keyboard,
            expected,
            name,
            backup,
            current_cookie,
        )
    }
}

fn rename_stored_profile<T: Transport>(
    mut connect: impl FnMut() -> Result<Device<T>, Error>,
    keyboard: &KeyboardId,
    expected: &StoredProfileSettings,
    name: &str,
    backup: &Path,
    timestamp: impl FnOnce() -> Result<u32, Error>,
) -> Result<StoredProfileSettings, Error> {
    if !expected.valid_profile_name(name)
        || !(28_000..=32_767).contains(&expected.profile.descriptor_resource)
    {
        return Err(Error::ProfileRenameName);
    }
    let name = name.trim();
    let slot = expected.profile.slot;
    let mut device = connect()?;
    require_hardware_mode(&mut device)?;
    let current = device.stored_profile_settings(slot)?;
    if &current != expected {
        return Err(Error::ProfileRenameChanged);
    }
    if current.profile.name == name {
        return Ok(current);
    }
    let descriptors = device.profile_descriptor_snapshots()?;
    let selected = usize::from(slot - 1);
    if descriptors[selected] != (current.profile.clone(), current.descriptor.clone()) {
        return Err(Error::ProfileRenameChanged);
    }
    check_descriptor_ownership(
        &mut device,
        &descriptors,
        current.profile.descriptor_resource,
    )?;
    let proposed = renamed_descriptor(&current, name, timestamp()?)?;
    save_rename_backup(backup, keyboard, &current, &proposed)?;
    require_hardware_mode(&mut device)?;
    if device.profile_descriptor_snapshots()? != descriptors
        || device.stored_descriptor(slot)? != descriptors[selected]
    {
        return Err(Error::ProfileRenameChanged);
    }

    let written = (|| {
        device.session.resize_small_resource(
            current.profile.descriptor_resource,
            current.descriptor.len(),
            &proposed,
        )?;
        drop(device);
        let mut device = connect()?;
        require_hardware_mode(&mut device)?;
        let actual = device.stored_profile_settings(slot)?;
        let mut expected_graph = descriptors;
        expected_graph[selected].0.name = name.to_owned();
        expected_graph[selected].1.clone_from(&proposed);
        if actual.profile.name != name
            || actual.descriptor != proposed
            || !actual.same_settings_as(&current)
            || device.profile_descriptor_snapshots()? != expected_graph
        {
            return Err(Error::ProfileRenameReadback);
        }
        Ok(actual)
    })();
    written.map_err(|source| Error::ProfileRenameCommit {
        backup: backup.to_owned(),
        source: Box::new(source),
    })
}

fn check_descriptor_ownership<T: Transport>(
    device: &mut Device<T>,
    descriptors: &[(ProfileSlot, Vec<u8>)],
    resource: u16,
) -> Result<(), Error> {
    for (profile, descriptor) in descriptors {
        let (_, suffix) = descriptor_name_parts(descriptor).ok_or(Error::ProfileRenameChanged)?;
        let mut reserved = descriptor[REFERENCES_OFFSET..NAME_LENGTH_OFFSET]
            .as_chunks::<2>()
            .0
            .iter()
            .chain(suffix.as_chunks::<2>().0);
        if reserved.any(|pair| *pair == resource.to_le_bytes())
            || device
                .stored_lighting(profile.slot)?
                .layers
                .iter()
                .any(|layer| layer.resource == resource)
            || device
                .stored_assignments(profile.slot)?
                .entries
                .iter()
                .any(|entry| entry.resource == resource)
            || device
                .stored_profile_settings(profile.slot)?
                .dial_modes
                .iter()
                .flat_map(|mode| &mode.actions)
                .any(|action| action.resource == resource)
        {
            return Err(Error::ProfileRenameShared(profile.slot));
        }
    }
    Ok(())
}

fn require_hardware_mode<T: Transport>(device: &mut Device<T>) -> Result<(), Error> {
    device.require_onboard_memory()?;
    if device.session.read(Read::DeviceMode)?.value() != 1 {
        return Err(Error::ProfileRenameMode);
    }
    Ok(())
}

fn descriptor_name_parts(descriptor: &[u8]) -> Option<(&str, &[u8])> {
    let count = usize::from(u16::from_le_bytes(
        descriptor
            .get(NAME_LENGTH_OFFSET..NAME_OFFSET)?
            .try_into()
            .ok()?,
    ));
    let (name, tail) = descriptor.get(NAME_OFFSET..)?.split_at_checked(count)?;
    let (&0, suffix) = tail.split_first()? else {
        return None;
    };
    Some((std::str::from_utf8(name).ok()?, suffix))
}

fn current_cookie() -> Result<u32, Error> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::ProfileRenameCookie)?
        .as_secs();
    u32::try_from(seconds).map_err(|_| Error::ProfileRenameCookie)
}

fn renamed_descriptor(
    current: &StoredProfileSettings,
    name: &str,
    timestamp: u32,
) -> Result<Vec<u8>, Error> {
    let (_, suffix) = descriptor_name_parts(&current.descriptor).ok_or(Error::ProfileRenameName)?;
    let mut proposed = current.descriptor[..NAME_LENGTH_OFFSET].to_vec();
    let old_cookie = u32::from_le_bytes(
        proposed[COOKIE_OFFSET..REFERENCES_OFFSET]
            .try_into()
            .expect("fixed cookie length"),
    );
    let cookie = if timestamp == old_cookie {
        timestamp.checked_add(1).ok_or(Error::ProfileRenameCookie)?
    } else {
        timestamp
    };
    proposed[COOKIE_OFFSET..REFERENCES_OFFSET].copy_from_slice(&cookie.to_le_bytes());
    proposed.extend((name.len() as u16).to_le_bytes());
    proposed.extend(name.as_bytes());
    proposed.push(0);
    proposed.extend(suffix);
    Ok(proposed)
}

#[derive(Serialize)]
struct RenameBackup<'a> {
    format: &'static str,
    version: u8,
    keyboard: &'a KeyboardId,
    slot: u8,
    descriptor_resource: u16,
    original_descriptor: &'a [u8],
    proposed_descriptor: &'a [u8],
}

fn save_rename_backup(
    path: &Path,
    keyboard: &KeyboardId,
    current: &StoredProfileSettings,
    proposed: &[u8],
) -> Result<(), Error> {
    let backup = RenameBackup {
        format: "spm-profile-rename",
        version: 1,
        keyboard,
        slot: current.profile.slot,
        descriptor_resource: current.profile.descriptor_resource,
        original_descriptor: &current.descriptor,
        proposed_descriptor: proposed,
    };
    let saved = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        serde_json::to_writer(&mut file, &backup).map_err(std::io::Error::other)?;
        file.write_all(b"\n")?;
        file.sync_all()
    })();
    saved.map_err(|source| Error::ProfileRenameBackup {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Identity, KNOWN_FIRMWARE, PID, Region, VID};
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

    type Files = Rc<RefCell<BTreeMap<u16, Vec<u8>>>>;
    const DESCRIPTOR: u16 = 0x6d60;
    const PROPERTIES: u16 = 0x6d67;

    struct Mock {
        files: Files,
        opened: Option<u16>,
        mode: u8,
    }

    impl Transport for Mock {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            reply[2] = request[2];
            if request == Read::DeviceMode.report() {
                reply[4] = self.mode;
                return Ok(());
            }
            match request[2..6] {
                [0x0d, 0 | 2, lo, hi] => {
                    let id = u16::from_le_bytes([lo, hi]);
                    assert!(self.files.borrow().contains_key(&id));
                    assert!(self.opened.replace(id).is_none());
                }
                [0x09, 0 | 2, _, _] => {
                    let size = self.files.borrow()[&self.opened.unwrap()].len() as u32;
                    reply[6..10].copy_from_slice(&size.to_le_bytes());
                }
                [0x08, 0, _, _] => {
                    let files = self.files.borrow();
                    let bytes = &files[&self.opened.unwrap()];
                    reply[4..4 + bytes.len()].copy_from_slice(bytes);
                }
                [0x06, 2, _, _] => {
                    assert_eq!(self.opened, Some(DESCRIPTOR));
                    let size = u32::from_le_bytes(request[4..8].try_into().unwrap()) as usize;
                    self.files
                        .borrow_mut()
                        .insert(DESCRIPTOR, request[8..8 + size].to_vec());
                }
                [0x05, 1, 0 | 2, _] => assert!(self.opened.take().is_some()),
                _ => panic!("unexpected report: {:?}", &request[..8]),
            }
            Ok(())
        }
    }

    fn connect(files: Files, mode: u8) -> impl FnMut() -> Result<Device<Mock>, Error> {
        move || {
            Ok(Device {
                session: Session::new(Mock {
                    files: files.clone(),
                    opened: None,
                    mode,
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

    fn files() -> Files {
        let mut files = BTreeMap::new();
        let mut index = vec![0x13, 0, 5, 0];
        for id in DESCRIPTOR..DESCRIPTOR + 5 {
            index.extend(id.to_le_bytes());
            let mut descriptor = vec![0; 32];
            descriptor[..6].copy_from_slice(&[0x1e, 0xf1, 9, 0, 0, 0]);
            descriptor[8..10].copy_from_slice(&PROPERTIES.to_le_bytes());
            descriptor[24..26].copy_from_slice(&0x6d69_u16.to_le_bytes());
            descriptor[30..32].copy_from_slice(&33_u16.to_le_bytes());
            descriptor.extend(b"K70 PRO RGB TKL Default Profile 1");
            descriptor.push(0);
            descriptor.extend([0x97, 0x6d, 0x98, 0x6d, 0x99, 0x6d, 0, 0]);
            files.insert(id, descriptor);
        }
        files.insert(0x000f, index);
        files.insert(
            PROPERTIES,
            vec![0x3d, 0xd4, 1, 0, 0x49, 0, 0x55, 0x44, 0x33, 0],
        );
        Rc::new(RefCell::new(files))
    }

    fn keyboard() -> KeyboardId {
        KeyboardId {
            vid: VID,
            pid: PID,
            serial: UsbSerial::parse("test-unit-0001").unwrap(),
        }
    }

    struct Backup(PathBuf);

    impl Backup {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            Self(std::env::temp_dir().join(format!(
                "spm-rename-test-{}-{}.json",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            )))
        }
    }

    impl Drop for Backup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn grows_and_shrinks_one_descriptor_preserving_full_suffix_and_all_other_files() {
        let files = files();
        let mut read = connect(files.clone(), 1);
        let before = files.borrow().clone();
        let expected = read().unwrap().stored_profile_settings(1).unwrap();
        let grown = "Mi configuración española de precisión";
        assert!(grown.len() > expected.profile.name.len());
        let backup = Backup::new();
        let longer = rename_stored_profile(
            connect(files.clone(), 1),
            &keyboard(),
            &expected,
            &format!("  {grown}  "),
            &backup.0,
            || Ok(9),
        )
        .unwrap();
        assert_eq!(longer.profile.name, grown);
        assert_eq!(longer.descriptor[2..6], 10_u32.to_le_bytes());
        assert_eq!(
            longer.descriptor[30..32],
            (grown.len() as u16).to_le_bytes()
        );
        assert!(longer.same_settings_as(&expected));
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&backup.0).unwrap()).unwrap();
        assert_eq!(
            saved["original_descriptor"],
            serde_json::json!(expected.descriptor)
        );
        assert_eq!(
            saved["proposed_descriptor"],
            serde_json::json!(longer.descriptor)
        );

        let backup = Backup::new();
        let shorter = rename_stored_profile(
            connect(files.clone(), 1),
            &keyboard(),
            &longer,
            "É",
            &backup.0,
            || Ok(11),
        )
        .unwrap();
        assert_eq!(shorter.profile.name, "É");
        assert_eq!(shorter.descriptor[30..32], 2_u16.to_le_bytes());
        assert!(shorter.same_settings_as(&expected));
        assert_eq!(shorter.descriptor.len(), 43);
        assert_eq!(shorter.descriptor[6..30], before[&DESCRIPTOR][6..30]);
        assert_eq!(&shorter.descriptor[35..], &before[&DESCRIPTOR][66..]);
        for (id, bytes) in before {
            if id != DESCRIPTOR {
                assert_eq!(files.borrow()[&id], bytes);
            }
        }
    }

    #[test]
    fn rejects_byte_limit_control_characters_shared_descriptors_and_stale_or_host_snapshots() {
        let files = files();
        let mut read = connect(files.clone(), 1);
        let expected = read().unwrap().stored_profile_settings(1).unwrap();
        assert_eq!(expected.profile_name_limit(), Some(208));
        assert!(expected.valid_profile_name(&"é".repeat(104)));
        assert!(!expected.valid_profile_name(&"é".repeat(105)));
        assert!(!expected.valid_profile_name("   "));
        assert!(!expected.valid_profile_name("valid\n"));
        let backup = Backup::new();
        assert!(matches!(
            rename_stored_profile(
                connect(files.clone(), 2),
                &keyboard(),
                &expected,
                "New",
                &backup.0,
                || Ok(11)
            ),
            Err(Error::ProfileRenameMode)
        ));
        files.borrow_mut().get_mut(&(DESCRIPTOR + 1)).unwrap()[8..10]
            .copy_from_slice(&DESCRIPTOR.to_le_bytes());
        assert!(matches!(
            rename_stored_profile(
                connect(files.clone(), 1),
                &keyboard(),
                &expected,
                "New",
                &backup.0,
                || Ok(11)
            ),
            Err(Error::ProfileRenameShared(2))
        ));
        files.borrow_mut().get_mut(&DESCRIPTOR).unwrap()[2] ^= 1;
        assert!(matches!(
            rename_stored_profile(
                connect(files, 1),
                &keyboard(),
                &expected,
                "New",
                &backup.0,
                || Ok(11)
            ),
            Err(Error::ProfileRenameChanged)
        ));
        assert!(!backup.0.exists());
    }
}

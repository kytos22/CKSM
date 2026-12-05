use super::{DeviceKind, Inventory, Peripheral, RegisteredPeripheral};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const SETTINGS_DIRECTORY: &str = "SPM";
const REGISTRY_FILE: &str = "registered-peripherals.json";
const MOUSE_MODEL_FILE: &str = "registered-mouse-model.json";
const MAX_REGISTRY_BYTES: u64 = 16 * 1024;

fn local_app_data() -> io::Result<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Windows local application data is unavailable"))
}

pub(super) fn load() -> io::Result<Vec<RegisteredPeripheral>> {
    load_from(&local_app_data()?)
}

pub(super) fn mouse_model(registration: &RegisteredPeripheral) -> Option<Peripheral> {
    let transport = Peripheral::from_pid(registration.pid)?;
    if transport.is_direct_mouse() {
        return Some(transport);
    }
    let pid = load_mouse_model(&local_app_data().ok()?, registration)?;
    Peripheral::from_pid(pid)
}

pub(super) fn with_current<T>(
    operation: impl FnOnce(Vec<RegisteredPeripheral>) -> Result<T, String>,
) -> Result<T, String> {
    let root = local_app_data().map_err(|error| error.to_string())?;
    let _lock = lock_registry(&root).map_err(|error| error.to_string())?;
    operation(load_from(&root).map_err(|error| error.to_string())?)
}

pub(super) fn with_discovery(
    operation: impl FnOnce(Vec<RegisteredPeripheral>) -> Result<Inventory, String>,
) -> Result<Inventory, String> {
    discover_at(
        &local_app_data().map_err(|error| error.to_string())?,
        operation,
    )
}

fn discover_at(
    root: &Path,
    operation: impl FnOnce(Vec<RegisteredPeripheral>) -> Result<Inventory, String>,
) -> Result<Inventory, String> {
    let _lock = lock_registry(root).map_err(|error| error.to_string())?;
    let mut inventory = operation(load_from(root).map_err(|error| error.to_string())?)?;
    if let Some(registration) = inventory.registered(DeviceKind::Mouse)
        && registration.pid == Peripheral::SuperlightReceiver.product_id()
    {
        let cached = load_mouse_model(root, registration);
        match inventory.mouse_model_pid {
            Some(pid) if cached != Some(pid) => {
                // A cache write failure should not hide a connected device.
                let _ = persist_mouse_model(root, registration, pid);
            }
            None => inventory.mouse_model_pid = cached,
            Some(_) => {}
        }
    }
    Ok(inventory)
}

fn persist_mouse_model(
    root: &Path,
    registration: &RegisteredPeripheral,
    pid: u16,
) -> io::Result<()> {
    let record = MouseModelRecord {
        registration: registration.clone(),
        pid,
    };
    persist_json(root, MOUSE_MODEL_FILE, &record)
}

#[derive(Serialize, Deserialize)]
struct MouseModelRecord {
    registration: RegisteredPeripheral,
    pid: u16,
}

fn load_mouse_model(root: &Path, registration: &RegisteredPeripheral) -> Option<u16> {
    let path = root.join(SETTINGS_DIRECTORY).join(MOUSE_MODEL_FILE);
    let record: MouseModelRecord = read_json(&path).ok()?;
    (record.registration == *registration
        && Peripheral::from_pid(record.pid).is_some_and(Peripheral::is_direct_mouse))
    .then_some(record.pid)
}

fn lock_registry(root: &Path) -> io::Result<fs::File> {
    let directory = root.join(SETTINGS_DIRECTORY);
    fs::create_dir_all(&directory)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("registered-peripherals.lock"))?;
    file.lock()?;
    Ok(file)
}

fn load_from(root: &Path) -> io::Result<Vec<RegisteredPeripheral>> {
    match read_registry(&root.join(SETTINGS_DIRECTORY).join(REGISTRY_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        result => result,
    }
}

fn read_registry(path: &Path) -> io::Result<Vec<RegisteredPeripheral>> {
    let registrations: Vec<RegisteredPeripheral> = read_json(path)?;
    validate_registry(&registrations)?;
    Ok(registrations)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let file = fs::File::open(path)?;
    let mut buffer = Vec::new();
    file.take(MAX_REGISTRY_BYTES + 1).read_to_end(&mut buffer)?;
    if buffer.len() as u64 > MAX_REGISTRY_BYTES {
        return Err(io::Error::other(
            "The local peripheral registry is too large",
        ));
    }
    serde_json::from_slice(&buffer)
        .map_err(|_| io::Error::other("Invalid local peripheral registry"))
}

fn validate_registry(registrations: &[RegisteredPeripheral]) -> io::Result<()> {
    let mut mouse = false;
    let mut headset = false;
    for registration in registrations {
        let kind_already_seen = match registration.kind {
            DeviceKind::Mouse => std::mem::replace(&mut mouse, true),
            DeviceKind::Headset => std::mem::replace(&mut headset, true),
        };
        if kind_already_seen || !is_valid_registration(registration) {
            return Err(io::Error::other("Invalid local peripheral registration"));
        }
    }
    Ok(())
}

fn is_valid_registration(value: &RegisteredPeripheral) -> bool {
    if !value.serial.is_valid() {
        return false;
    }
    match value.kind {
        DeviceKind::Mouse => {
            matches!(value.pid, 0xc54d | 0xc09b | 0xc0a0)
                && value.unit_id.as_deref().is_some_and(is_valid_unit_id)
        }
        DeviceKind::Headset => value.pid == 0x0b1c && value.unit_id.is_none(),
    }
}

fn is_valid_unit_id(value: &str) -> bool {
    value.len() == 8
        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        && value.bytes().any(|byte| byte != b'0')
}

pub(super) fn update(
    kind: DeviceKind,
    value: Option<RegisteredPeripheral>,
    mouse_model: Option<u16>,
) -> io::Result<Vec<RegisteredPeripheral>> {
    update_at(&local_app_data()?, kind, value, mouse_model)
}

fn update_at(
    root: &Path,
    kind: DeviceKind,
    value: Option<RegisteredPeripheral>,
    mouse_model: Option<u16>,
) -> io::Result<Vec<RegisteredPeripheral>> {
    let _lock = lock_registry(root)?;
    let mut registrations = load_from(root)?;
    if value.as_ref().is_some_and(|registration| {
        registration.kind != kind || !is_valid_registration(registration)
    }) {
        return Err(io::Error::other("Invalid local peripheral registration"));
    }
    if value.is_some() && registrations.iter().any(|device| device.kind == kind) {
        return Err(io::Error::other(
            "Forget the existing registration before registering another unit",
        ));
    }
    let forget_mouse = kind == DeviceKind::Mouse && value.is_none();
    registrations.retain(|registration| registration.kind != kind);
    if let Some(value) = value {
        registrations.push(value);
    }
    persist(root, &registrations)?;
    if forget_mouse {
        let _ = fs::remove_file(root.join(SETTINGS_DIRECTORY).join(MOUSE_MODEL_FILE));
    } else if let Some(pid) = mouse_model
        && let Some(mouse) = registrations.iter().find(|registration| {
            registration.kind == kind
                && registration.pid == Peripheral::SuperlightReceiver.product_id()
        })
    {
        let _ = persist_mouse_model(root, mouse, pid);
    }
    Ok(registrations)
}

fn persist(root: &Path, registrations: &[RegisteredPeripheral]) -> io::Result<()> {
    validate_registry(registrations)?;
    persist_json(root, REGISTRY_FILE, registrations)
}

fn persist_json(root: &Path, name: &str, record: &(impl Serialize + ?Sized)) -> io::Result<()> {
    let directory = root.join(SETTINGS_DIRECTORY);
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::NamedTempFile::new_in(&directory)?;
    serde_json::to_writer(&mut file, record)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(directory.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse() -> RegisteredPeripheral {
        RegisteredPeripheral {
            kind: DeviceKind::Mouse,
            pid: 0xc09b,
            serial: corsair_hid::UsbSerial::parse("mouse-test").unwrap(),
            unit_id: Some("12ABCDEF".to_owned()),
        }
    }

    fn headset() -> RegisteredPeripheral {
        RegisteredPeripheral {
            kind: DeviceKind::Headset,
            pid: 0x0b1c,
            serial: corsair_hid::UsbSerial::parse("headset-test").unwrap(),
            unit_id: None,
        }
    }

    #[test]
    fn persists_both_registrations_then_unregisters_and_reloads() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        assert_eq!(
            update_at(root.path(), DeviceKind::Mouse, Some(mouse()), None)?,
            vec![mouse()]
        );
        let both = update_at(root.path(), DeviceKind::Headset, Some(headset()), None)?;
        assert_eq!(both, vec![mouse(), headset()]);
        assert_eq!(load_from(root.path())?, both);

        let remaining = update_at(root.path(), DeviceKind::Mouse, None, None)?;
        assert_eq!(remaining, vec![headset()]);
        assert_eq!(load_from(root.path())?, vec![headset()]);
        Ok(())
    }

    #[test]
    fn remembers_verified_wireless_model_across_restart_and_clears_on_forget() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let mut mouse = mouse();
        mouse.pid = Peripheral::SuperlightReceiver.product_id();
        update_at(root.path(), DeviceKind::Mouse, Some(mouse.clone()), None)?;
        let path = root.path().join(SETTINGS_DIRECTORY).join(REGISTRY_FILE);
        let original_registry = fs::read(&path)?;
        let model = Peripheral::SuperlightDexUsb;
        let discover = |model_pid| {
            discover_at(root.path(), |registered| {
                Ok(Inventory {
                    registered,
                    mouse_model_pid: model_pid,
                    ..Inventory::default()
                })
            })
            .unwrap()
        };
        assert_eq!(discover(None).mouse_model(), None);
        assert_eq!(
            discover(Some(model.product_id())).mouse_model(),
            Some(model)
        );
        assert_eq!(discover(None).mouse_model(), Some(model));
        assert_eq!(fs::read(path)?, original_registry);

        let mut replacement = mouse.clone();
        replacement.unit_id = Some("87654321".into());
        assert_eq!(load_mouse_model(root.path(), &replacement), None);
        update_at(root.path(), DeviceKind::Mouse, None, None)?;
        assert_eq!(load_mouse_model(root.path(), &mouse), None);
        update_at(
            root.path(),
            DeviceKind::Mouse,
            Some(mouse),
            Some(model.product_id()),
        )?;
        assert_eq!(discover(None).mouse_model(), Some(model));
        Ok(())
    }
}

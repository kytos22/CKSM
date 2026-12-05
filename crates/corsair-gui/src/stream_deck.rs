use crate::{
    language::Language,
    peripherals::{self, DeviceKind, Peripheral, Reading},
    worker::{Command, StreamDeckKeyboard, unique_control_path},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SCHEMA_VERSION: u8 = 1;
const REQUEST_FILE: &str = "request.json";
const TELEMETRY_FILE: &str = "telemetry.json";
const IDLE_INTERVAL: Duration = Duration::from_secs(2);
const READ_INTERVAL: Duration = Duration::from_secs(15);
const REQUEST_MAX_AGE: u64 = 20_000;

pub struct StreamDeckBridge {
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl StreamDeckBridge {
    pub fn spawn(keyboard_commands: Sender<Command>) -> Self {
        let (stop, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("spm-stream-deck".into())
            .spawn(move || {
                let Some(root) = env::var_os("LOCALAPPDATA") else {
                    return;
                };
                let folder = PathBuf::from(root).join("SPM").join("stream-deck");
                let mut previous_devices = Vec::new();
                let mut last_refresh = 0;
                let mut next_read = Instant::now();
                while let Err(RecvTimeoutError::Timeout) = receiver.recv_timeout(IDLE_INTERVAL) {
                    let Some(request) = read_request(&folder) else {
                        previous_devices.clear();
                        continue;
                    };
                    let now = Instant::now();
                    let refresh = request.refresh && request.updated_at != last_refresh;
                    if request.devices != previous_devices || now >= next_read || refresh {
                        let snapshot = measure(&request.devices, &keyboard_commands);
                        let _ = write_snapshot(&folder, &snapshot);
                        previous_devices = request.devices;
                        if refresh {
                            last_refresh = request.updated_at;
                        }
                        next_read = Instant::now() + READ_INTERVAL;
                    }
                }
                let path = folder.join(TELEMETRY_FILE);
                if read_json::<Owner>(&path).is_some_and(|owner| owner.pid == std::process::id()) {
                    let _ = fs::remove_file(path);
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for StreamDeckBridge {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Device {
    Keyboard,
    Mouse,
    Headset,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    version: u8,
    updated_at: u64,
    devices: Vec<Device>,
    #[serde(default)]
    refresh: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    version: u8,
    updated_at: u64,
    #[serde(flatten)]
    owner: Owner,
    devices: BTreeMap<Device, DeviceStatus>,
}

#[derive(Deserialize, Serialize)]
struct Owner {
    pid: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ConnectionState {
    Connected,
    Disconnected,
    Waiting,
    Unregistered,
    Unavailable,
}

#[derive(Serialize)]
struct DeviceStatus {
    name: &'static str,
    state: ConnectionState,
    metrics: BTreeMap<&'static str, DisplayValue>,
}

#[derive(Serialize)]
struct DisplayValue {
    en: String,
    es: String,
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let file = fs::File::open(path).ok()?;
    let mut buffer = Vec::new();
    file.take(8193).read_to_end(&mut buffer).ok()?;
    if buffer.len() > 8192 {
        return None;
    }
    serde_json::from_slice(&buffer).ok()
}

fn read_request(folder: &Path) -> Option<Request> {
    let mut request: Request = read_json(&folder.join(REQUEST_FILE))?;
    let age = unix_millis().checked_sub(request.updated_at)?;
    if request.version != SCHEMA_VERSION
        || age > REQUEST_MAX_AGE
        || !(1..=3).contains(&request.devices.len())
    {
        return None;
    }
    request.devices.sort_unstable();
    request.devices.dedup();
    Some(request)
}

fn measure(devices: &[Device], keyboard_commands: &Sender<Command>) -> Snapshot {
    let inventory = devices
        .iter()
        .any(|device| *device != Device::Keyboard)
        .then(peripherals::discover);
    let statuses = devices
        .iter()
        .map(|&device| {
            let status = match device {
                Device::Keyboard => keyboard_status(keyboard_commands),
                Device::Mouse => peripheral_status(inventory.as_ref(), DeviceKind::Mouse),
                Device::Headset => peripheral_status(inventory.as_ref(), DeviceKind::Headset),
            };
            (device, status)
        })
        .collect();
    Snapshot {
        version: SCHEMA_VERSION,
        updated_at: unix_millis(),
        owner: Owner {
            pid: std::process::id(),
        },
        devices: statuses,
    }
}

fn keyboard_status(commands: &Sender<Command>) -> DeviceStatus {
    let mut status = DeviceStatus {
        name: corsair_devices::MODEL,
        state: ConnectionState::Unavailable,
        metrics: BTreeMap::new(),
    };
    status.state = match corsair_profiles::keyboard_registration::load() {
        Ok(Some(keyboard)) => match corsair_devices::interfaces() {
            Ok(interfaces) if unique_control_path(&interfaces, &keyboard).is_some() => {
                let (reply, result) = mpsc::channel();
                if commands
                    .send(Command::ReadStreamDeckKeyboard { keyboard, reply })
                    .is_ok()
                    && let Ok(reading) = result.recv_timeout(Duration::from_secs(3))
                {
                    status.metrics = keyboard_metrics(reading);
                }
                ConnectionState::Connected
            }
            Ok(_) => ConnectionState::Disconnected,
            Err(_) => ConnectionState::Unavailable,
        },
        Ok(None) => ConnectionState::Unregistered,
        Err(_) => ConnectionState::Unavailable,
    };
    status
}

fn keyboard_metrics(reading: StreamDeckKeyboard) -> BTreeMap<&'static str, DisplayValue> {
    let mut values = BTreeMap::new();
    if let Some(performance) = reading.performance {
        let hz = format!("{} Hz", performance.active_polling_hz());
        values.insert(
            "polling",
            DisplayValue {
                en: hz.clone(),
                es: hz,
            },
        );
        let (en, es) = if performance.game_mode {
            ("On", "Activado")
        } else {
            ("Off", "Desactivado")
        };
        values.insert(
            "game_mode",
            DisplayValue {
                en: en.into(),
                es: es.into(),
            },
        );
    }
    if let Some(slot) = reading.active_slot {
        values.insert(
            "profile",
            DisplayValue {
                en: format!("Slot {slot}"),
                es: format!("Ranura {slot}"),
            },
        );
    }
    if let Some(lighting) = reading.lighting {
        values.insert(
            "brightness",
            DisplayValue {
                en: crate::brightness_percentage(
                    lighting.brightness_tenths_percent,
                    Language::English,
                ),
                es: crate::brightness_percentage(
                    lighting.brightness_tenths_percent,
                    Language::Spanish,
                ),
            },
        );
    }
    values
}

fn peripheral_status(
    inventory: Option<&Result<peripherals::Inventory, String>>,
    kind: DeviceKind,
) -> DeviceStatus {
    let name = match kind {
        DeviceKind::Mouse if matches!(inventory, Some(Ok(list)) if list.mouse_model() == Some(Peripheral::SuperlightDexUsb)) => {
            "PRO X SUPERLIGHT 2 DEX"
        }
        DeviceKind::Mouse => "PRO X SUPERLIGHT 2",
        DeviceKind::Headset => "ASTRO A50 (Gen 5)",
    };
    let mut status = DeviceStatus {
        name,
        state: ConnectionState::Unavailable,
        metrics: BTreeMap::new(),
    };
    let Some(Ok(inventory)) = inventory else {
        return status;
    };
    if inventory.registered(kind).is_none() {
        status.state = ConnectionState::Unregistered;
    } else if inventory.connected(kind) {
        if let Ok(snapshot) = peripherals::read(kind, false) {
            status.state = ConnectionState::Connected;
            status.metrics = extract_metrics(&snapshot.readings);
            if kind == DeviceKind::Headset && status.metrics.contains_key("battery") {
                status
                    .metrics
                    .entry("charge")
                    .or_insert_with(|| DisplayValue {
                        en: "Undocked".into(),
                        es: "Fuera de base".into(),
                    });
            }
            if let Some(profile) = snapshot.profiles {
                let value = if profile.active > 0x100 {
                    format!("{} (ROM)", profile.active - 0x100)
                } else {
                    profile.active.to_string()
                };
                status.metrics.insert(
                    "profile",
                    DisplayValue {
                        en: value.clone(),
                        es: value,
                    },
                );
            }
        }
    } else if kind == DeviceKind::Mouse && inventory.waiting_for_wireless_mouse() {
        status.state = ConnectionState::Waiting;
    } else {
        status.state = ConnectionState::Disconnected;
    }
    status
}

fn extract_metrics(readings: &[Reading]) -> BTreeMap<&'static str, DisplayValue> {
    let mut values = BTreeMap::new();
    for reading in readings {
        let key = match reading.english {
            "Battery" | "Battery (docked / charging)" => "battery",
            "Battery status" => "charge",
            "X sensitivity" => "dpi_x",
            "Y sensitivity" => "dpi_y",
            "Report rate" => "polling",
            "Headset volume step" => "volume",
            "Game / voice mix" => "mix",
            "Onboard profile" => "profile",
            _ => continue,
        };
        values.insert(
            key,
            DisplayValue {
                en: reading.value(Language::English).to_owned(),
                es: reading.value(Language::Spanish).to_owned(),
            },
        );
        if reading.english == "Battery (docked / charging)" {
            values.insert(
                "charge",
                DisplayValue {
                    en: "Docked / charging".into(),
                    es: "En base / carga".into(),
                },
            );
        }
    }
    values
}

fn write_snapshot(folder: &Path, snapshot: &Snapshot) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(&mut file, snapshot)?;
    file.write_all(b"\n")?;
    file.persist(folder.join(TELEMETRY_FILE))
        .map_err(|error| error.error)?;
    Ok(())
}

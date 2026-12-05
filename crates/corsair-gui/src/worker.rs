use crate::peripherals::{
    self, Connection, DeviceKind, Inventory, MouseProfiles, PeripheralEdit, PeripheralSnapshot,
    RegisteredPeripheral, RegisteredSettings, SettingsScope,
};
use corsair_devices::KeyboardId;
use corsair_devices::{
    ActuationTable, AdvancedActuationChange, AdvancedActuationTable, Analog,
    AnimatedLightingControls, ConsumerControl, ConsumerControls, Device, DigitalKeys, Error,
    FlashTapStatus, GameLighting, GameModeActuation, GameModeSettings, Identity, InterfaceReport,
    KeyTravel, LightingMode, LightingPreset, LightingRecovery, LightingStatus, PerformanceChange,
    PerformanceStatus, ProfileSlot, RapidTriggerEntry, RapidTriggerSource, RapidTriggerTable,
    Region, SensorCalibration, StandardKeys, StaticLightingLayer, StoredAssignments,
    StoredFlashTap, StoredLighting, StoredProfileSettings, StoredProfileSettingsDraft,
    StoredRemapChange,
};
use corsair_hid::usb::UsbConnection;
use corsair_profiles::{ActuationBackup, ActuationBackupError, DeviceSnapshot};
use eframe::egui;
use std::{
    fs,
    io::ErrorKind,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

const USB_SCAN_INTERVAL: Duration = Duration::from_secs(3);
const LIGHTING_BACKUP_DIR: &str = "keyboard-lighting-backups";

fn create_keyboard_lighting(
    keyboard: Option<&KeyboardId>,
    expected: &StoredLighting,
    proposed: &[StaticLightingLayer],
) -> Result<StoredLighting, String> {
    let keyboard = keyboard.ok_or("Register the keyboard before saving its lighting")?;
    let file = keyboard_backup_path(LIGHTING_BACKUP_DIR, expected.profile.slot)?;
    Device::create_static_lighting(keyboard, expected, proposed, &file)
        .map_err(|error| error.to_string())
}

fn keyboard_backup_directory(directory: &str) -> Result<PathBuf, String> {
    let app_data = std::env::var_os("LOCALAPPDATA")
        .ok_or("Windows local application data is unavailable for the keyboard backup")?;
    Ok(PathBuf::from(app_data).join("SPM").join(directory))
}

fn keyboard_backup_path(directory: &str, slot: u8) -> Result<PathBuf, String> {
    let dir = keyboard_backup_directory(directory)?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let timestamp = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    Ok(dir.join(format!("slot-{slot}-{timestamp}.txt")))
}

#[derive(Default)]
pub(super) struct LightingRecoveryList {
    pub(super) entries: Vec<SavedLightingRecovery>,
    pub(super) legacy: bool,
}

pub(super) struct SavedLightingRecovery {
    pub(super) backup: LightingRecovery,
    pub(super) modified: Option<SystemTime>,
}

fn list_lighting_recovery(
    keyboard: &KeyboardId,
    current: &StoredLighting,
) -> Result<LightingRecoveryList, String> {
    let directory = keyboard_backup_directory(LIGHTING_BACKUP_DIR)?;
    let prefix = format!("slot-{}-", current.profile.slot);
    let mut list = LightingRecoveryList::default();
    let files = match fs::read_dir(directory) {
        Ok(files) => files,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(list),
        Err(error) => return Err(error.to_string()),
    };
    for file in files {
        let file = file.map_err(|error| error.to_string())?;
        if !file.file_name().to_str().is_some_and(|name| {
            name.strip_prefix(&prefix)
                .and_then(|suffix| suffix.strip_suffix(".txt"))
                .is_some_and(|timestamp| timestamp.parse::<u128>().is_ok())
        }) || !file.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        match LightingRecovery::load(&file.path()) {
            Ok(backup) if backup.matches(keyboard, current) => {
                list.entries.push(SavedLightingRecovery {
                    backup,
                    modified: file.metadata().and_then(|info| info.modified()).ok(),
                });
            }
            Err(Error::LightingRecoveryLegacy) => list.legacy = true,
            _ => {}
        }
    }
    list.entries
        .sort_by_key(|entry| std::cmp::Reverse(entry.modified));
    Ok(list)
}

pub(super) enum LightingSave {
    Edit,
    Replace,
    Restore,
}

pub enum Command {
    Scan,
    RefreshKeyboardCard {
        include_profiles: bool,
        include_game_mode: bool,
        include_actuation_override: bool,
        include_lighting_source: bool,
        include_diagnostics: bool,
        rapid_trigger: Option<RapidTriggerSource>,
    },
    SetPairing(Option<KeyboardId>),
    RegisterPeripheral(Connection),
    ForgetPeripheral(DeviceKind),
    ReadPeripheral {
        kind: DeviceKind,
        include_details: bool,
        settings: Option<SettingsScope>,
    },
    ReadMouseMacroStorage(RegisteredPeripheral),
    ApplyPeripheralEdit(RegisteredPeripheral, PeripheralEdit),
    ReadStreamDeckKeyboard {
        keyboard: KeyboardId,
        reply: Sender<StreamDeckKeyboard>,
    },
    SelectKeyboardProfile {
        keyboard: KeyboardId,
        expected: u8,
        target: u8,
    },
    SelectMouseProfile {
        device: RegisteredPeripheral,
        expected: u16,
        target: u16,
    },
    ReadPerformance,
    ChangePerformance {
        expected: PerformanceStatus,
        change: PerformanceChange,
    },
    SaveGameModeOverrides {
        expected: GameModeSettings,
        proposed: GameModeSettings,
    },
    SaveGameModeActuation {
        expected: GameModeActuation,
        proposed: GameModeActuation,
    },
    ReadStoredFlashTap(u8),
    SaveStoredFlashTap {
        expected: StoredFlashTap,
        proposed: FlashTapStatus,
        color: [u8; 3],
    },
    ReadProfileSettings(u8),
    SaveProfileSettings {
        expected: StoredProfileSettings,
        proposed: StoredProfileSettingsDraft,
    },
    RenameProfile {
        expected: StoredProfileSettings,
        name: String,
    },
    ReadAssignments(u8),
    SaveKeyRemaps {
        expected: StoredAssignments,
        changes: Vec<StoredRemapChange>,
    },
    ReadActuation(u8),
    SetPrimaryActuation {
        expected: ActuationTable,
        proposed: ActuationTable,
    },
    SaveProfileRapidTrigger {
        expected: RapidTriggerTable,
        proposed: Vec<RapidTriggerEntry>,
    },
    SaveAdvancedActuation {
        expected: AdvancedActuationTable,
        changes: Vec<AdvancedActuationChange>,
    },
    ReadLighting,
    SetBrightness {
        expected: LightingStatus,
        brightness: u16,
    },
    ReadOnboardLighting(u8),
    SaveOnboardColor {
        expected: StoredLighting,
        rgb: [u8; 3],
    },
    SaveStaticLighting {
        expected: StoredLighting,
        proposed: Vec<StaticLightingLayer>,
    },
    SaveAnimatedLighting {
        expected: StoredLighting,
        index: usize,
        proposed: AnimatedLightingControls,
    },
    ReplaceLightingPreset {
        expected: StoredLighting,
        preset: LightingPreset,
    },
    ListLightingRecovery {
        keyboard: KeyboardId,
        expected: StoredLighting,
    },
    RestoreLighting {
        expected: StoredLighting,
        backup: LightingRecovery,
    },
    CreateStaticLighting {
        expected: StoredLighting,
        proposed: Vec<StaticLightingLayer>,
    },
    OpenActuationBackup(PathBuf),
    ExportActuationBackup(PathBuf, ActuationBackup),
    VerifyActuation(ActuationBackup),
    SetMonitoring(bool),
    Exit,
}

pub enum Event {
    Usb(Result<Vec<InterfaceReport>, String>),
    Peripherals(Result<Inventory, String>),
    ScanFinished,
    PeripheralRegistration(DeviceKind, Result<(), String>),
    PeripheralReadings(DeviceKind, Result<PeripheralSnapshot, String>),
    PeripheralSettings(SettingsScope, Result<RegisteredSettings, String>),
    MouseMacroStorage(RegisteredPeripheral, Result<Option<usize>, String>),
    PeripheralEdited(RegisteredPeripheral, Result<(), String>),
    KeyboardCard(Result<KeyboardCard, String>),
    KeyboardProfileSelected(KeyboardId, Result<u8, String>),
    MouseProfileSelected(RegisteredPeripheral, Result<Option<MouseProfiles>, String>),
    Snapshot(Result<DeviceSnapshot, String>),
    Pairing(Result<Option<KeyboardId>, String>),
    Performance {
        changed: bool,
        result: Result<(Identity, PerformanceStatus), corsair_devices::Error>,
    },
    GameModeSettingsSaved(Result<(Identity, GameModeSettings), String>),
    GameModeActuationSaved(Result<GameModeActuation, String>),
    StoredFlashTapRead(u8, Result<StoredFlashTap, String>),
    StoredFlashTapSaved(u8, Result<StoredFlashTap, String>),
    ProfileSettings(u8, Result<StoredProfileSettings, String>),
    ProfileSettingsSaved(u8, Result<StoredProfileSettings, String>),
    ProfileRenamed(u8, Result<StoredProfileSettings, String>),
    Assignments(u8, Result<StoredAssignments, String>),
    KeyRemapsSaved(u8, Result<StoredAssignments, String>),
    ActuationRead(u8, ActuationRead),
    PrimaryActuationSaved(Result<ActuationBackup, String>),
    ProfileRapidTriggerSaved(Result<RapidTriggerTable, String>),
    AdvancedActuationSaved(u8, Result<AdvancedActuationTable, String>),
    Lighting(Result<LightingStatus, String>),
    OnboardLighting(Result<StoredLighting, String>),
    LightingLayersSaved {
        result: Result<StoredLighting, String>,
        change: LightingSave,
    },
    LightingRecoveryLoaded {
        keyboard: KeyboardId,
        slot: u8,
        result: Result<LightingRecoveryList, String>,
    },
    ActuationBackupOpened(Result<ActuationBackup, String>),
    ActuationBackupExported(Result<(), ActuationBackupError>),
    ActuationVerified(Result<bool, String>),
    Monitor(MonitorEvent),
    Samples(Vec<KeyTravel>),
    KeySource(KeySource),
    Pressed(Vec<u16>),
    ConsumerActivity(ConsumerControl),
    GameMode(Option<bool>),
}

pub struct ActuationRead {
    pub primary: Result<ActuationBackup, String>,
    pub advanced: Result<AdvancedActuationTable, String>,
}

pub struct KeyboardCard {
    pub snapshot: DeviceSnapshot,
    pub bootloader: Option<String>,
    pub performance: Option<PerformanceStatus>,
    pub lighting: Option<LightingStatus>,
    pub active_slot: Option<u8>,
    pub slots: Option<Vec<ProfileSlot>>,
    pub flash_tap: Option<FlashTapStatus>,
    pub game_mode_settings: Option<GameModeSettings>,
    pub game_actuation_override: Option<bool>,
    pub lighting_source: Option<KeyboardLightingSource>,
    pub sensor_calibration: Option<Result<Vec<SensorCalibration>, String>>,
    pub usb_connection: Option<UsbConnection>,
    pub rapid_trigger: Option<(RapidTriggerSource, Result<RapidTriggerTable, String>)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum KeyboardLightingSource {
    Software,
    Profile(Option<u8>),
    GameMode {
        rgb: [u8; 3],
        brightness_tenths_percent: u16,
    },
    Unknown,
}

fn keyboard_lighting_source(
    mode: Option<LightingMode>,
    game_mode: Option<bool>,
    active_slot: Option<u8>,
    read_override: impl FnOnce() -> Option<GameLighting>,
) -> KeyboardLightingSource {
    match (mode, game_mode) {
        (Some(LightingMode::Software), _) => KeyboardLightingSource::Software,
        (Some(LightingMode::Hardware), Some(false)) => KeyboardLightingSource::Profile(active_slot),
        (Some(LightingMode::Hardware), Some(true)) => match read_override() {
            Some(GameLighting::Profile) => KeyboardLightingSource::Profile(active_slot),
            Some(GameLighting::Fixed {
                rgb,
                brightness_tenths_percent,
            }) => KeyboardLightingSource::GameMode {
                rgb,
                brightness_tenths_percent,
            },
            None => KeyboardLightingSource::Unknown,
        },
        _ => KeyboardLightingSource::Unknown,
    }
}

#[cfg(test)]
#[test]
fn lighting_source_uses_the_active_slot_and_checks_game_override_only_when_needed() {
    use KeyboardLightingSource::{GameMode, Profile, Software, Unknown};

    let active = Some(5);
    let never_read = || panic!("This source does not require the Game Mode lighting override");
    assert_eq!(
        keyboard_lighting_source(Some(LightingMode::Software), Some(true), active, never_read),
        Software,
    );
    assert_eq!(
        keyboard_lighting_source(
            Some(LightingMode::Hardware),
            Some(false),
            active,
            never_read
        ),
        Profile(active),
    );
    assert_eq!(
        keyboard_lighting_source(Some(LightingMode::Hardware), Some(true), active, || Some(
            GameLighting::Profile
        )),
        Profile(active),
    );
    let fixed = GameLighting::Fixed {
        rgb: [0x12, 0x69, 0xd4],
        brightness_tenths_percent: 725,
    };
    assert_eq!(
        keyboard_lighting_source(Some(LightingMode::Hardware), Some(true), active, || Some(
            fixed
        )),
        GameMode {
            rgb: [0x12, 0x69, 0xd4],
            brightness_tenths_percent: 725,
        },
    );
    assert_eq!(
        keyboard_lighting_source(Some(LightingMode::Hardware), Some(true), active, || None),
        Unknown,
    );
}

pub struct StreamDeckKeyboard {
    pub performance: Option<PerformanceStatus>,
    pub active_slot: Option<u8>,
    pub lighting: Option<LightingStatus>,
}

pub enum MonitorEvent {
    Active(DeviceSnapshot),
    Stopped,
    Unavailable(String),
}

pub enum KeySource {
    Waiting,
    Windows,
    Firmware,
    Unavailable(String),
}

struct KeyReaders {
    firmware: Option<DigitalKeys>,
    windows: Option<StandardKeys>,
    controls: Option<ConsumerControls>,
    firmware_active: bool,
}

impl KeyReaders {
    fn connect(identity: &Identity, key: &KeyboardId) -> (Self, KeySource) {
        let firmware = DigitalKeys::connect_for(identity, key);
        let windows = StandardKeys::connect_for(identity, key);
        let source = match (&firmware, &windows) {
            (_, Ok(_)) => KeySource::Windows,
            (Ok(_), Err(_)) => KeySource::Waiting,
            (Err(firmware), Err(windows)) => {
                KeySource::Unavailable(format!("{firmware}; {windows}"))
            }
        };
        (
            Self {
                firmware: firmware.ok(),
                windows: windows.ok(),
                controls: ConsumerControls::connect_for(identity, key).ok(),
                firmware_active: false,
            },
            source,
        )
    }

    fn sample(&mut self, notify: &impl Fn(Event)) {
        if let Some(reader) = &self.firmware {
            let result = reader.drain(|pressed| {
                if !self.firmware_active {
                    self.firmware_active = true;
                    notify(Event::KeySource(KeySource::Firmware));
                }
                notify(Event::Pressed(pressed));
            });
            if let Err(error) = result {
                self.firmware = None;
                if self.firmware_active || self.windows.is_none() {
                    self.firmware_active = false;
                    notify(Event::Pressed(Vec::new()));
                    notify(Event::KeySource(if self.windows.is_some() {
                        KeySource::Windows
                    } else {
                        KeySource::Unavailable(error.to_string())
                    }));
                }
            }
        }
        if let Some(reader) = &mut self.windows {
            reader.drain(|pressed| {
                if !self.firmware_active {
                    notify(Event::Pressed(pressed));
                }
            });
        }
        if let Some(reader) = &mut self.controls
            && reader
                .drain(|control| notify(Event::ConsumerActivity(control)))
                .is_err()
        {
            self.controls = None;
        }
    }
}

struct LiveMonitor {
    analog: Analog,
    keys: KeyReaders,
    prior: Vec<KeyTravel>,
    next_sample: Instant,
    next_game_mode: Option<Instant>,
    game_mode: Option<bool>,
}

impl LiveMonitor {
    fn connect(key: &KeyboardId, notify: &impl Fn(Event)) -> Result<Self, Error> {
        let mut device = Device::connect_for(key)?;
        let snapshot = read_snapshot(&mut device);
        let analog = device.analog()?;
        let (keys, source) = KeyReaders::connect(&snapshot.identity, key);
        let next_sample = Instant::now();
        let next_game_mode = (snapshot.identity.region == Region::Iso).then_some(next_sample);
        notify(Event::Monitor(MonitorEvent::Active(snapshot)));
        notify(Event::KeySource(source));
        Ok(Self {
            analog,
            keys,
            prior: Vec::new(),
            next_sample,
            next_game_mode,
            game_mode: None,
        })
    }

    fn sample(&mut self, notify: &impl Fn(Event)) -> Result<(), Error> {
        let now = Instant::now();
        self.next_sample = now + Duration::from_millis(34);
        let items = self.analog.sample()?;
        if items.len() != self.prior.len()
            || items
                .iter()
                .zip(&self.prior)
                .any(|(a, b)| a.tenths_mm != b.tenths_mm)
        {
            self.prior.clone_from(&items);
            notify(Event::Samples(items));
        }
        self.keys.sample(notify);
        if self.next_game_mode.is_some_and(|deadline| now >= deadline) {
            match self.analog.game_mode() {
                Ok(mode) => {
                    self.next_game_mode = Some(now + Duration::from_millis(200));
                    if self.game_mode != mode {
                        self.game_mode = mode;
                        notify(Event::GameMode(mode));
                    }
                }
                Err(_) => {
                    self.next_game_mode = None;
                    notify(Event::GameMode(None));
                }
            }
        }
        Ok(())
    }
}

pub struct Worker {
    pub events: Receiver<Event>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context, paired: Option<KeyboardId>) -> Self {
        let (commands, requests) = mpsc::channel();
        let (responses, events) = mpsc::channel();
        let thread = thread::spawn(move || run(&ctx, &requests, &responses, paired));
        Self {
            events,
            commands,
            thread: Some(thread),
        }
    }

    pub fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }

    pub(crate) fn command_sender(&self) -> Sender<Command> {
        self.commands.clone()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.send(Command::Exit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_control<T>(
    monitor: Option<&mut LiveMonitor>,
    paired: Option<&KeyboardId>,
    read: impl FnOnce(&mut Device) -> Result<T, Error>,
) -> Result<T, Error> {
    let key = paired.ok_or(Error::KeyboardUnpaired)?;
    match monitor {
        Some(monitor) => read(monitor.analog.device_mut()?),
        None => read(&mut Device::connect_for(key)?),
    }
}

fn read_snapshot(device: &mut Device) -> DeviceSnapshot {
    DeviceSnapshot {
        identity: device.identity().clone(),
        polling_hz: device.polling_rate().ok(),
    }
}

pub(crate) fn unique_control_path<'a>(
    interfaces: &'a [InterfaceReport],
    key: &KeyboardId,
) -> Option<&'a str> {
    let mut matching = interfaces
        .iter()
        .filter(|item| item.control && key.matches(&item.interface));
    let candidate = matching.next()?;
    matching
        .next()
        .is_none()
        .then_some(candidate.interface.path.as_str())
}

fn read_actuation(
    monitor: Option<&mut LiveMonitor>,
    paired: Option<&KeyboardId>,
    slot: u8,
) -> Result<(Identity, ActuationTable), String> {
    read_control(monitor, paired, |device| {
        let identity = device.identity().clone();
        Ok((identity, device.actuation_table(slot)?))
    })
    .map_err(|error| error.to_string())
}

fn run(
    ctx: &egui::Context,
    commands: &Receiver<Command>,
    events: &Sender<Event>,
    mut paired: Option<KeyboardId>,
) {
    let notify = |event| {
        if events.send(event).is_ok() {
            ctx.request_repaint();
        }
    };
    let mut signature = None;
    let mut last_peripherals = None;
    let mut peripheral_error = None;
    let mut prior_pairing = None;
    let mut last_control_path = None;
    let mut missing_control_once = false;
    let mut scan = |force, paired: Option<&KeyboardId>| {
        if prior_pairing.as_ref() != paired {
            prior_pairing = paired.cloned();
            last_control_path = None;
            missing_control_once = false;
        }
        let result = corsair_devices::interfaces().map_err(|error| error.to_string());
        let control_path = match &result {
            Ok(items) => paired.and_then(|key| unique_control_path(items, key).map(str::to_owned)),
            Err(_) => last_control_path.clone(),
        };
        let first_miss =
            control_path.is_none() && last_control_path.is_some() && !missing_control_once;
        if first_miss {
            missing_control_once = true;
        } else {
            if result.is_ok() {
                last_control_path = control_path;
                missing_control_once = false;
            }
            let ids = result.as_ref().ok().map(|items| {
                items
                    .iter()
                    .map(|item| KeyboardId::from_interface(&item.interface))
                    .collect::<Vec<_>>()
            });
            // Typed IDs distinguish serial changes while debug output keeps serials redacted.
            let next = (format!("{result:?}"), ids);
            if force || signature.as_ref() != Some(&next) {
                signature = Some(next);
                notify(Event::Usb(result));
            }
        }
        match peripherals::discover() {
            Ok(mut inventory) => {
                if let Some(previous) = &last_peripherals {
                    inventory.retain_connections_from(previous);
                }
                let recovered = peripheral_error.take().is_some();
                if force || recovered || last_peripherals.as_ref() != Some(&inventory) {
                    notify(Event::Peripherals(Ok(inventory.clone())));
                }
                last_peripherals = Some(inventory);
            }
            Err(error) => {
                if force || peripheral_error.as_ref() != Some(&error) {
                    peripheral_error = Some(error.clone());
                    notify(Event::Peripherals(Err(error)));
                }
            }
        }
        last_control_path.clone()
    };
    let mut monitor_requested = false;
    let mut monitor: Option<LiveMonitor> = None;
    let mut monitor_error = None;
    let mut identified_path = None;
    let mut identity_error = None;
    let mut next_scan = Instant::now();
    loop {
        let deadline = monitor.as_ref().map_or(next_scan, |live| live.next_sample);
        match commands.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Command::Exit) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Command::Scan) => {
                scan(true, paired.as_ref());
                next_scan = Instant::now() + USB_SCAN_INTERVAL;
                notify(Event::ScanFinished);
            }
            Ok(Command::RefreshKeyboardCard {
                include_profiles,
                include_game_mode,
                include_actuation_override,
                include_lighting_source,
                include_diagnostics,
                rapid_trigger,
            }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    let performance = device.performance_status().ok();
                    let snapshot = match &performance {
                        Some(performance) => DeviceSnapshot {
                            identity: device.identity().clone(),
                            polling_hz: Some(performance.polling_hz),
                        },
                        None => read_snapshot(device),
                    };
                    let lighting = device.lighting_status().ok();
                    let active_slot = device.active_profile_slot().ok();
                    let lighting_source = include_lighting_source.then(|| {
                        keyboard_lighting_source(
                            lighting.map(|status| status.mode),
                            performance.map(|status| status.game_mode),
                            active_slot,
                            || device.game_lighting().ok(),
                        )
                    });
                    Ok(KeyboardCard {
                        snapshot,
                        performance,
                        lighting,
                        active_slot,
                        slots: if include_profiles {
                            device.profile_slots().ok()
                        } else {
                            None
                        },
                        flash_tap: device.flash_tap_status().ok(),
                        rapid_trigger: rapid_trigger.map(|source| {
                            (
                                source,
                                device
                                    .rapid_trigger_table(source)
                                    .map_err(|error| error.to_string()),
                            )
                        }),
                        bootloader: device
                            .bootloader_version()
                            .ok()
                            .map(|version| version.to_string()),
                        game_mode_settings: if include_game_mode {
                            device.game_mode_settings().ok()
                        } else {
                            None
                        },
                        game_actuation_override: if include_actuation_override {
                            device.game_actuation_override().ok()
                        } else {
                            None
                        },
                        lighting_source,
                        sensor_calibration: include_diagnostics.then(|| {
                            device
                                .sensor_calibration()
                                .map_err(|error| error.to_string())
                        }),
                        usb_connection: None,
                    })
                })
                .map(|mut card| {
                    if include_diagnostics {
                        // HID capability inspection can run after the exclusive control handle closes.
                        card.usb_connection = paired.as_ref().and_then(|key| {
                            let interfaces = corsair_devices::interfaces().ok()?;
                            let path = unique_control_path(&interfaces, key)?;
                            let identity = &card.snapshot.identity;
                            corsair_hid::usb::connection(path, identity.vid, identity.pid)
                        });
                    }
                    card
                })
                .map_err(|error| error.to_string());
                notify(Event::KeyboardCard(result));
            }
            Ok(Command::SetPairing(selection)) => {
                let result = (|| {
                    if let Some(key) = &selection {
                        let interfaces =
                            corsair_devices::interfaces().map_err(|error| error.to_string())?;
                        if unique_control_path(&interfaces, key).is_none() {
                            return Err(Error::PairedKeyboardUnavailable.to_string());
                        }
                    }
                    crate::pairing::save(selection.as_ref()).map_err(|error| error.to_string())
                })();
                if result.is_ok() {
                    monitor = None;
                    monitor_error = None;
                    paired = selection;
                    identified_path = None;
                    identity_error = None;
                    next_scan = Instant::now();
                }
                notify(Event::Pairing(result.map(|()| paired.clone())));
            }
            Ok(Command::RegisterPeripheral(connection)) => {
                let kind = connection.transport.kind();
                let result = peripherals::register(connection);
                notify(Event::PeripheralRegistration(kind, result));
                next_scan = Instant::now();
            }
            Ok(Command::ForgetPeripheral(kind)) => {
                let result = peripherals::forget(kind);
                notify(Event::PeripheralRegistration(kind, result));
                next_scan = Instant::now();
            }
            Ok(Command::ReadPeripheral {
                kind,
                include_details,
                settings,
            }) => {
                let notify_settings = |scope| {
                    notify(Event::PeripheralSettings(
                        scope,
                        peripherals::read_editable_settings(scope),
                    ));
                };
                if let Some(scope @ SettingsScope::Headset(_)) = settings {
                    notify_settings(scope);
                }
                let result = peripherals::read(kind, include_details);
                if let Some(scope @ (SettingsScope::Mouse(_) | SettingsScope::MouseButtons(_))) =
                    settings
                {
                    notify_settings(scope);
                }
                notify(Event::PeripheralReadings(kind, result));
            }
            Ok(Command::ApplyPeripheralEdit(device, edit)) => {
                let result = peripherals::apply_edit(&device, edit);
                notify(Event::PeripheralEdited(device, result));
            }
            Ok(Command::ReadMouseMacroStorage(device)) => {
                let result = peripherals::read_mouse_macro_storage(&device);
                notify(Event::MouseMacroStorage(device, result));
            }
            Ok(Command::ReadStreamDeckKeyboard { keyboard, reply }) => {
                if paired.as_ref() == Some(&keyboard)
                    && let Ok(reading) = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                        Ok(StreamDeckKeyboard {
                            performance: device.performance_status().ok(),
                            active_slot: device.active_profile_slot().ok(),
                            lighting: device.lighting_status().ok(),
                        })
                    })
                {
                    let _ = reply.send(reading);
                }
            }
            Ok(Command::SelectKeyboardProfile {
                keyboard,
                expected,
                target,
            }) => {
                let result = if paired.as_ref() == Some(&keyboard) {
                    read_control(monitor.as_mut(), Some(&keyboard), |device| {
                        device.select_profile_slot(expected, target)
                    })
                    .map_err(|error| error.to_string())
                } else {
                    Err("The registered keyboard changed before selecting the profile".into())
                };
                notify(Event::KeyboardProfileSelected(keyboard, result));
            }
            Ok(Command::SelectMouseProfile {
                device,
                expected,
                target,
            }) => {
                let result = peripherals::select_mouse_profile(&device, expected, target);
                notify(Event::MouseProfileSelected(device, result));
            }
            Ok(Command::ReadPerformance) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    let identity = device.identity().clone();
                    Ok((identity, device.performance_status()?))
                });
                notify(Event::Performance {
                    changed: false,
                    result,
                });
            }
            Ok(Command::ChangePerformance { expected, change }) => {
                let result = paired
                    .as_ref()
                    .ok_or(Error::KeyboardUnpaired)
                    .and_then(|key| Device::change_performance(key, expected, change));
                let path = scan(true, paired.as_ref());
                identified_path = if result.is_ok() { path } else { None };
                next_scan = Instant::now() + USB_SCAN_INTERVAL;
                notify(Event::Performance {
                    changed: true,
                    result,
                });
            }
            Ok(Command::ReadProfileSettings(slot)) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.stored_profile_settings(slot)
                })
                .map_err(|error| error.to_string());
                notify(Event::ProfileSettings(slot, result));
            }
            Ok(Command::SaveProfileSettings { expected, proposed }) => {
                let slot = expected.profile.slot;
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_stored_profile_settings(&expected, &proposed)
                })
                .map_err(|error| error.to_string());
                notify(Event::ProfileSettingsSaved(slot, result));
            }
            Ok(Command::RenameProfile { expected, name }) => {
                let slot = expected.profile.slot;
                let result = (|| {
                    let keyboard = paired
                        .as_ref()
                        .ok_or("Register the keyboard before renaming a profile")?;
                    let backup = keyboard_backup_path("keyboard-profile-name-backups", slot)?;
                    drop(monitor.take());
                    Device::rename_stored_profile(keyboard, &expected, &name, &backup)
                        .map_err(|error| error.to_string())
                })();
                notify(Event::ProfileRenamed(slot, result));
            }
            Ok(Command::ReadStoredFlashTap(slot)) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.stored_flash_tap(slot)
                })
                .map_err(|error| error.to_string());
                notify(Event::StoredFlashTapRead(slot, result));
            }
            Ok(Command::SaveStoredFlashTap {
                expected,
                proposed,
                color,
            }) => {
                let slot = expected.profile.slot;
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_stored_flash_tap(&expected, proposed, color)
                })
                .map_err(|error| error.to_string());
                notify(Event::StoredFlashTapSaved(slot, result));
            }
            Ok(Command::SaveGameModeOverrides { expected, proposed }) => {
                let result = paired
                    .as_ref()
                    .ok_or(Error::NoDevice)
                    .and_then(|keyboard| {
                        Device::save_game_mode_overrides(keyboard, expected, proposed)
                    })
                    .map_err(|error| error.to_string());
                notify(Event::GameModeSettingsSaved(result));
            }
            Ok(Command::SaveGameModeActuation { expected, proposed }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_game_mode_actuation(expected, proposed)
                })
                .map_err(|error| error.to_string());
                notify(Event::GameModeActuationSaved(result));
            }
            Ok(Command::ReadAssignments(slot)) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.stored_assignments(slot)
                })
                .map_err(|error| error.to_string());
                notify(Event::Assignments(slot, result));
            }
            Ok(Command::SaveKeyRemaps { expected, changes }) => {
                let slot = expected.profile.slot;
                let result = (|| {
                    let keyboard = paired
                        .as_ref()
                        .ok_or("Register the keyboard before saving assignments")?;
                    let file = keyboard_backup_path("keyboard-assignment-backups", slot)?;
                    Device::set_stored_remaps(keyboard, &expected, &changes, &file)
                        .map_err(|error| error.to_string())
                })();
                notify(Event::KeyRemapsSaved(slot, result));
            }
            Ok(Command::ReadActuation(slot)) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    let advanced = device.advanced_actuation(slot);
                    let primary = match &advanced {
                        Ok(table) => table.primary_table(),
                        Err(_) => device.actuation_table(slot),
                    };
                    let primary = primary
                        .map_err(|error| error.to_string())
                        .and_then(|table| {
                            ActuationBackup::new(device.identity().clone(), table)
                                .map_err(|error| error.to_string())
                        });
                    Ok(ActuationRead {
                        primary,
                        advanced: advanced.map_err(|error| error.to_string()),
                    })
                })
                .unwrap_or_else(|error| ActuationRead {
                    primary: Err(error.to_string()),
                    advanced: Err(error.to_string()),
                });
                notify(Event::ActuationRead(slot, result));
            }
            Ok(Command::SetPrimaryActuation { expected, proposed }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    let identity = device.identity().clone();
                    let table = device.set_primary_actuation(&expected, &proposed)?;
                    Ok((identity, table))
                })
                .map_err(|error| error.to_string())
                .and_then(|(identity, table)| {
                    ActuationBackup::new(identity, table).map_err(|error| error.to_string())
                });
                notify(Event::PrimaryActuationSaved(result));
            }
            Ok(Command::SaveProfileRapidTrigger { expected, proposed }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_profile_rapid_trigger_keys(&expected, &proposed)
                })
                .map_err(|error| error.to_string());
                notify(Event::ProfileRapidTriggerSaved(result));
            }
            Ok(Command::SaveAdvancedActuation { expected, changes }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_advanced_actuation_keys(&expected, &changes)
                })
                .map_err(|error| error.to_string());
                notify(Event::AdvancedActuationSaved(expected.profile.slot, result));
            }
            Ok(Command::ReadLighting) => {
                let result =
                    read_control(monitor.as_mut(), paired.as_ref(), Device::lighting_status)
                        .map_err(|error| error.to_string());
                notify(Event::Lighting(result));
            }
            Ok(Command::SetBrightness {
                expected,
                brightness,
            }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_hardware_brightness(expected, brightness)
                })
                .map_err(|error| error.to_string());
                notify(Event::Lighting(result));
            }
            Ok(Command::ReadOnboardLighting(slot)) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.stored_lighting(slot)
                })
                .map_err(|error| error.to_string());
                notify(Event::OnboardLighting(result));
            }
            Ok(Command::SaveOnboardColor { expected, rgb }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_stored_base_color(&expected, rgb)
                })
                .map_err(|error| error.to_string());
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Edit,
                });
            }
            Ok(Command::SaveStaticLighting { expected, proposed }) => {
                let result = read_control(monitor.as_mut(), paired.as_ref(), |device| {
                    device.set_static_lighting(&expected, &proposed)
                })
                .map_err(|error| error.to_string());
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Edit,
                });
            }
            Ok(Command::SaveAnimatedLighting {
                expected,
                index,
                proposed,
            }) => {
                let result = (|| {
                    let keyboard = paired
                        .as_ref()
                        .ok_or("Register the keyboard before saving its lighting")?;
                    let backup = keyboard_backup_path(LIGHTING_BACKUP_DIR, expected.profile.slot)?;
                    drop(monitor.take());
                    Device::save_animated_lighting(keyboard, &expected, index, &proposed, &backup)
                        .map_err(|error| error.to_string())
                })();
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Edit,
                });
            }
            Ok(Command::CreateStaticLighting { expected, proposed }) => {
                let result = create_keyboard_lighting(paired.as_ref(), &expected, &proposed);
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Edit,
                });
            }
            Ok(Command::ReplaceLightingPreset { expected, preset }) => {
                let result = (|| {
                    let keyboard = paired
                        .as_ref()
                        .ok_or("Register the keyboard before saving its lighting")?;
                    let backup = keyboard_backup_path(LIGHTING_BACKUP_DIR, expected.profile.slot)?;
                    drop(monitor.take());
                    Device::replace_lighting_preset(keyboard, &expected, &preset, &backup)
                        .map_err(|error| error.to_string())
                })();
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Replace,
                });
            }
            Ok(Command::ListLightingRecovery { keyboard, expected }) => {
                let result = if paired.as_ref() == Some(&keyboard) {
                    list_lighting_recovery(&keyboard, &expected)
                } else {
                    Err("The registered keyboard changed".into())
                };
                notify(Event::LightingRecoveryLoaded {
                    keyboard,
                    slot: expected.profile.slot,
                    result,
                });
            }
            Ok(Command::RestoreLighting { expected, backup }) => {
                let result = (|| {
                    let keyboard = paired
                        .as_ref()
                        .ok_or("Register the keyboard before restoring its lighting")?;
                    let displaced =
                        keyboard_backup_path(LIGHTING_BACKUP_DIR, expected.profile.slot)?;
                    drop(monitor.take());
                    Device::restore_lighting(keyboard, &expected, &backup, &displaced)
                        .map_err(|error| error.to_string())
                })();
                notify(Event::LightingLayersSaved {
                    result,
                    change: LightingSave::Restore,
                });
            }
            Ok(Command::OpenActuationBackup(path)) => {
                let result = ActuationBackup::load(&path).map_err(|error| error.to_string());
                notify(Event::ActuationBackupOpened(result));
            }
            Ok(Command::ExportActuationBackup(path, backup)) => {
                notify(Event::ActuationBackupExported(backup.export(&path)));
            }
            Ok(Command::VerifyActuation(backup)) => {
                let result = read_actuation(
                    monitor.as_mut(),
                    paired.as_ref(),
                    backup.table().profile.slot,
                )
                .and_then(|(identity, table)| {
                    backup
                        .verify(&identity, &table)
                        .map_err(|error| error.to_string())
                });
                notify(Event::ActuationVerified(result));
            }
            Ok(Command::SetMonitoring(requested)) => {
                if requested != monitor_requested {
                    monitor_requested = requested;
                    next_scan = Instant::now();
                    if !requested {
                        monitor = None;
                        monitor_error = None;
                        notify(Event::Monitor(MonitorEvent::Stopped));
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(live) = &mut monitor {
                    if let Err(error) = live.sample(&notify) {
                        monitor = None;
                        let error = error.to_string();
                        monitor_error = Some(error.clone());
                        notify(Event::Monitor(MonitorEvent::Unavailable(error)));
                        scan(false, paired.as_ref());
                        identified_path = None;
                        next_scan = Instant::now() + USB_SCAN_INTERVAL;
                    }
                } else {
                    let path = scan(false, paired.as_ref());
                    next_scan = Instant::now() + USB_SCAN_INTERVAL;
                    if let (Some(key), Some(path)) = (paired.as_ref(), path) {
                        if monitor_requested {
                            match LiveMonitor::connect(key, &notify) {
                                Ok(live) => {
                                    monitor = Some(live);
                                    monitor_error = None;
                                    identity_error = None;
                                    identified_path = Some(path);
                                }
                                Err(error) => {
                                    let error = error.to_string();
                                    if monitor_error.as_ref() != Some(&error) {
                                        monitor_error = Some(error.clone());
                                        notify(Event::Monitor(MonitorEvent::Unavailable(error)));
                                    }
                                }
                            }
                        } else if identified_path.as_ref() != Some(&path) {
                            match Device::connect_for(key) {
                                Ok(mut device) => {
                                    identified_path = Some(path);
                                    identity_error = None;
                                    notify(Event::Snapshot(Ok(read_snapshot(&mut device))));
                                }
                                Err(error) => {
                                    let error = error.to_string();
                                    if identity_error.as_ref() != Some(&error) {
                                        identity_error = Some(error.clone());
                                        notify(Event::Snapshot(Err(error)));
                                    }
                                }
                            }
                        }
                    } else {
                        identified_path = None;
                        identity_error = None;
                    }
                }
            }
        }
    }
}

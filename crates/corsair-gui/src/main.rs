#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod advanced_actuation_editor;
mod animated_lighting_editor;
mod appearance;
mod assignments;
mod astro_editor_controls;
mod astro_eq_presets;
mod astro_eq_response;
mod astro_windows_audio;
mod background_reads;
mod color_control;
mod draft_navigation;
mod draft_review;
mod file_dialog;
mod flash_tap;
mod game_mode_editor;
mod home;
mod key_shortcuts;
mod keyboard;
mod language;
mod lighting_preset_editor;
mod lighting_recovery_editor;
mod mouse_profile_editor;
mod mouse_profile_recovery;
mod navigation;
mod performance_ui;
mod peripheral_editor;
mod peripherals;
mod primary_actuation_editor;
mod profile_lighting;
mod profile_settings;
mod rapid_trigger;
mod settings_search;
mod specifications;
mod stream_deck;
mod ui_preferences;
mod worker;

use appearance::Appearance;
use corsair_devices::KeyboardId;
use corsair_devices::{
    APP_VERSION, ActuationTable, AdvancedActuationTable, ConsumerControl, FlashTapStatus,
    GameModeSettings, InterfaceReport, KeyTravel, LightingMode, LightingStatus, PerformanceStatus,
    ProfileSlot, RapidTriggerTable, Region, SensorCalibration, StoredAssignments, StoredLighting,
    StoredProfileSettings, iso_actuation_usage,
};
use corsair_hid::usb::UsbConnection;
use corsair_profiles::keyboard_registration as pairing;
use corsair_profiles::{ActuationBackup, DeviceSnapshot, Layout, WorkspaceProfile};
use draft_navigation::DraftDialog;
use eframe::egui::{self, Align, Color32, Frame, Layout as UiLayout, RichText};
use file_dialog::FileAction;
use home::{DeviceImages, HomeDevice};
use language::Language;
use peripherals::{
    AstroSection, Connection, DeviceKind, Inventory, MouseProfileMemory, MouseProfiles, Reading,
    SettingsScope,
};
use primary_actuation_editor::PrimaryActuationEditor;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use worker::{Command, Event, KeySource, LightingSave, MonitorEvent, Worker};

const PRESS_HIGHLIGHT: Duration = Duration::from_millis(140);
const CONTROL_HIGHLIGHT: Duration = Duration::from_millis(360);
const GAME_TRANSITION_HIGHLIGHT: Duration = Duration::from_millis(700);
const DEVICE_REFRESH_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Page {
    Home,
    Actuation,
    Rapid,
    FlashTap,
    Rgb,
    Performance,
    Mapping,
    Profiles,
    Diagnostics,
    MousePerformance,
    MouseButtons,
    MouseDeviceSettings,
    MouseProfiles,
    HeadsetAudio(AstroSection),
}

impl Page {
    fn uses_keyboard_edit_profile(self) -> bool {
        matches!(
            self,
            Self::Actuation
                | Self::Rapid
                | Self::FlashTap
                | Self::Rgb
                | Self::Mapping
                | Self::Profiles
        )
    }

    const KEYBOARD: [Self; 9] = [
        Self::Home,
        Self::Actuation,
        Self::Rapid,
        Self::FlashTap,
        Self::Rgb,
        Self::Performance,
        Self::Mapping,
        Self::Profiles,
        Self::Diagnostics,
    ];
    const HEADSET: [Self; 7] = [
        Self::Home,
        Self::HeadsetAudio(AstroSection::Listening),
        Self::HeadsetAudio(AstroSection::Microphone),
        Self::HeadsetAudio(AstroSection::Equalizer),
        Self::HeadsetAudio(AstroSection::StreamPort),
        Self::HeadsetAudio(AstroSection::Base),
        Self::HeadsetAudio(AstroSection::WindowsAudio),
    ];

    fn for_device(device: HomeDevice) -> &'static [Self] {
        match device {
            HomeDevice::Keyboard => &Self::KEYBOARD,
            HomeDevice::Mouse => &[
                Self::Home,
                Self::MousePerformance,
                Self::MouseButtons,
                Self::MouseDeviceSettings,
                Self::MouseProfiles,
            ],
            HomeDevice::Headset => &Self::HEADSET,
        }
    }

    fn name(self, lang: Language) -> &'static str {
        match self {
            Self::Home => lang.text("Devices", "Dispositivos"),
            Self::Actuation => lang.text("Actuation", "Actuación"),
            Self::Rapid => "Rapid Trigger",
            Self::FlashTap => "FlashTap",
            Self::Rgb => lang.text("RGB Lighting", "Iluminación RGB"),
            Self::Performance | Self::MousePerformance => lang.text("Performance", "Rendimiento"),
            Self::Mapping => lang.text("Key Mapping", "Asignaciones"),
            Self::MouseButtons => lang.text("Buttons", "Botones"),
            Self::MouseDeviceSettings => lang.text("Mouse settings", "Ajustes del ratón"),
            Self::Profiles | Self::MouseProfiles => lang.text("Profiles", "Perfiles"),
            Self::Diagnostics => lang.text("Diagnostics", "Diagnóstico"),
            Self::HeadsetAudio(section) => section.name(lang),
        }
    }

    fn is_headset_audio(self) -> bool {
        matches!(self, Self::HeadsetAudio(_))
    }

    fn settings_scope(self) -> Option<SettingsScope> {
        match self {
            Self::MousePerformance | Self::MouseDeviceSettings | Self::MouseProfiles => {
                Some(SettingsScope::Mouse(None))
            }
            Self::MouseButtons => Some(SettingsScope::MouseButtons(None)),
            Self::HeadsetAudio(section) => Some(SettingsScope::Headset(section)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActuationSource {
    Device,
    File,
}

struct ActuationView {
    backup: ActuationBackup,
    source: ActuationSource,
}

#[derive(Default)]
struct ActuationSources {
    device: Option<ActuationView>,
    file: Option<ActuationView>,
    preview_file: bool,
}

impl ActuationSources {
    fn current(&self, slot: Option<u8>) -> Option<&ActuationView> {
        if self.preview_file {
            self.file.as_ref()
        } else {
            self.device
                .as_ref()
                .filter(|view| Some(view.backup.table().profile.slot) == slot)
        }
    }

    fn install(&mut self, backup: ActuationBackup, source: ActuationSource) {
        let view = Some(ActuationView { backup, source });
        match source {
            ActuationSource::Device => self.device = view,
            ActuationSource::File => {
                self.file = view;
                self.preview_file = true;
            }
        }
    }
}

struct App {
    _stream_deck: stream_deck::StreamDeckBridge,
    page: Page,
    settings_search: settings_search::SettingsSearch,
    draft_dialog: DraftDialog,
    settings_anchor: Option<settings_search::SettingsAnchor>,
    language: Language,
    profile: WorkspaceProfile,
    saved: WorkspaceProfile,
    file_action: Option<FileAction>,
    workspace_file_notice: Option<String>,
    snapshot: Option<DeviceSnapshot>,
    keyboard_bootloader: Option<String>,
    paired: Option<KeyboardId>,
    pairing_choice: Option<KeyboardId>,
    pairing_pending: bool,
    device_error: Option<String>,
    home_device: HomeDevice,
    home_images: DeviceImages,
    add_device_open: bool,
    device_scan_pending: bool,
    worker: Worker,
    interfaces: Vec<InterfaceReport>,
    peripherals: Inventory,
    peripheral_connections_known: bool,
    peripheral_choice: Option<Connection>,
    peripheral_pending: Option<DeviceKind>,
    peripheral_editors: peripheral_editor::PeripheralEditors,
    peripheral_readings: BTreeMap<DeviceKind, Vec<Reading>>,
    peripheral_details: BTreeMap<DeviceKind, Vec<Reading>>,
    headset_details_open: bool,
    mouse_profiles: Option<MouseProfiles>,
    mouse_profile_activation: Option<u16>,
    mouse_profile_error: Option<String>,
    mouse_edit_sector: Option<u16>,
    mouse_profile_memory: Option<MouseProfileMemory>,
    mouse_profile_memory_confirmed: bool,
    mouse_macro_storage: Option<Result<Option<usize>, String>>,
    mouse_macro_storage_pending: bool,
    peripheral_errors: BTreeMap<DeviceKind, String>,
    peripheral_scan_error: Option<String>,
    scan_error: Option<String>,
    notice: Option<String>,
    read_pending: bool,
    memory_pending: bool,
    slots: Vec<ProfileSlot>,
    stored_profile_settings: Option<StoredProfileSettings>,
    profile_settings_editor: profile_settings::ProfileSettingsEditor,
    assignment_editor: assignments::AssignmentEditor,
    stored_assignments: Option<StoredAssignments>,
    keyboard_active_slot: Option<u8>,
    keyboard_last_active_slot: Option<u8>,
    keyboard_profile_activation: Option<u8>,
    keyboard_edit_slot: Option<u8>,
    next_device_read: Option<Instant>,
    card_refresh_pending: bool,
    editor_read_pending: Option<SettingsScope>,
    actuation_sources: ActuationSources,
    advanced_actuation: Option<AdvancedActuationTable>,
    next_actuation_read: Option<(u8, Instant)>,
    primary_actuation_error: Option<(u8, String)>,
    advanced_actuation_error: Option<(u8, String)>,
    advanced_actuation_editor: advanced_actuation_editor::AdvancedActuationEditor,
    actuation_previews: BTreeMap<u8, PrimaryActuationEditor>,
    actuation_backup_preview: PrimaryActuationEditor,
    primary_actuation_write: Option<(KeyboardId, u8)>,
    actuation_file_notice: Option<String>,
    actuation_multi_select: bool,
    lighting: Option<LightingStatus>,
    lighting_brightness: Option<peripheral_editor::Draft<u16>>,
    performance: Option<PerformanceStatus>,
    flash_tap: Option<FlashTapStatus>,
    flash_tap_editor: flash_tap::FlashTapEditor,
    game_mode_settings: Option<GameModeSettings>,
    game_actuation_override: Option<bool>,
    keyboard_lighting_source: Option<worker::KeyboardLightingSource>,
    game_mode_drafts: game_mode_editor::GameModeDrafts,
    sensor_calibration: Option<Result<Vec<SensorCalibration>, String>>,
    usb_connection: Option<UsbConnection>,
    rapid_trigger_live: bool,
    rapid_trigger_table: Option<RapidTriggerTable>,
    rapid_trigger_editors: BTreeMap<u8, rapid_trigger::RapidTriggerEditor>,
    rapid_trigger_error: Option<String>,
    rapid_trigger_write: Option<(KeyboardId, u8)>,
    rapid_trigger_feedback: Option<(u8, Result<(), String>)>,
    performance_drafts: performance_ui::PerformanceDrafts,
    onboard_lighting: Option<StoredLighting>,
    lighting_editors: BTreeMap<u8, profile_lighting::LightingEditors>,
    lighting_recovery_editor: lighting_recovery_editor::LightingRecoveryEditor,
    pending_lighting_write: Option<(KeyboardId, StoredLighting)>,
    lighting_write_feedback: Option<(u8, Result<String, String>)>,
    next_rgb_read: Option<Instant>,
    rgb_brush: [u8; 3],
    rgb_selection: BTreeSet<u16>,
    monitor_active: bool,
    monitor_error: Option<String>,
    follow_device_layout: bool,
    samples: BTreeMap<u16, KeyTravel>,
    pressed: BTreeSet<u16>,
    press_highlights: BTreeMap<u16, Instant>,
    control_highlights: BTreeMap<ConsumerControl, Instant>,
    game_mode: Option<bool>,
    game_transition: Option<Instant>,
    key_source: Option<KeySource>,
    appearance: Appearance,
    appearance_dirty: bool,
    dark: bool,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let language = Language::load();
        let appearance = Appearance::load();
        let appearance_error = appearance.as_ref().err().map(|error| {
            let message = language.text(
                "Could not read the appearance preferences",
                "No se pudieron leer las preferencias de apariencia",
            );
            format!("{message} · {error}")
        });
        let appearance = appearance.unwrap_or_default();
        appearance.apply(ctx);
        let mut profile = WorkspaceProfile::default();
        profile.name = language.text("My profile", "Mi perfil").into();
        let (paired, pairing_error) = match pairing::load() {
            Ok(key) => (key, None),
            Err(error) => (None, Some(error.to_string())),
        };
        let (peripherals, peripheral_scan_error) = match peripherals::registered_inventory() {
            Ok(inventory) => (inventory, None),
            Err(error) => (Inventory::default(), Some(error)),
        };
        let home_device = HomeDevice::preferred()
            .registered_selection(|device| match device.kind() {
                Some(kind) => peripherals.registered(kind).is_some(),
                None => paired.is_some(),
            })
            .unwrap_or_default();
        let page = Page::Home;
        let worker = Worker::spawn(ctx.clone(), paired.clone());
        Self {
            _stream_deck: stream_deck::StreamDeckBridge::spawn(worker.command_sender()),
            page,
            settings_search: settings_search::SettingsSearch::default(),
            draft_dialog: DraftDialog::default(),
            settings_anchor: None,
            language,
            saved: profile.clone(),
            profile,
            file_action: None,
            workspace_file_notice: None,
            snapshot: None,
            keyboard_bootloader: None,
            worker,
            paired,
            pairing_choice: None,
            pairing_pending: false,
            device_error: None,
            home_device,
            home_images: DeviceImages::load(ctx),
            add_device_open: false,
            device_scan_pending: false,
            interfaces: Vec::new(),
            peripherals,
            peripheral_connections_known: false,
            peripheral_choice: None,
            peripheral_pending: None,
            peripheral_editors: peripheral_editor::PeripheralEditors::default(),
            peripheral_readings: BTreeMap::new(),
            peripheral_details: BTreeMap::new(),
            headset_details_open: false,
            mouse_profiles: None,
            mouse_profile_activation: None,
            mouse_profile_error: None,
            mouse_edit_sector: None,
            mouse_profile_memory: None,
            mouse_profile_memory_confirmed: false,
            mouse_macro_storage: None,
            mouse_macro_storage_pending: false,
            peripheral_errors: BTreeMap::new(),
            peripheral_scan_error,
            scan_error: None,
            notice: pairing_error.or(appearance_error),
            read_pending: false,
            memory_pending: false,
            slots: Vec::new(),
            stored_profile_settings: None,
            profile_settings_editor: profile_settings::ProfileSettingsEditor::default(),
            assignment_editor: assignments::AssignmentEditor::default(),
            stored_assignments: None,
            keyboard_active_slot: None,
            keyboard_last_active_slot: None,
            keyboard_profile_activation: None,
            keyboard_edit_slot: None,
            next_device_read: None,
            card_refresh_pending: false,
            editor_read_pending: None,
            actuation_sources: ActuationSources::default(),
            advanced_actuation: None,
            next_actuation_read: None,
            primary_actuation_error: None,
            advanced_actuation_error: None,
            advanced_actuation_editor: advanced_actuation_editor::AdvancedActuationEditor::default(
            ),
            actuation_previews: BTreeMap::new(),
            actuation_backup_preview: PrimaryActuationEditor::default(),
            primary_actuation_write: None,
            actuation_file_notice: None,
            actuation_multi_select: false,
            lighting: None,
            lighting_brightness: None,
            performance: None,
            flash_tap: None,
            flash_tap_editor: flash_tap::FlashTapEditor::default(),
            game_mode_settings: None,
            game_actuation_override: None,
            keyboard_lighting_source: None,
            game_mode_drafts: game_mode_editor::GameModeDrafts::default(),
            sensor_calibration: None,
            usb_connection: None,
            rapid_trigger_live: false,
            rapid_trigger_table: None,
            rapid_trigger_editors: BTreeMap::new(),
            rapid_trigger_error: None,
            rapid_trigger_write: None,
            rapid_trigger_feedback: None,
            performance_drafts: performance_ui::PerformanceDrafts::default(),
            onboard_lighting: None,
            lighting_editors: BTreeMap::new(),
            lighting_recovery_editor: lighting_recovery_editor::LightingRecoveryEditor::default(),
            pending_lighting_write: None,
            lighting_write_feedback: None,
            next_rgb_read: None,
            rgb_brush: [255, 131, 70],
            rgb_selection: BTreeSet::new(),
            monitor_active: false,
            monitor_error: None,
            follow_device_layout: true,
            samples: BTreeMap::new(),
            pressed: BTreeSet::new(),
            press_highlights: BTreeMap::new(),
            control_highlights: BTreeMap::new(),
            game_mode: None,
            game_transition: None,
            key_source: None,
            appearance,
            appearance_dirty: false,
            dark: ctx.theme() == egui::Theme::Dark,
        }
    }

    fn accent(&self) -> Color32 {
        self.appearance.accent(self.dark)
    }

    fn save_appearance(&mut self) {
        if std::mem::take(&mut self.appearance_dirty)
            && let Err(error) = self.appearance.save()
        {
            let message = self.language.text(
                "Could not save the appearance preferences",
                "No se pudieron guardar las preferencias de apariencia",
            );
            self.notice = Some(format!("{message} · {error}"));
        }
    }

    fn control_present(&self) -> bool {
        self.control_path(&self.interfaces).is_some()
    }

    fn control_path<'a>(&self, interfaces: &'a [InterfaceReport]) -> Option<&'a str> {
        worker::unique_control_path(interfaces, self.paired.as_ref()?)
    }

    fn edit_profile_slot(&self) -> Option<u8> {
        self.keyboard_edit_slot.or(self.keyboard_active_slot)
    }

    fn keyboard_review_slot(&self) -> Option<u8> {
        self.edit_profile_slot().or(self.keyboard_last_active_slot)
    }

    fn settings_scope(&self) -> Option<SettingsScope> {
        match self.page.settings_scope()? {
            SettingsScope::MouseButtons(_) => {
                Some(SettingsScope::MouseButtons(self.mouse_edit_sector))
            }
            SettingsScope::Mouse(_) if self.page != Page::MouseDeviceSettings => {
                Some(SettingsScope::Mouse(self.mouse_edit_sector))
            }
            scope => Some(scope),
        }
    }

    fn select_edit_profile(&mut self, slot: Option<u8>) {
        let prior = self.edit_profile_slot();
        self.keyboard_edit_slot = slot;
        if self.page == Page::Actuation && self.viewing_actuation_backup() {
            self.actuation_sources.preview_file = false;
            self.next_actuation_read = None;
        }
        if self.page == Page::Rapid && self.rapid_trigger_live {
            self.rapid_trigger_live = false;
            self.invalidate_rapid_trigger();
        }
        self.edit_profile_changed(prior);
    }

    fn set_active_keyboard_slot(&mut self, slot: Option<u8>) {
        let prior = self.edit_profile_slot();
        self.keyboard_active_slot = slot;
        if slot.is_some() {
            self.keyboard_last_active_slot = slot;
        }
        self.edit_profile_changed(prior);
    }

    fn edit_profile_changed(&mut self, prior: Option<u8>) {
        if prior == self.edit_profile_slot() {
            return;
        }
        if let Some(editor) = prior.and_then(|slot| self.lighting_editors.get_mut(&slot)) {
            editor.leave_slot();
        }
        self.onboard_lighting = None;
        self.lighting_recovery_editor = lighting_recovery_editor::LightingRecoveryEditor::default();
        self.next_rgb_read = None;
        self.next_actuation_read = None;
        self.assignment_editor.refresh();
        self.profile_settings_editor.refresh();
        self.flash_tap_editor.refresh();
        if !self.rapid_trigger_live {
            self.invalidate_rapid_trigger();
        }
        self.notice = None;
    }

    fn clear_live_actuation(&mut self) {
        self.advanced_actuation = None;
        self.next_actuation_read = None;
        self.primary_actuation_error = None;
        self.advanced_actuation_error = None;
        self.actuation_sources.device = None;
    }

    fn events(&mut self) {
        while let Ok(event) = self.worker.events.try_recv() {
            match event {
                Event::Peripherals(Ok(inventory)) => {
                    let mouse_connection_changed =
                        inventory.mouse_connection() != self.peripherals.mouse_connection();
                    let mouse_registration_changed = inventory.registered(DeviceKind::Mouse)
                        != self.peripherals.registered(DeviceKind::Mouse);
                    if mouse_registration_changed {
                        self.mouse_edit_sector = None;
                        self.mouse_profile_error = None;
                        self.mouse_profile_memory = None;
                    }
                    self.peripheral_editors
                        .reconcile_devices(&self.peripherals, &inventory);
                    if mouse_connection_changed {
                        self.peripheral_editors.refresh_mouse_profile();
                    }
                    if let Some(kind) = self.home_device.kind()
                        && (self.peripherals.connected(kind) != inventory.connected(kind)
                            || self.peripherals.registered(kind) != inventory.registered(kind)
                            || (kind == DeviceKind::Mouse && mouse_connection_changed))
                    {
                        self.next_device_read = None;
                    }
                    if !inventory.connected(DeviceKind::Mouse)
                        || mouse_registration_changed
                        || mouse_connection_changed
                    {
                        self.mouse_profiles = None;
                        self.mouse_profile_memory_confirmed = false;
                        self.mouse_macro_storage = None;
                    }
                    self.peripheral_readings.retain(|kind, _| {
                        inventory.connected(*kind)
                            && inventory.registered(*kind) == self.peripherals.registered(*kind)
                    });
                    self.peripheral_details.retain(|kind, _| {
                        inventory.connected(*kind)
                            && inventory.registered(*kind) == self.peripherals.registered(*kind)
                    });
                    let newly_registered = HomeDevice::ALL.into_iter().find(|device| {
                        device.kind().is_some_and(|kind| {
                            self.peripherals.registered(kind).is_none()
                                && inventory.registered(kind).is_some()
                        })
                    });
                    self.peripherals = inventory;
                    self.peripheral_connections_known = true;
                    self.peripheral_scan_error = None;
                    if self.add_device_open
                        && let Some(device) = newly_registered
                    {
                        self.select_device(device);
                        self.add_device_open = false;
                    }
                }
                Event::Peripherals(Err(error)) => {
                    self.peripheral_scan_error = Some(error);
                }
                Event::ScanFinished => self.device_scan_pending = false,
                Event::PeripheralRegistration(kind, result) => {
                    self.peripheral_pending = None;
                    if let Err(error) = result {
                        self.peripheral_errors.insert(kind, error);
                    }
                }
                Event::PeripheralReadings(kind, result) => {
                    self.card_refresh_pending = false;
                    if !self.peripherals.connected(kind) {
                        continue;
                    }
                    match result {
                        Ok(snapshot) => {
                            self.peripheral_errors.remove(&kind);
                            if kind == DeviceKind::Mouse {
                                let previous =
                                    self.mouse_profiles.as_ref().map(|profiles| profiles.active);
                                let active =
                                    snapshot.profiles.as_ref().map(|profiles| profiles.active);
                                if previous != active && snapshot.details.is_none() {
                                    self.peripheral_details.remove(&kind);
                                    if self.home_device == HomeDevice::Mouse {
                                        self.next_device_read = None;
                                    }
                                }
                                self.mouse_profiles = snapshot.profiles;
                                if let Some(memory) = snapshot.mouse_profile_memory {
                                    self.mouse_profile_memory = Some(memory);
                                    self.mouse_profile_memory_confirmed = true;
                                } else if snapshot.details.is_some() {
                                    self.mouse_profile_memory_confirmed = false;
                                }
                            }
                            self.peripheral_readings.insert(kind, snapshot.readings);
                            if let Some(details) = snapshot.details {
                                let cached = self.peripheral_details.entry(kind).or_default();
                                for reading in details {
                                    if let Some(row) =
                                        cached.iter_mut().find(|row| row.english == reading.english)
                                    {
                                        *row = reading;
                                    } else {
                                        cached.push(reading);
                                    }
                                }
                            }
                        }
                        Err(error) => {
                            if kind == DeviceKind::Mouse {
                                self.mouse_profile_memory_confirmed = false;
                            }
                            if !self.peripheral_readings.contains_key(&kind) {
                                self.peripheral_errors.insert(kind, error);
                            }
                        }
                    }
                }
                Event::PeripheralSettings(scope, result) => {
                    let kind = scope.kind();
                    if self.editor_read_pending == Some(scope) {
                        self.editor_read_pending = None;
                    }
                    if self.peripherals.connected(kind) && self.settings_scope() == Some(scope) {
                        self.peripheral_editors.read_result(
                            scope,
                            self.peripherals.registered(kind),
                            result,
                        );
                    }
                }
                Event::PeripheralEdited(device, result) => {
                    let kind = device.kind;
                    if self.peripheral_pending == Some(kind) {
                        self.peripheral_pending = None;
                    }
                    if self.peripherals.registered(kind) != Some(&device) {
                        continue;
                    }
                    if kind == DeviceKind::Mouse {
                        self.mouse_profile_memory_confirmed = false;
                        self.mouse_macro_storage = None;
                        self.peripheral_details.remove(&kind);
                        self.peripheral_editors
                            .macro_write_finished(&device, result.is_ok());
                    }
                    self.next_device_read = None;
                    self.peripheral_editors.edit_result(kind, result);
                }
                Event::MouseMacroStorage(device, result) => {
                    self.mouse_macro_storage_pending = false;
                    if self.peripherals.registered(DeviceKind::Mouse) == Some(&device)
                        && self.peripherals.connected(DeviceKind::Mouse)
                    {
                        self.mouse_macro_storage = Some(result);
                    }
                }
                Event::MouseProfileSelected(device, result) => {
                    self.peripheral_pending = None;
                    self.mouse_profile_activation = None;
                    if self.peripherals.registered(DeviceKind::Mouse) != Some(&device) {
                        continue;
                    }
                    self.peripheral_editors.mouse_active_profile_changed();
                    self.next_device_read = None;
                    match result {
                        Ok(profiles) => {
                            self.mouse_profiles = profiles;
                            self.peripheral_details.remove(&DeviceKind::Mouse);
                            self.peripheral_errors.remove(&DeviceKind::Mouse);
                            self.notice = Some(
                                self.language
                                    .text(
                                        "Profile selected on the mouse.",
                                        "Perfil activado en el ratón.",
                                    )
                                    .into(),
                            );
                        }
                        Err(error) => {
                            self.mouse_profiles = None;
                            self.mouse_profile_error = Some(error.clone());
                            self.peripheral_errors.insert(DeviceKind::Mouse, error);
                        }
                    }
                }
                Event::Usb(Ok(interfaces)) => {
                    if self.control_path(&self.interfaces) != self.control_path(&interfaces) {
                        if self.page == Page::Performance {
                            self.notice = None;
                        }
                        self.clear_keyboard_readings();
                    }
                    self.scan_error = None;
                    self.interfaces = interfaces;
                }
                Event::Usb(Err(error)) => {
                    self.scan_error = Some(error);
                }
                Event::Snapshot(result) => {
                    if !self.control_present() {
                        continue;
                    }
                    match result {
                        Ok(snapshot) => {
                            self.device_error = None;
                            self.snapshot = Some(snapshot);
                        }
                        Err(error) => {
                            self.snapshot = None;
                            self.device_error = Some(error);
                        }
                    }
                }
                Event::KeyboardCard(result) => {
                    self.card_refresh_pending = false;
                    if !self.control_present() {
                        continue;
                    }
                    match result {
                        Ok(card) => self.update_keyboard_card(card),
                        Err(error) if self.snapshot.is_none() => {
                            self.device_error = Some(error);
                        }
                        Err(_) => {}
                    }
                }
                Event::KeyboardProfileSelected(keyboard, result) => {
                    self.read_pending = false;
                    self.keyboard_profile_activation = None;
                    if self.paired.as_ref() != Some(&keyboard) {
                        continue;
                    }
                    self.next_device_read = None;
                    if !self.control_present() {
                        continue;
                    }
                    match result {
                        Ok(slot) => {
                            self.set_active_keyboard_slot(Some(slot));
                            self.notice = Some(
                                self.language
                                    .text(
                                        "Profile selected on the keyboard.",
                                        "Perfil activado en el teclado.",
                                    )
                                    .into(),
                            );
                        }
                        Err(error) => {
                            self.set_active_keyboard_slot(None);
                            self.notice = Some(error);
                        }
                    }
                }
                Event::Pairing(result) => {
                    self.pairing_pending = false;
                    match result {
                        Ok(paired) => {
                            if self.paired != paired {
                                self.discard_keyboard_drafts();
                            }
                            self.paired = paired;
                            self.pairing_choice = None;
                            self.clear_keyboard_readings();
                            if self.add_device_open && self.paired.is_some() {
                                self.select_device(HomeDevice::Keyboard);
                                self.add_device_open = false;
                            }
                        }
                        Err(error) => self.notice = Some(error),
                    }
                }
                Event::Performance { changed, result } => {
                    self.memory_pending = false;
                    match result {
                        Ok((identity, status)) => {
                            self.device_error = None;
                            self.performance_drafts.reconcile(status);
                            self.performance = Some(status);
                            self.snapshot = Some(DeviceSnapshot {
                                identity,
                                polling_hz: Some(status.polling_hz),
                            });
                            if changed {
                                self.notice = Some(
                                    self.language
                                        .text(
                                            "Change verified on the keyboard.",
                                            "Cambio verificado en el teclado.",
                                        )
                                        .into(),
                                );
                            }
                        }
                        Err(error) => {
                            self.performance = None;
                            if let Some(snapshot) = &mut self.snapshot {
                                snapshot.polling_hz = None;
                            }
                            self.notice = Some(match error {
                                corsair_devices::Error::PerformanceChanged => self.language.text(
                                    "The settings changed since the last read. Read them again.",
                                    "Los ajustes cambiaron desde la última lectura. Vuelve a leerlos.",
                                ).into(),
                                corsair_devices::Error::PerformanceUnverified
                                | corsair_devices::Error::PerformanceDeviceChanged => self.language.text(
                                    "Could not verify the change. Read the keyboard again before retrying.",
                                    "No se pudo verificar el cambio. Vuelve a leer el teclado antes de reintentar.",
                                ).into(),
                                error => error.to_string(),
                            });
                        }
                    }
                }
                Event::ProfileSettings(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        self.profile_settings_editor.read_result(
                            slot,
                            result,
                            &mut self.stored_profile_settings,
                        );
                    }
                }
                Event::ProfileSettingsSaved(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        self.profile_settings_editor.save_result(
                            slot,
                            result,
                            &mut self.stored_profile_settings,
                        );
                        self.next_device_read = None;
                    }
                }
                Event::ProfileRenamed(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        if let Ok(settings) = &result
                            && let Some(profile) =
                                self.slots.iter_mut().find(|profile| profile.slot == slot)
                        {
                            *profile = settings.profile.clone();
                        }
                        self.profile_settings_editor.rename_result(
                            slot,
                            result,
                            &mut self.stored_profile_settings,
                        );
                        self.next_device_read = None;
                        if self.edit_profile_slot() == Some(slot) {
                            self.next_rgb_read = None;
                        }
                    }
                }
                Event::StoredFlashTapRead(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        self.flash_tap_editor
                            .read_result(slot, result, self.language);
                    }
                }
                Event::StoredFlashTapSaved(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        self.flash_tap_editor.save_result(slot, result);
                        self.stored_profile_settings = None;
                        self.next_device_read = None;
                    }
                }
                Event::GameModeSettingsSaved(result) => {
                    self.finish_game_mode_settings(result);
                }
                Event::GameModeActuationSaved(result) => {
                    self.finish_game_mode_actuation(result);
                }
                Event::Assignments(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() && self.edit_profile_slot() == Some(slot) {
                        self.assignment_editor.read_result(
                            slot,
                            result,
                            &mut self.stored_assignments,
                        );
                    }
                }
                Event::KeyRemapsSaved(slot, result) => {
                    self.memory_pending = false;
                    let current = self.control_present() && self.edit_profile_slot() == Some(slot);
                    self.assignment_editor.save_result(
                        self.paired.as_ref(),
                        slot,
                        result,
                        current.then_some(&mut self.stored_assignments),
                    );
                    if current {
                        self.next_device_read = None;
                    }
                }
                Event::ActuationRead(slot, result) => {
                    self.memory_pending = false;
                    if self.control_present() && self.edit_profile_slot() == Some(slot) {
                        match result.primary {
                            Ok(backup) => {
                                self.actuation_sources
                                    .install(backup, ActuationSource::Device);
                                self.primary_actuation_error = None;
                            }
                            Err(error) => self.primary_actuation_error = Some((slot, error)),
                        }
                        match result.advanced {
                            Ok(table) => {
                                self.advanced_actuation = Some(table);
                                self.advanced_actuation_error = None;
                            }
                            Err(error) => self.advanced_actuation_error = Some((slot, error)),
                        }
                    }
                }
                Event::PrimaryActuationSaved(result) => {
                    self.memory_pending = false;
                    let Some((keyboard, slot)) = self.primary_actuation_write.take() else {
                        continue;
                    };
                    if self.paired.as_ref() != Some(&keyboard) {
                        continue;
                    }
                    let editing_slot = self.edit_profile_slot() == Some(slot);
                    if editing_slot {
                        self.advanced_actuation = None;
                        self.next_actuation_read = None;
                    }
                    match result {
                        Ok(backup) => {
                            self.actuation_previews.remove(&slot);
                            if editing_slot && self.control_present() {
                                self.primary_actuation_error = None;
                                self.actuation_sources
                                    .install(backup, ActuationSource::Device);
                                self.notice = Some(
                                    self.language
                                        .text(
                                            "Actuation saved and verified on the keyboard.",
                                            "Actuación guardada y verificada en el teclado.",
                                        )
                                        .into(),
                                );
                            }
                        }
                        Err(error) => {
                            if editing_slot {
                                self.primary_actuation_error = Some((slot, error));
                            }
                        }
                    }
                }
                Event::ProfileRapidTriggerSaved(result) => {
                    self.finish_profile_rapid_trigger_save(result);
                }
                Event::AdvancedActuationSaved(slot, result) => {
                    self.memory_pending = false;
                    let status = result.as_ref().map(|_| ()).map_err(String::as_str);
                    if self.advanced_actuation_editor.write_finished(
                        self.paired.as_ref(),
                        slot,
                        status,
                    ) && self.edit_profile_slot() == Some(slot)
                        && self.control_present()
                    {
                        self.advanced_actuation_error = None;
                        if result.is_err() {
                            self.next_actuation_read = None;
                        }
                        self.advanced_actuation = result.ok();
                    }
                }
                Event::Lighting(result) => {
                    self.memory_pending = false;
                    match result {
                        Ok(status) => self.update_lighting_status(status),
                        Err(error) => {
                            self.lighting = None;
                            self.notice = Some(error);
                        }
                    }
                }
                Event::OnboardLighting(result) => {
                    self.memory_pending = false;
                    if self.control_present() {
                        match result {
                            Ok(lighting)
                                if Some(lighting.profile.slot) == self.edit_profile_slot() =>
                            {
                                self.onboard_lighting = Some(lighting);
                            }
                            Ok(_) => (),
                            Err(error) => {
                                self.onboard_lighting = None;
                                self.notice = Some(error);
                            }
                        }
                    }
                }
                Event::LightingRecoveryLoaded {
                    keyboard,
                    slot,
                    result,
                } => {
                    if self.paired.as_ref() == Some(&keyboard)
                        && self.edit_profile_slot() == Some(slot)
                    {
                        self.lighting_recovery_editor.loaded(result);
                    }
                }
                Event::LightingLayersSaved { result, change } => {
                    self.memory_pending = false;
                    let Some((keyboard, expected)) = self.pending_lighting_write.take() else {
                        continue;
                    };
                    if self.paired.as_ref() != Some(&keyboard) {
                        continue;
                    }
                    let slot = expected.profile.slot;
                    let same_slot = self.edit_profile_slot() == Some(slot);
                    if same_slot {
                        self.lighting_recovery_editor =
                            lighting_recovery_editor::LightingRecoveryEditor::default();
                    }
                    let feedback = match result {
                        Ok(lighting) => {
                            if let Some(editor) = self.lighting_editors.get_mut(&slot) {
                                editor.saved(&expected, &lighting, &change);
                            }
                            if same_slot && self.control_present() {
                                self.onboard_lighting = Some(lighting);
                            }
                            Ok(match change {
                                LightingSave::Restore => self.language.text(
                                    "Lighting restored and verified on the keyboard.",
                                    "Iluminación restaurada y verificada en el teclado.",
                                ),
                                _ => self.language.text(
                                    "Lighting saved and verified on the keyboard.",
                                    "Iluminación guardada y verificada en el teclado.",
                                ),
                            }
                            .into())
                        }
                        Err(error) => {
                            if same_slot {
                                self.onboard_lighting = None;
                                self.next_rgb_read = None;
                            }
                            Err(error)
                        }
                    };
                    self.lighting_write_feedback = Some((slot, feedback));
                }
                Event::ActuationBackupOpened(result) => {
                    self.memory_pending = false;
                    self.actuation_file_notice = Some(match result {
                        Ok(backup) => {
                            self.actuation_backup_preview = PrimaryActuationEditor::default();
                            self.actuation_sources
                                .install(backup, ActuationSource::File);
                            self.language
                                .text("Actuation backup opened.", "Copia de actuación abierta.")
                                .into()
                        }
                        Err(error) => error,
                    });
                }
                Event::ActuationBackupExported(result) => {
                    self.memory_pending = false;
                    self.actuation_file_notice = Some(match result {
                        Ok(()) => self
                            .language
                            .text(
                                "Actuation backup exported.",
                                "Copia de actuación exportada.",
                            )
                            .into(),
                        Err(corsair_profiles::ActuationBackupError::File(
                            corsair_profiles::Error::Exists,
                        )) => file_dialog::existing_file(self.language),
                        Err(error) => error.to_string(),
                    });
                }
                Event::ActuationVerified(result) => {
                    self.memory_pending = false;
                    self.actuation_file_notice = Some(match result {
                        Ok(true) => self
                            .language
                            .text("The device matches the backup byte for byte.", "El teclado coincide con la copia byte a byte.")
                            .into(),
                        Ok(false) => self
                            .language
                            .text("The device matches the backup. The record order differs.", "El teclado coincide con la copia. El orden de los registros es distinto.")
                            .into(),
                        Err(error) => error,
                    });
                }
                Event::Monitor(event) if self.page == Page::Actuation => self.monitor_event(event),
                Event::Samples(samples) if self.monitor_active => {
                    self.samples = samples.into_iter().map(|item| (item.usage, item)).collect()
                }
                Event::KeySource(source) if self.monitor_active => self.key_source = Some(source),
                Event::Pressed(pressed) if self.monitor_active => {
                    let pressed: BTreeSet<_> = pressed.into_iter().collect();
                    let until = Instant::now() + PRESS_HIGHLIGHT;
                    for &key in pressed.difference(&self.pressed) {
                        self.press_highlights.insert(key, until);
                    }
                    self.pressed = pressed;
                }
                Event::ConsumerActivity(control) if self.monitor_active => {
                    self.control_highlights
                        .insert(control, Instant::now() + CONTROL_HIGHLIGHT);
                }
                Event::GameMode(mode) if self.monitor_active => {
                    if let (Some(previous), Some(current)) = (self.game_mode, mode)
                        && previous != current
                    {
                        self.game_transition = Some(Instant::now() + GAME_TRANSITION_HIGHLIGHT);
                    }
                    self.game_mode = mode;
                }
                Event::Monitor(_)
                | Event::Samples(_)
                | Event::KeySource(_)
                | Event::Pressed(_)
                | Event::ConsumerActivity(_)
                | Event::GameMode(_) => {}
            }
        }
    }

    fn monitor_event(&mut self, event: MonitorEvent) {
        match event {
            MonitorEvent::Active(mut snapshot) => {
                self.monitor_active = true;
                self.monitor_error = None;
                self.device_error = None;
                self.performance = None;
                if snapshot.polling_hz.is_none()
                    && let Some(previous) = &self.snapshot
                    && previous.identity == snapshot.identity
                {
                    snapshot.polling_hz = previous.polling_hz;
                }
                if self.follow_device_layout {
                    let detected = match snapshot.identity.region {
                        Region::Ansi => Some(Layout::Ansi),
                        Region::Iso => Some(Layout::IsoEs),
                        Region::Jis => Some(Layout::Jis),
                        Region::Other(_) => None,
                    };
                    if let Some(layout) = detected {
                        self.set_layout(layout);
                    }
                }
                self.snapshot = Some(snapshot);
            }
            MonitorEvent::Stopped => self.clear_monitor(),
            MonitorEvent::Unavailable(error) => {
                self.clear_monitor();
                self.monitor_error = Some(error);
            }
        }
    }

    fn select_page(&mut self, page: Page) {
        self.settings_anchor = None;
        if matches!(self.page, Page::MousePerformance | Page::MouseButtons) {
            self.peripheral_editors.leave_mouse_draft();
        }
        let monitor_requested = page == Page::Actuation;
        if monitor_requested != (self.page == Page::Actuation) {
            self.clear_monitor();
            self.command(Command::SetMonitoring(monitor_requested));
            if monitor_requested {
                self.next_actuation_read = None;
            }
        }
        if page == Page::Rgb && self.page != page {
            self.next_rgb_read = None;
            self.keyboard_lighting_source = None;
        }
        if self.page == Page::Rgb && page != self.page {
            if let Some(editor) = self
                .edit_profile_slot()
                .and_then(|slot| self.lighting_editors.get_mut(&slot))
            {
                editor.leave_slot();
            }
            self.lighting_recovery_editor =
                lighting_recovery_editor::LightingRecoveryEditor::default();
        }
        if page == Page::FlashTap && self.page != page {
            self.flash_tap_editor.refresh();
            self.next_device_read = None;
        }
        if page == Page::Profiles && self.page != page {
            self.profile_settings_editor.refresh();
            self.next_device_read = None;
        }
        if page == Page::Mapping && self.page != page {
            self.assignment_editor.refresh();
            self.next_device_read = None;
        }
        if self.page != page {
            self.headset_details_open = false;
            if page.is_headset_audio() {
                self.peripheral_editors.enter_headset_section();
            }
        }
        if self.page != page
            && (page.settings_scope().is_some()
                || matches!(
                    page,
                    Page::Actuation
                        | Page::Rapid
                        | Page::Rgb
                        | Page::Performance
                        | Page::Diagnostics
                ))
        {
            self.next_device_read = None;
        }
        self.page = page;
    }

    fn select_device(&mut self, device: HomeDevice) {
        if self.home_device != device {
            self.home_device = device;
            self.next_device_read = None;
            self.headset_details_open = false;
            self.notice = None;
            self.select_page(Page::Home);
            if self.is_registered(device)
                && let Err(error) = device.save_selection()
            {
                let message = self.language.text(
                    "Could not remember the selected device",
                    "No se pudo recordar el dispositivo seleccionado",
                );
                self.notice = Some(format!("{message} · {error}"));
            }
        }
    }

    fn set_headset_details_open(&mut self, open: bool, ctx: &egui::Context) {
        if open && !self.headset_details_open {
            self.next_device_read = None;
            ctx.request_repaint();
        }
        self.headset_details_open = open;
    }

    fn update_keyboard_card(&mut self, card: worker::KeyboardCard) {
        self.device_error = None;
        if let Some(version) = card.bootloader {
            self.keyboard_bootloader = Some(version);
        }
        if let Some(status) = card.performance {
            self.performance_drafts.reconcile(status);
            self.performance = Some(status);
        }
        if let Some(status) = card.lighting {
            self.update_lighting_status(status);
        }
        if let Some(slots) = card.slots {
            self.slots = slots;
        }
        if card.flash_tap.is_some() {
            self.flash_tap = card.flash_tap;
        }
        if card.game_mode_settings.is_some() {
            if let Some(settings) = card.game_mode_settings {
                self.game_mode_drafts.reconcile_readings(settings);
            }
            self.game_mode_settings = card.game_mode_settings;
        }
        self.game_actuation_override = card.game_actuation_override.or_else(|| {
            card.game_mode_settings
                .map(|settings| settings.actuation_override)
        });
        self.keyboard_lighting_source = card.lighting_source;
        if card.sensor_calibration.is_some() {
            self.sensor_calibration = card.sensor_calibration;
            self.usb_connection = card.usb_connection;
        }
        if card.active_slot.is_some() {
            self.set_active_keyboard_slot(card.active_slot);
        }
        if let Some((source, result)) = card.rapid_trigger
            && Some(source) == self.rapid_trigger_source()
        {
            match result {
                Ok(table) => {
                    if let Some(editor) = table
                        .profile
                        .as_ref()
                        .and_then(|profile| self.rapid_trigger_editors.get_mut(&profile.slot))
                    {
                        editor.reconcile(&table, self.language);
                    }
                    self.rapid_trigger_table = Some(table);
                    self.rapid_trigger_error = None;
                }
                Err(error) => self.rapid_trigger_error = Some(error),
            }
        }
        let mut snapshot = card.snapshot;
        if snapshot.polling_hz.is_none() {
            snapshot.polling_hz = self.snapshot.as_ref().and_then(|prior| prior.polling_hz);
        }
        self.snapshot = Some(snapshot);
    }

    fn poll_device_card(&mut self, ctx: &egui::Context) {
        let kind = self.home_device.kind();
        let online = kind.map_or_else(
            || self.control_present(),
            |kind| self.peripherals.connected(kind),
        );
        if !online || ctx.input(|input| input.viewport().minimized.unwrap_or(false)) {
            self.next_device_read = None;
            return;
        }
        let now = Instant::now();
        let due = self.next_device_read.unwrap_or(now);
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        if self.add_device_open {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }
        if self.card_refresh_pending
            || self.read_pending
            || self.memory_pending
            || self.pairing_pending
            || self.mouse_macro_storage_pending
            || self.peripheral_pending.is_some()
            || !background_reads::allowed(ctx, self.next_device_read.is_some())
        {
            return;
        }
        let editor_scope = self.settings_scope();
        let command = kind.map_or(
            Command::RefreshKeyboardCard {
                include_profiles: self.slots.is_empty()
                    || self.keyboard_active_slot.is_none()
                    || self.page == Page::Profiles,
                include_game_mode: self.page == Page::Performance,
                include_actuation_override: matches!(self.page, Page::Actuation | Page::Rapid),
                include_lighting_source: self.page == Page::Rgb,
                include_diagnostics: self.page == Page::Diagnostics,
                rapid_trigger: (self.page == Page::Rapid)
                    .then(|| self.rapid_trigger_source())
                    .flatten(),
            },
            |kind| Command::ReadPeripheral {
                kind,
                include_details: match kind {
                    DeviceKind::Headset => {
                        self.headset_details_open
                            && matches!(
                                self.page,
                                Page::Home | Page::HeadsetAudio(AstroSection::Listening)
                            )
                    }
                    DeviceKind::Mouse => {
                        matches!(self.page, Page::MouseProfiles | Page::MousePerformance)
                            || !self.peripheral_details.contains_key(&kind)
                    }
                },
                settings: editor_scope,
            },
        );
        if self.worker.send(command) {
            self.card_refresh_pending = true;
            self.editor_read_pending = editor_scope;
            self.next_device_read = Some(now + DEVICE_REFRESH_INTERVAL);
            ctx.request_repaint_after(DEVICE_REFRESH_INTERVAL);
        }
    }

    fn clear_monitor(&mut self) {
        self.monitor_active = false;
        self.monitor_error = None;
        self.samples.clear();
        self.clear_pressed();
    }

    fn update_lighting_status(&mut self, status: LightingStatus) {
        if status.mode == LightingMode::Hardware {
            peripheral_editor::reconcile(
                &mut self.lighting_brightness,
                status.brightness_tenths_percent,
            );
        }
        self.lighting = Some(status);
    }

    fn discard_keyboard_drafts(&mut self) {
        self.advanced_actuation_editor =
            advanced_actuation_editor::AdvancedActuationEditor::default();
        self.profile_settings_editor = profile_settings::ProfileSettingsEditor::default();
        self.assignment_editor = assignments::AssignmentEditor::default();
        self.flash_tap_editor = flash_tap::FlashTapEditor::default();
        self.game_mode_drafts = game_mode_editor::GameModeDrafts::default();
        self.performance_drafts = performance_ui::PerformanceDrafts::default();
        self.lighting_brightness = None;
        self.lighting_editors.clear();
        self.lighting_write_feedback = None;
        self.rapid_trigger_editors.clear();
        self.rapid_trigger_feedback = None;
        self.actuation_previews.clear();
        self.keyboard_edit_slot = None;
        self.keyboard_last_active_slot = None;
        self.slots.clear();
    }

    fn clear_keyboard_readings(&mut self) {
        let prior_profile = self.edit_profile_slot();
        self.stored_profile_settings = None;
        self.profile_settings_editor.reset_readings();
        self.stored_assignments = None;
        self.assignment_editor.reset_readings();
        self.snapshot = None;
        self.keyboard_bootloader = None;
        self.device_error = None;
        self.clear_monitor();
        self.keyboard_active_slot = None;
        if self.home_device == HomeDevice::Keyboard {
            self.next_device_read = None;
        }
        self.clear_live_actuation();
        self.lighting = None;
        self.performance = None;
        self.flash_tap = None;
        self.flash_tap_editor.reset_readings();
        self.game_mode_settings = None;
        self.game_actuation_override = None;
        self.keyboard_lighting_source = None;
        self.sensor_calibration = None;
        self.usb_connection = None;
        self.rapid_trigger_table = None;
        self.rapid_trigger_error = None;
        self.onboard_lighting = None;
        self.lighting_recovery_editor = lighting_recovery_editor::LightingRecoveryEditor::default();
        if let Some(editor) = prior_profile.and_then(|slot| self.lighting_editors.get_mut(&slot)) {
            editor.leave_slot();
        }
        self.next_rgb_read = None;
    }

    fn clear_pressed(&mut self) {
        self.pressed.clear();
        self.press_highlights.clear();
        self.control_highlights.clear();
        self.game_mode = None;
        self.game_transition = None;
        self.key_source = None;
    }

    fn set_layout(&mut self, layout: Layout) {
        if self.profile.layout != layout {
            self.profile.layout = layout;
            self.profile.selected_usages.clear();
            self.rgb_selection.clear();
        }
    }

    fn choose_layout(&mut self, layout: Layout) {
        if layout != self.profile.layout {
            self.follow_device_layout = false;
            self.set_layout(layout);
        }
    }

    fn command(&mut self, command: Command) -> bool {
        self.notice = None;
        if self.worker.send(command) {
            true
        } else {
            self.notice = Some(
                self.language
                    .text(
                        "The HID worker has stopped",
                        "El trabajador HID se ha cerrado",
                    )
                    .into(),
            );
            false
        }
    }

    fn can_read_memory(&self) -> bool {
        self.control_present()
            && !self.read_pending
            && !self.memory_pending
            && !self.pairing_pending
    }

    fn status(&self) -> &'static str {
        if self.control_present() {
            self.language
                .text("Paired keyboard connected", "Teclado vinculado y conectado")
        } else if self.paired.is_some() {
            self.language.text(
                "Paired keyboard unavailable",
                "Teclado vinculado no disponible",
            )
        } else if self.interfaces.is_empty() {
            self.language.text("USB disconnected", "USB desconectado")
        } else {
            self.language.text("Keyboard detected", "Teclado detectado")
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, compact: bool) {
        let height = if compact { 48.0 } else { 54.0 };
        let (row, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::hover(),
        );
        let logo = egui::Rect::from_center_size(
            egui::pos2(row.left() + 52.0, row.center().y),
            egui::vec2(104.0, 30.0),
        );
        let controls =
            egui::Rect::from_min_max(egui::pos2(row.right() - 208.0, row.top()), row.max);
        let device = egui::Rect::from_min_max(
            egui::pos2(row.left() + 114.0, row.top()),
            egui::pos2(controls.left() - 10.0, row.bottom()),
        );
        self.header_logo(ui, logo);
        self.selected_device_banner(ui, device, !compact);

        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("header-options")
                .max_rect(controls)
                .layout(UiLayout::right_to_left(Align::Center)),
        );
        let lang = self.language;
        egui::ComboBox::from_id_salt("language")
            .selected_text(lang.name())
            .show_ui(&mut ui, |ui| {
                for language in Language::ALL {
                    ui.selectable_value(&mut self.language, language, language.name());
                }
            })
            .response
            .accessible_name(lang.text("Language", "Idioma"))
            .on_hover_text(lang.text("Language", "Idioma"));
        if self.language != lang
            && let Err(error) = self.language.save()
        {
            let message = self.language.text(
                "Could not save the language preference",
                "No se pudo guardar el idioma",
            );
            self.notice = Some(format!("{message} · {error}"));
        }
        let previous_appearance = self.appearance;
        self.appearance.controls(&mut ui, self.language);
        if previous_appearance != self.appearance {
            self.appearance.apply(ui.ctx());
            self.dark = ui.ctx().theme() == egui::Theme::Dark;
            self.appearance_dirty = true;
            ui.ctx().request_repaint();
        }
    }

    fn actuation(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        if !self.viewing_actuation_backup() && self.actuation_usage(ui, true) {
            return;
        }
        if self.monitor_active {
            match &self.key_source {
                Some(KeySource::Windows) => ui.label(lang.text(
                    "Key presses from Windows",
                    "Pulsaciones desde Windows",
                )).on_hover_text(lang.text(
                    "Shows keys the K70 sends to Windows. Fn alone requires firmware reports.",
                    "Muestra las teclas que el K70 envía a Windows. Fn sola requiere informes del firmware.",
                )),
                Some(KeySource::Firmware) => ui.label(lang.text(
                    "Key presses from the K70 firmware",
                    "Pulsaciones desde el firmware del K70",
                )),
                Some(KeySource::Unavailable(error)) => ui.label(lang.text(
                    "Key presses unavailable",
                    "Pulsaciones no disponibles",
                )).on_hover_text(error),
                _ => ui.label(lang.text("Waiting for key presses", "Esperando pulsaciones")),
            };
        } else if let Some(error) = &self.monitor_error
            && self.control_present()
        {
            ui.label(lang.text(
                "Monitor waiting to reconnect",
                "Monitor esperando reconexión",
            ))
            .on_hover_text(error);
            ui.weak(error);
        } else if self.control_present() {
            ui.label(lang.text("Connecting to the monitor…", "Conectando el monitor…"));
        } else if self.paired.is_none() {
            ui.label(lang.text(
                "Pair a keyboard in Devices to start monitoring.",
                "Vincula un teclado en Dispositivos para activar el monitor.",
            ));
        } else {
            ui.label(lang.text(
                "Connect the K70 to see travel and key presses.",
                "Conecta el K70 para ver el recorrido y las pulsaciones.",
            ));
        }
        ui.add_space(8.0);
        let advanced_available = !self.viewing_actuation_backup()
            && self
                .advanced_actuation
                .as_ref()
                .is_some_and(|table| Some(table.profile.slot) == self.edit_profile_slot());
        let mut jump_to_advanced = false;
        ui.horizontal_wrapped(|ui| {
            self.actuation_read_controls(ui);
            let mut layout = self.profile.layout;
            let can_change_layout = layout != Layout::IsoEs || !self.actuation_draft_pending();
            ui.add_enabled_ui(can_change_layout, |ui| {
                egui::ComboBox::from_id_salt("layout")
                    .selected_text(lang.layout_label(layout))
                    .show_ui(ui, |ui| {
                        for option in Layout::ALL {
                            ui.selectable_value(&mut layout, option, lang.layout_label(option));
                        }
                    });
            });
            self.choose_layout(layout);
            ui.checkbox(
                &mut self.actuation_multi_select,
                lang.text("Multi-select", "Selección múltiple"),
            )
            .on_hover_text(lang.text(
                "Click keys to add or remove them. Ctrl and Shift also work.",
                "Haz clic para añadir o quitar teclas. También puedes usar Ctrl o Mayús.",
            ));
            if self.profile.layout != Layout::IsoEs || self.current_actuation_view().is_none() {
                keyboard::clear_selection(ui, lang, &mut self.profile.selected_usages);
            }
            if advanced_available {
                let requested = ui
                    .button(lang.text("Secondary & reset", "Secundaria y rearme"))
                    .clicked();
                jump_to_advanced = self
                    .take_settings_anchor(settings_search::SettingsAnchor::SecondaryActuation)
                    || requested;
            }
        });

        let matching_layout = self.snapshot.as_ref().is_some_and(|item| {
            matches!(
                (item.identity.region, self.profile.layout),
                (Region::Ansi, Layout::Ansi)
                    | (Region::Iso, Layout::IsoEs)
                    | (Region::Jis, Layout::Jis)
            )
        });
        let no_samples = BTreeMap::new();
        let travel = if matching_layout {
            &self.samples
        } else {
            &no_samples
        };
        let no_presses = BTreeSet::new();
        let pressed = if matching_layout {
            &self.pressed
        } else {
            &no_presses
        };
        let now = Instant::now();
        self.press_highlights.retain(|_, until| *until > now);
        self.control_highlights.retain(|_, until| *until > now);
        self.game_transition = self.game_transition.filter(|&until| until > now);
        if let Some(until) = self
            .press_highlights
            .values()
            .chain(self.control_highlights.values())
            .chain(self.game_transition.iter())
            .min()
        {
            ui.ctx().request_repaint_after(*until - now);
        }
        let highlighted: BTreeSet<_> = if matching_layout {
            self.pressed
                .iter()
                .chain(self.press_highlights.keys())
                .copied()
                .collect()
        } else {
            BTreeSet::new()
        };
        let accent = self.accent();
        ui.add_space(8.0);
        Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(10)
            .corner_radius(9)
            .show(ui, |ui| {
                keyboard::show(
                    ui,
                    self.profile.layout,
                    &mut self.profile.selected_usages,
                    keyboard::View::Monitor {
                        travel,
                        multi_select: self.actuation_multi_select,
                        presses: keyboard::Presses {
                            held: pressed,
                            highlighted: &highlighted,
                            game_mode: self.game_mode,
                            game_transition: self.game_transition.is_some(),
                            media: self
                                .control_highlights
                                .contains_key(&ConsumerControl::Media),
                            dial: self.control_highlights.contains_key(&ConsumerControl::Dial),
                        },
                    },
                    accent,
                    lang,
                );
            });
        ui.add_space(9.0);
        if self.monitor_active && !matching_layout {
            ui.weak(lang.text(
                "Select the physical keyboard layout to see travel and key presses.",
                "Selecciona la distribución física del dispositivo para ver recorrido y pulsaciones.",
            ));
        }
        if self.monitor_active && matching_layout {
            ui.weak(lang.text(
                "The key lights up on a press. The bar shows magnetic travel.",
                "La tecla se ilumina al pulsarla. La barra muestra el recorrido magnético.",
            ));
        }
        keyboard::selected_travel(
            ui,
            self.profile.layout,
            lang,
            &self.profile.selected_usages,
            travel,
        );
        if self.key_editor_shortcuts(ui) {
            return;
        }
        ui.add_space(16.0);
        ui.separator();
        self.actuation_settings(ui, jump_to_advanced);
    }

    fn actuation_read_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        if self.viewing_actuation_backup() {
            if ui
                .add_enabled(
                    self.can_read_memory() && self.edit_profile_slot().is_some(),
                    egui::Button::new(lang.text("Load from keyboard", "Cargar del teclado")),
                )
                .clicked()
            {
                self.request_actuation();
            }
        } else if self.actuation_sources.file.is_some()
            && ui
                .button(lang.text("Resume backup preview", "Volver a la vista de la copia"))
                .clicked()
        {
            self.actuation_sources.preview_file = true;
        }
        if self.memory_pending {
            ui.spinner();
        }
    }

    fn current_actuation_view(&self) -> Option<&ActuationView> {
        self.actuation_sources.current(self.edit_profile_slot())
    }

    fn viewing_actuation_backup(&self) -> bool {
        self.actuation_sources.preview_file
    }

    fn actuation_draft_pending(&self) -> bool {
        if self.viewing_actuation_backup() {
            return self.backup_draft_pending();
        }
        self.edit_profile_slot()
            .is_some_and(|slot| self.has_primary_actuation_draft(slot))
    }

    fn backup_draft_pending(&self) -> bool {
        self.actuation_backup_preview.has_draft()
    }

    fn actuation_footer(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        if self.profile.layout != Layout::IsoEs {
            return;
        }
        let slot = self.edit_profile_slot();
        let Some(view) = self.actuation_sources.current(slot) else {
            if !self.viewing_actuation_backup()
                && let Some(slot) = self.keyboard_review_slot()
            {
                self.primary_draft_footer(ui, lang, slot);
            }
            return;
        };
        let primary_error = self.primary_actuation_error.as_ref().filter(|(slot, _)| {
            *slot == view.backup.table().profile.slot && view.source == ActuationSource::Device
        });
        let can_save = self.can_read_memory()
            && primary_error.is_none()
            && self
                .lighting
                .is_some_and(|status| status.mode == LightingMode::Hardware)
            && view.source == ActuationSource::Device;
        let table = view.backup.table();
        let target_slot = table.profile.slot;
        let saving = view.source == ActuationSource::Device
            && self
                .primary_actuation_write
                .as_ref()
                .is_some_and(|(_, slot)| *slot == target_slot);
        let preview = if view.source == ActuationSource::File {
            &mut self.actuation_backup_preview
        } else {
            self.actuation_previews
                .entry(table.profile.slot)
                .or_default()
        };
        let selection = &mut self.profile.selected_usages;
        let available = table
            .entries
            .iter()
            .filter(|entry| entry.enabled)
            .filter_map(|entry| iso_actuation_usage(entry.key_id))
            .collect();
        let command = egui::Panel::bottom("actuation-primary")
            .resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(12))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(lang.text("Primary actuation", "Actuación principal"));
                    ui.weak(if view.source == ActuationSource::File {
                        lang.text("Backup preview", "Vista de copia").to_owned()
                    } else {
                        profile_settings::slot_label(
                            lang,
                            std::slice::from_ref(&table.profile),
                            target_slot,
                        )
                    });
                    keyboard::selection_menu(
                        ui,
                        lang,
                        selection,
                        &available,
                        lang.text("All magnetic keys", "Todas las teclas magnéticas"),
                    );
                    keyboard::clear_selection(ui, lang, selection);
                });
                let proposed = preview.footer(ui, lang, table, selection, can_save, saving);
                if let Some((_, error)) = primary_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else if let Some(notice) = &self.notice {
                    ui.label(notice);
                }
                proposed
            })
            .inner
            .map(|proposed| Command::SetPrimaryActuation {
                expected: table.clone(),
                proposed,
            });
        if let Some((keyboard, command)) = self.paired.clone().zip(command)
            && self.command(command)
        {
            self.primary_actuation_write = Some((keyboard, target_slot));
            self.memory_pending = true;
            self.notice = None;
        }
    }

    fn primary_draft_footer(&mut self, ui: &mut egui::Ui, lang: Language, slot: u8) {
        let connected = self.control_present();
        let Some(editor) = self
            .actuation_previews
            .get_mut(&slot)
            .filter(|editor| editor.has_draft())
        else {
            return;
        };
        let saving = self
            .primary_actuation_write
            .as_ref()
            .is_some_and(|(_, writing)| *writing == slot);
        egui::Panel::bottom("actuation-primary-pending")
            .resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(12))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(lang.text("Primary actuation", "Actuación principal"));
                    ui.weak(profile_settings::slot_label(lang, &self.slots, slot));
                });
                editor.draft_actions(ui, lang, false, saving);
                if !saving {
                    ui.weak(if connected {
                        lang.text(
                            "Waiting for the slot readout…",
                            "Esperando la lectura de la ranura…",
                        )
                    } else {
                        lang.text(
                            "Reconnect the keyboard to save.",
                            "Reconecta el teclado para guardar.",
                        )
                    });
                }
            });
    }

    fn actuation_settings(&mut self, ui: &mut egui::Ui, jump_to_advanced: bool) {
        let lang = self.language;
        let primary_error = self
            .primary_actuation_error
            .as_ref()
            .filter(|(slot, _)| Some(*slot) == self.edit_profile_slot());
        let view = self.current_actuation_view();
        if view.is_none() || self.profile.layout != Layout::IsoEs {
            if let Some(notice) = &self.notice {
                ui.label(notice);
            }
            if let Some((_, error)) = primary_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        }
        if view.is_none() && self.control_present() && primary_error.is_none() {
            ui.weak(lang.text(
                "Reading profile actuation…",
                "Leyendo la actuación del perfil…",
            ));
        }
        let advanced_error = self
            .advanced_actuation_error
            .as_ref()
            .filter(|(slot, _)| Some(*slot) == self.edit_profile_slot());
        let viewing_backup = self.viewing_actuation_backup();
        let current_primary = self
            .actuation_sources
            .current(self.edit_profile_slot())
            .filter(|view| view.source == ActuationSource::File || primary_error.is_none())
            .map(|view| view.backup.table());
        if viewing_backup {
            self.actuation_backup_preview
                .review(ui, lang, current_primary, None, false);
        } else if let Some(slot) = self.keyboard_review_slot()
            && let Some(editor) = self.actuation_previews.get_mut(&slot)
        {
            let saving = self
                .primary_actuation_write
                .as_ref()
                .is_some_and(|(_, writing)| *writing == slot);
            let advanced_for_review = self
                .advanced_actuation
                .as_ref()
                .filter(|_| advanced_error.is_none());
            editor.review(ui, lang, current_primary, advanced_for_review, saving);
        }
        if !viewing_backup
            && let Some((_, error)) = advanced_error
            && self.primary_actuation_error.as_ref() != advanced_error
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if jump_to_advanced {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        if !viewing_backup && let Some(slot) = self.keyboard_review_slot() {
            self.advanced_actuation_editor
                .show_write_feedback(ui, lang, slot);
        }
        if !viewing_backup
            && let Some(table) = self
                .advanced_actuation
                .as_ref()
                .filter(|table| Some(table.profile.slot) == self.edit_profile_slot())
        {
            let can_save = self.can_read_memory()
                && advanced_error.is_none()
                && self
                    .lighting
                    .is_some_and(|status| status.mode == LightingMode::Hardware);
            ui.add_space(12.0);
            let slot = table.profile.slot;
            let command = self.advanced_actuation_editor.show(
                ui,
                lang,
                table,
                &self.profile.selected_usages,
                can_save,
            );
            let secondary_source =
                self.advanced_actuation_editor
                    .selected_key()
                    .filter(|&key_id| {
                        table.secondary.as_ref().is_some_and(|entries| {
                            entries.iter().any(|entry| entry.key_id == key_id)
                        })
                    })
                    .and_then(iso_actuation_usage)
                    .and_then(|usage| u8::try_from(usage).ok());
            egui::CollapsingHeader::new(lang.text(
                "All secondary and reset values",
                "Todos los valores secundarios y de rearme",
            ))
            .id_salt("advanced-actuation-readings")
            .show(ui, |ui| self.stored_advanced_actuation(ui, table));
            if let Some(source) = secondary_source
                && ui
                    .button(lang.text("Edit secondary action", "Editar acción secundaria"))
                    .clicked()
            {
                self.assignment_editor.edit_key(source, true);
                self.select_page(Page::Mapping);
                return;
            }
            if let Some((keyboard, command)) = self.paired.clone().zip(command)
                && self.command(command)
            {
                self.advanced_actuation_editor.write_started(keyboard, slot);
                self.memory_pending = true;
                self.notice = None;
            }
        } else if !viewing_backup && let Some(slot) = self.keyboard_review_slot() {
            self.advanced_actuation_editor
                .review_without_current(ui, lang, slot);
        }
        if let Some(view) = self.current_actuation_view() {
            ui.add_space(12.0);
            egui::CollapsingHeader::new(lang.text(
                "All primary actuation values",
                "Todos los valores de actuación principal",
            ))
            .id_salt("primary-actuation-readings")
            .show(ui, |ui| self.stored_actuation(ui, view.backup.table()));
        }
        ui.add_space(12.0);
        egui::CollapsingHeader::new(lang.text("Actuation backups", "Copias de actuación"))
            .id_salt("actuation-backups")
            .show(ui, |ui| self.actuation_backup_controls(ui));
        self.poll_actuation(ui);
    }

    fn actuation_backup_controls(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let draft_pending = self.actuation_draft_pending() || self.backup_draft_pending();
        let edit_slot = self.edit_profile_slot();
        let backup = self
            .actuation_sources
            .current(edit_slot)
            .map(|view| &view.backup);
        let can_verify = self.can_read_memory();
        let file_enabled = !self.memory_pending && self.file_action.is_none();
        ui.weak(lang.text(
            "Exports create a new JSON file. You can open a copy for a local preview.",
            "La exportación crea un archivo JSON nuevo. Puedes abrir una copia para consultarla en local.",
        ));
        let command = ui
            .horizontal_wrapped(|ui| {
                let open = ui
                    .add_enabled(
                        file_enabled && !draft_pending,
                        egui::Button::new(lang.text("Open backup", "Abrir copia")),
                    )
                    .on_disabled_hover_text(lang.text(
                        "Finish or discard the pending actuation draft before opening another backup.",
                        "Termina o descarta el borrador de actuación antes de abrir otra copia.",
                    ))
                    .clicked();
                let export = ui
                    .add_enabled(
                        file_enabled && backup.is_some(),
                        egui::Button::new(lang.text("Export backup", "Exportar copia")),
                    )
                    .clicked();
                let verify = ui
                    .add_enabled(
                        can_verify && backup.is_some(),
                        egui::Button::new(
                            lang.text("Verify with keyboard", "Verificar con el teclado"),
                        ),
                    )
                    .clicked();
                if let Some(notice) = &self.actuation_file_notice {
                    ui.label(notice);
                }
                if open {
                    self.file_action = Some(FileAction::OpenActuation);
                }
                let backup = backup?;
                if export {
                    self.file_action = Some(FileAction::ExportActuation(backup.clone()));
                }
                verify.then(|| Command::VerifyActuation(backup.clone()))
            })
            .inner;
        if let Some(command) = command
            && self.command(command)
        {
            self.memory_pending = true;
            self.actuation_file_notice = None;
        }
    }

    fn request_actuation(&mut self) {
        if let Some(slot) = self.edit_profile_slot()
            && self.command(Command::ReadActuation(slot))
        {
            self.memory_pending = true;
            self.actuation_sources.preview_file = false;
            self.next_actuation_read = Some((slot, Instant::now() + DEVICE_REFRESH_INTERVAL));
        }
    }

    fn poll_actuation(&mut self, ui: &egui::Ui) {
        if !self.can_read_memory() || self.file_action.is_some() || self.viewing_actuation_backup()
        {
            return;
        }
        let now = Instant::now();
        let periodic = self
            .next_actuation_read
            .filter(|(slot, _)| Some(*slot) == self.edit_profile_slot());
        if let Some((_, due)) = periodic
            && due > now
        {
            ui.ctx().request_repaint_after(due - now);
            return;
        }
        if background_reads::allowed(ui.ctx(), periodic.is_some()) {
            self.request_actuation();
        }
    }

    fn stored_actuation(&self, ui: &mut egui::Ui, table: &ActuationTable) {
        let lang = self.language;
        ui.label(&table.profile.name);
        let filter =
            self.profile.layout == Layout::IsoEs && !self.profile.selected_usages.is_empty();
        if self.profile.layout == Layout::IsoEs && !filter {
            ui.weak(lang.text(
                "Select magnetic keys in the diagram to edit their actuation distance.",
                "Selecciona teclas magnéticas en el dibujo para editar su distancia de actuación.",
            ));
        }
        let mut by_usage = BTreeMap::new();
        let mut technical = Vec::new();
        for entry in &table.entries {
            if let Some(usage) = iso_actuation_usage(entry.key_id) {
                by_usage.insert(usage, entry);
            } else {
                technical.push(entry);
            }
        }
        let visible: Vec<_> = keyboard::named_keys(Layout::IsoEs, lang)
            .into_iter()
            .filter(|(usage, _)| !filter || self.profile.selected_usages.contains(usage))
            .filter_map(|(usage, label)| Some((label, by_usage.get(&usage)?)))
            .collect();
        if visible.is_empty() {
            ui.weak(lang.text(
                "No magnetic keys to show for this selection.",
                "No hay teclas magnéticas que mostrar en esta selección.",
            ));
        } else {
            let groups = (ui.available_width() / 155.0) as usize;
            let groups = groups.clamp(1, 4);
            egui::Grid::new("stored_actuation")
                .num_columns(groups * 2)
                .spacing([12.0, 5.0])
                .striped(true)
                .show(ui, |ui| {
                    for row in visible.chunks(groups) {
                        for &(label, entry) in row {
                            ui.strong(label);
                            if entry.enabled {
                                ui.label(lang.distance(entry.tenths_mm));
                            } else {
                                ui.weak(lang.text("Disabled", "Desactivada"));
                            }
                        }
                        ui.end_row();
                    }
                });
        }
        if !technical.is_empty() {
            let title = lang.text(
                "Unmapped firmware records",
                "Registros de firmware sin asignar",
            );
            egui::CollapsingHeader::new(format!("{title} ({})", technical.len()))
                .id_salt(("unmapped_actuation", table.profile.slot))
                .show(ui, |ui| {
                    egui::Grid::new("unmapped_actuation_entries")
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong(lang.text("Firmware ID", "ID de firmware"));
                            ui.strong(lang.text("Enabled", "Activada"));
                            ui.strong(lang.text("Raw tenths of a mm", "Décimas de mm en bruto"));
                            ui.end_row();
                            for entry in technical {
                                ui.monospace(format!("0x{:02X}", entry.key_id));
                                ui.label(if entry.enabled {
                                    lang.text("Yes", "Sí")
                                } else {
                                    "No"
                                });
                                ui.monospace(entry.tenths_mm.to_string());
                                ui.end_row();
                            }
                        });
                });
        }
    }

    fn profiles(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let reveal = self.keyboard_profile_list(ui);
        self.onboard_slot_settings(ui, reveal);
        ui.add_space(12.0);
        egui::CollapsingHeader::new(
            lang.text("Local workspace profile", "Perfil local de trabajo"),
        )
        .id_salt("local-workspace-profile")
        .show(ui, |ui| self.local_workspace_profile(ui));
    }

    fn local_workspace_profile(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.weak(lang.text(
            "Save the layout, selected keys, RGB preview and an optional device snapshot.",
            "Guarda la distribución, la selección de teclas, la vista previa RGB y una instantánea opcional."
        ));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(lang.text("Name", "Nombre"));
            ui.text_edit_singleline(&mut self.profile.name);
        });
        ui.weak(if self.profile == self.saved {
            lang.text(
                "No pending local changes",
                "Perfil local sin cambios pendientes",
            )
        } else {
            lang.text(
                "Local changes waiting to be exported",
                "Cambios locales pendientes de exportar",
            )
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(lang.text("Export profile", "Exportar perfil"))
                .clicked()
            {
                self.file_action = Some(FileAction::ExportWorkspace);
            }
            if ui
                .add_enabled(
                    self.profile == self.saved,
                    egui::Button::new(lang.text("Open profile", "Abrir perfil")),
                )
                .on_disabled_hover_text(lang.text(
                    "Export or discard your pending local changes first.",
                    "Exporta o descarta los cambios locales pendientes primero.",
                ))
                .clicked()
            {
                self.file_action = Some(FileAction::OpenWorkspace);
            }
            if ui
                .add_enabled(
                    self.profile != self.saved,
                    egui::Button::new(
                        lang.text("Discard local changes", "Descartar cambios locales"),
                    ),
                )
                .clicked()
            {
                self.profile = self.saved.clone();
                self.rgb_selection.clear();
                self.workspace_file_notice = None;
                self.notice = Some(
                    lang.text("Local changes discarded", "Cambios locales descartados")
                        .into(),
                );
            }
            if let Some(notice) = &self.workspace_file_notice {
                ui.label(notice);
            }
        });
        if let Some(snapshot) = &self.profile.device_snapshot {
            ui.add_space(5.0);
            ui.weak(format!(
                "{} · FW {} · {}",
                lang.text("Saved snapshot", "Instantánea guardada"),
                snapshot.identity.firmware,
                snapshot.identity.region
            ));
        }
    }

    fn rgb(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        performance_ui::settings_card(ui, |ui| {
            if self.control_present() {
                self.rgb_usage(ui);
                ui.separator();
            }
            self.rgb_brightness(ui);
        });
        ui.add_space(12.0);
        performance_ui::settings_card(ui, |ui| {
            self.rgb_onboard(ui);
            if let Some(notice) = &self.notice {
                ui.label(notice);
            }
        });
        ui.add_space(12.0);
        egui::CollapsingHeader::new(lang.text("Local preview", "Vista previa local"))
            .id_salt("local-rgb-preview")
            .show(ui, |ui| self.rgb_preview(ui));
    }

    fn rgb_usage(&mut self, ui: &mut egui::Ui) {
        use worker::KeyboardLightingSource::{GameMode, Profile, Software, Unknown};

        let lang = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.strong(lang.text("Lighting in use", "Iluminación en uso"));
            match self.keyboard_lighting_source {
                Some(Profile(Some(slot))) => {
                    ui.label(profile_settings::slot_label(lang, &self.slots, slot));
                }
                Some(Profile(None)) => {
                    ui.label(
                        lang.text("Active onboard profile", "Perfil activo en memoria interna"),
                    );
                }
                Some(Software) => {
                    ui.label(lang.text(
                        "Software-controlled lighting",
                        "Iluminación controlada por software",
                    ));
                }
                Some(GameMode {
                    rgb,
                    brightness_tenths_percent,
                }) => {
                    ui.label(lang.text("Game Mode fixed color", "Color fijo de Modo Juego"));
                    let (swatch, _) =
                        ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    ui.painter().rect(
                        swatch,
                        3.0,
                        egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                        ui.visuals().widgets.inactive.bg_stroke,
                        egui::StrokeKind::Inside,
                    );
                    ui.monospace(crate::color_control::format_hex(rgb));
                    ui.weak(format!(
                        "{} · {}",
                        lang.text("Brightness", "Brillo"),
                        brightness_percentage(brightness_tenths_percent, lang),
                    ));
                }
                Some(Unknown) => {
                    ui.weak(lang.text("Source unavailable", "Origen sin confirmar"));
                }
                None => {
                    ui.weak(lang.text("Reading lighting…", "Leyendo iluminación…"));
                }
            }
            if ui
                .small_button(lang.text("Game Mode lighting…", "Iluminación de Modo Juego…"))
                .clicked()
            {
                self.select_page(Page::Performance);
                self.settings_anchor = Some(settings_search::SettingsAnchor::GameLighting);
                ui.ctx().request_repaint();
            }
        });
    }

    fn rgb_footer(&mut self, ui: &mut egui::Ui) {
        let Some(slot) = self.keyboard_review_slot() else {
            return;
        };
        let lang = self.language;
        let writing_slot = self
            .pending_lighting_write
            .as_ref()
            .map(|(_, expected)| expected.profile.slot);
        let saving = writing_slot == Some(slot);
        let feedback = self
            .lighting_write_feedback
            .as_ref()
            .filter(|(saved_slot, _)| *saved_slot == slot)
            .map(|(_, result)| result);
        let has_draft = self
            .lighting_editors
            .get(&slot)
            .is_some_and(profile_lighting::LightingEditors::has_draft);
        if !has_draft && feedback.is_none() && !saving {
            return;
        }
        let current = self
            .onboard_lighting
            .as_ref()
            .filter(|lighting| lighting.profile.slot == slot);
        let visibility = match self.keyboard_lighting_source {
            Some(worker::KeyboardLightingSource::Profile(Some(active))) if active != slot => {
                Some(match lang {
                    Language::English => format!("Activate slot {slot} to see its lighting."),
                    Language::Spanish => {
                        format!("Activa la ranura {slot} para ver su iluminación.")
                    }
                })
            }
            Some(worker::KeyboardLightingSource::GameMode { .. }) => Some(
                lang.text(
                    "Game Mode is displaying its fixed color.",
                    "Modo Juego está mostrando su color fijo.",
                )
                .to_owned(),
            ),
            _ => None,
        };
        let save_block = if saving {
            Some(lang.text(
                "Saving and verifying on the keyboard…",
                "Guardando y verificando en el teclado…",
            ))
        } else if !self.control_present() {
            Some(lang.text(
                "Reconnect the keyboard to save.",
                "Reconecta el teclado para guardar.",
            ))
        } else if self.edit_profile_slot() != Some(slot)
            || current.is_none()
            || !self.can_read_memory()
        {
            Some(lang.text(
                "Waiting for the lighting readout…",
                "Esperando la lectura de iluminación…",
            ))
        } else if self
            .lighting
            .is_none_or(|status| status.mode != LightingMode::Hardware)
        {
            Some(lang.text(
                "Switch to hardware mode to save.",
                "Activa el modo hardware para guardar.",
            ))
        } else {
            None
        };
        let action = egui::Panel::bottom("keyboard-rgb-actions")
            .resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(12))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(if has_draft {
                        lang.text("Lighting draft", "Borrador de iluminación")
                    } else {
                        lang.text("Onboard lighting", "Iluminación en memoria interna")
                    });
                    ui.weak(profile_settings::slot_label(lang, &self.slots, slot));
                    if saving {
                        ui.spinner();
                    }
                    if let Some(message) = &visibility {
                        ui.weak(message);
                    }
                });
                match feedback {
                    Some(Err(message)) => {
                        ui.colored_label(ui.visuals().error_fg_color, message);
                    }
                    Some(Ok(message)) if !has_draft => {
                        ui.label(message);
                    }
                    _ => {}
                }
                if saving
                    && !has_draft
                    && let Some(message) = save_block
                {
                    ui.weak(message);
                }
                self.lighting_editors
                    .get_mut(&slot)
                    .filter(|editor| editor.has_draft())
                    .and_then(|editor| editor.actions(ui, lang, current, save_block, saving))
            })
            .inner;
        if let Some(action) = action {
            self.start_lighting_command(action);
        }
    }

    fn start_lighting_command(&mut self, command: Command) -> bool {
        let pending = match &command {
            Command::SaveOnboardColor { expected, .. }
            | Command::SaveStaticLighting { expected, .. }
            | Command::CreateStaticLighting { expected, .. }
            | Command::SaveAnimatedLighting { expected, .. }
            | Command::ReplaceLightingPreset { expected, .. }
            | Command::RestoreLighting { expected, .. } => self
                .paired
                .clone()
                .map(|keyboard| (keyboard, expected.clone())),
            _ => None,
        };
        if !self.command(command) {
            return false;
        }
        self.memory_pending = true;
        if pending.is_some() {
            self.lighting_write_feedback = None;
            self.pending_lighting_write = pending;
        }
        true
    }

    fn rgb_brightness(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.horizontal_wrapped(|ui| {
            let label = ui.strong(lang.text("Keyboard brightness", "Brillo del teclado"));
            if self.take_settings_anchor(settings_search::SettingsAnchor::KeyboardBrightness) {
                label.scroll_to_me(Some(egui::Align::TOP));
            }
            if !self.control_present() {
                ui.weak(self.status());
            }
            if let Some(command) = keyboard_brightness_editor(
                ui,
                lang,
                self.lighting.filter(|_| self.control_present()),
                self.can_read_memory(),
                &mut self.lighting_brightness,
            ) && self.command(command)
            {
                self.memory_pending = true;
            }
            if ui
                .add_enabled(
                    self.can_read_memory(),
                    egui::Button::new(lang.text("Refresh", "Actualizar")),
                )
                .on_hover_text(lang.text("Read keyboard brightness", "Leer el brillo del teclado"))
                .clicked()
                && self.command(Command::ReadLighting)
            {
                self.memory_pending = true;
            }
            if self.memory_pending {
                ui.spinner();
            }
        });
    }

    fn rgb_preview(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.label(lang.text(
            "Per-key colors are preview only. Export a local profile to keep them.",
            "Los colores por tecla se aplican en pantalla. Exporta un perfil local para conservarlos.",
        ));
        ui.horizontal_wrapped(|ui| {
            if let Some(stored) = self
                .onboard_lighting
                .as_ref()
                .filter(|lighting| Some(lighting.profile.slot) == self.edit_profile_slot())
                .and_then(|lighting| {
                    lighting
                        .paintable_static_base()
                        .map(|layer| layer.rgb)
                        .or_else(|| lighting.editable_color().map(|color| color.color()))
                })
                && ui
                    .add_enabled(
                        stored != self.profile.rgb.color,
                        egui::Button::new(
                            lang.text("Copy saved base color", "Copiar color general guardado"),
                        ),
                    )
                    .clicked()
            {
                self.profile.rgb.color = stored;
            }
            let label = ui.label(lang.text("Base color", "Color general"));
            color_control::srgb(ui, lang, label.id, &mut self.profile.rgb.color);
            ui.add(
                egui::Slider::new(&mut self.profile.rgb.brightness, 0..=100)
                    .suffix("%")
                    .text(lang.text("Preview brightness", "Brillo de la vista previa")),
            );
            let mut layout = self.profile.layout;
            egui::ComboBox::from_id_salt("rgb_layout")
                .selected_text(lang.layout_label(layout))
                .show_ui(ui, |ui| {
                    for option in Layout::ALL {
                        ui.selectable_value(&mut layout, option, lang.layout_label(option));
                    }
                });
            self.choose_layout(layout);
        });
        let available = keyboard::rgb_preview_keys(self.profile.layout, lang);
        ui.horizontal_wrapped(|ui| {
            let selected = &mut self.rgb_selection;
            let label = ui.label(lang.text("Selection color", "Color de selección"));
            color_control::srgb(ui, lang, label.id, &mut self.rgb_brush);
            keyboard::selection_menu(
                ui,
                lang,
                selected,
                &available,
                lang.text(
                    "All lit keys and buttons",
                    "Todas las teclas y botones iluminados",
                ),
            );
            let button = format!(
                "{} ({})",
                lang.text("Paint in preview", "Pintar en vista previa"),
                selected.len()
            );
            if ui
                .add_enabled(!selected.is_empty(), egui::Button::new(button))
                .clicked()
            {
                self.profile
                    .rgb
                    .overrides
                    .extend(selected.iter().map(|&usage| (usage, self.rgb_brush)));
            }
            let has_overrides = selected
                .iter()
                .any(|key| self.profile.rgb.overrides.contains_key(key));
            if ui
                .add_enabled(
                    has_overrides,
                    egui::Button::new(lang.text("Use base color", "Usar color general")),
                )
                .clicked()
            {
                self.profile
                    .rgb
                    .overrides
                    .retain(|usage, _| !selected.contains(usage));
            }
            keyboard::clear_selection(ui, lang, selected);
        });
        ui.weak(lang.text(
            "Click a key or lit button to select it. Hold Ctrl or Shift to add more.",
            "Haz clic en una tecla o botón iluminado para seleccionarlo. Usa Ctrl o Mayús para añadir más.",
        ));
        ui.add_space(8.0);
        let accent = self.accent();
        Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(10)
            .corner_radius(9)
            .show(ui, |ui| {
                keyboard::show(
                    ui,
                    self.profile.layout,
                    &mut self.rgb_selection,
                    keyboard::View::Rgb {
                        preview: &self.profile.rgb,
                        paintable: None,
                        multi_select: false,
                    },
                    accent,
                    lang,
                );
            });
    }

    fn rgb_onboard(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let slot = self.edit_profile_slot();
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let heading =
                ui.heading(lang.text("Onboard lighting", "Iluminación en memoria interna"));
            if self.take_settings_anchor(settings_search::SettingsAnchor::KeyboardLighting) {
                heading.scroll_to_me(Some(egui::Align::TOP));
            }
            if let Some(slot) = slot {
                ui.weak(match lang {
                    Language::English => format!("Slot {slot}"),
                    Language::Spanish => format!("Ranura {slot}"),
                });
            }
            if let Some(slot) = slot
                && ui
                    .add_enabled(
                        self.can_read_memory(),
                        egui::Button::new(
                            lang.text("Refresh slot lighting", "Actualizar iluminación"),
                        ),
                    )
                    .clicked()
            {
                self.notice = None;
                action = Some(Command::ReadOnboardLighting(slot));
            }
        });
        if !self.control_present() {
            ui.weak(self.status());
            return;
        }
        let Some(slot) = slot else {
            ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            return;
        };
        let lighting = self
            .onboard_lighting
            .as_ref()
            .filter(|item| item.profile.slot == slot);
        let mut history_action = None;
        if let Some(lighting) = lighting {
            ui.add_space(8.0);
            let can_save = self.can_read_memory()
                && self
                    .lighting
                    .is_some_and(|status| status.mode == LightingMode::Hardware);
            if self
                .lighting
                .is_some_and(|status| status.mode != LightingMode::Hardware)
            {
                ui.weak(lang.text(
                    "Switch to hardware mode to save lighting to the slot.",
                    "Activa el modo hardware para guardar la iluminación en la ranura.",
                ));
            }
            let accent = self.accent();
            ui.push_id(slot, |ui| {
                let saving = self
                    .pending_lighting_write
                    .as_ref()
                    .is_some_and(|(_, expected)| expected.profile.slot == slot);
                ui.add_enabled_ui(!saving, |ui| {
                    self.lighting_editors
                        .entry(slot)
                        .or_default()
                        .edit(ui, lang, lighting, accent);
                });
            });
            if let Some(keyboard) = self.paired.as_ref() {
                history_action = self
                    .lighting_recovery_editor
                    .edit(ui, lang, keyboard, lighting, can_save);
            }
        } else if self.control_present() && self.memory_pending && self.notice.is_none() {
            ui.weak(lang.text("Reading saved lighting…", "Leyendo iluminación guardada…"));
        }
        if let Some(command) = history_action {
            if matches!(command, Command::ListLightingRecovery { .. }) {
                if !self.command(command) {
                    self.lighting_recovery_editor.loaded(Err(lang
                        .text(
                            "Could not start loading backups.",
                            "No se pudo iniciar la carga de las copias.",
                        )
                        .into()));
                }
            } else {
                action = Some(command);
            }
        }
        let now = Instant::now();
        let due = self.next_rgb_read.unwrap_or(now);
        if action.is_none() && self.can_read_memory() && self.page == Page::Rgb {
            if now < due {
                ui.ctx().request_repaint_after(due - now);
            } else if background_reads::allowed(ui.ctx(), self.next_rgb_read.is_some()) {
                action = Some(Command::ReadOnboardLighting(slot));
            }
        }
        if let Some(command) = action {
            let reading = matches!(command, Command::ReadOnboardLighting(_));
            if self.start_lighting_command(command) && reading {
                self.next_rgb_read = Some(now + DEVICE_REFRESH_INTERVAL);
            }
        }
    }

    fn diagnostics(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.horizontal(|ui| {
            ui.label(lang.text(
                "HID collections detected by Windows",
                "Colecciones HID detectadas por Windows",
            ));
            if ui
                .add_enabled(
                    !self.device_scan_pending,
                    egui::Button::new(lang.text("Rescan", "Volver a enumerar")),
                )
                .clicked()
            {
                self.scan_devices();
            }
        });
        if let Some(error) = &self.scan_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.interfaces.is_empty() {
            ui.weak(lang.text(
                "Connect the K70 PRO TKL by USB to see its collections.",
                "Conecta el K70 PRO TKL por USB para ver sus colecciones.",
            ));
            return;
        }
        egui::Grid::new("hid-interfaces")
            .striped(true)
            .show(ui, |ui| {
                for text in [
                    lang.text("Interface", "Interfaz"),
                    "Usage",
                    lang.text("Input", "Entrada"),
                    lang.text("Output", "Salida"),
                    "Feature",
                    lang.text("Role", "Función"),
                ] {
                    ui.strong(text);
                }
                ui.end_row();
                for row in &self.interfaces {
                    ui.monospace(
                        row.interface
                            .interface_number
                            .map_or_else(|| "—".into(), |n| format!("MI_{n:02X}")),
                    );
                    ui.monospace(format!(
                        "{:04X}:{:04X}",
                        row.interface.usage_page, row.interface.usage
                    ));
                    for value in [
                        row.caps.map(|c| c.input_bytes),
                        row.caps.map(|c| c.output_bytes),
                        row.caps.map(|c| c.feature_bytes),
                    ] {
                        ui.monospace(value.map_or_else(|| "—".into(), |n| n.to_string()));
                    }
                    if row.control {
                        ui.colored_label(self.accent(), "Control");
                    } else if let Some(error) = &row.error {
                        ui.label(
                            lang.text("Capabilities unavailable", "Capacidades no disponibles"),
                        )
                        .on_hover_text(error);
                    } else {
                        ui.weak(lang.text("Detected", "Detectada"));
                    }
                    ui.end_row();
                }
            });
        self.show_usb_connection(ui);
        self.show_sensor_calibration(ui);
    }

    fn show_usb_connection(&self, ui: &mut egui::Ui) {
        let Some(connection) = &self.usb_connection else {
            return;
        };
        let lang = self.language;
        let speed = peripherals::usb_speed_label(connection.speed, lang);
        ui.add_space(12.0);
        egui::CollapsingHeader::new(format!(
            "{} · {speed}",
            lang.text("USB connection", "Conexión USB")
        ))
        .id_salt("usb-connection")
        .show(ui, |ui| {
            egui::Grid::new("usb-interrupt-pipes")
                .striped(true)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    for label in [
                        "Endpoint",
                        lang.text("Transfer", "Transferencia"),
                        "bInterval",
                        lang.text("Advertised interval", "Intervalo anunciado"),
                        lang.text("Packet size", "Tamaño del paquete"),
                    ] {
                        ui.strong(label);
                    }
                    ui.end_row();
                    for pipe in &connection.pipes {
                        ui.monospace(format!("0x{:02X}", pipe.address));
                        ui.label(peripherals::usb_transfer_label(pipe.transfer, lang));
                        ui.monospace(pipe.interval.to_string());
                        let interval = pipe.advertised_interval_us(connection.speed);
                        ui.monospace(
                            interval.map_or_else(|| "—".into(), |micros| format!("{micros} µs")),
                        );
                        ui.monospace(format!("{} B", pipe.max_packet_bytes));
                        ui.end_row();
                    }
                });
        });
    }

    fn show_sensor_calibration(&self, ui: &mut egui::Ui) {
        let Some(result) = &self.sensor_calibration else {
            return;
        };
        let lang = self.language;
        ui.add_space(12.0);
        let sensors = match result {
            Ok(sensors) => sensors,
            Err(error) => {
                ui.weak(lang.text(
                    "Sensor calibration unavailable",
                    "Calibración magnética no disponible",
                ))
                .on_hover_text(error);
                return;
            }
        };
        let title = format!(
            "{} · {}",
            lang.text(
                "Magnetic sensor calibration",
                "Calibración de sensores magnéticos"
            ),
            sensors.len(),
        );
        egui::CollapsingHeader::new(title)
            .id_salt("magnetic-sensor-calibration")
            .show(ui, |ui| {
                let keys = keyboard::named_keys(self.profile.layout, lang);
                egui::Grid::new("magnetic-sensor-bounds")
                    .striped(true)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        for label in [
                            lang.text("Key", "Tecla"),
                            lang.text("Rest (ADC)", "Reposo (ADC)"),
                            lang.text("Bottom (ADC)", "Fondo (ADC)"),
                            lang.text("Span (ADC)", "Rango (ADC)"),
                        ] {
                            ui.strong(label);
                        }
                        ui.end_row();
                        for sensor in sensors {
                            let key = keys
                                .iter()
                                .find(|(usage, _)| *usage == sensor.usage)
                                .map_or_else(
                                    || format!("0x{:02X}", sensor.usage),
                                    |(_, name)| (*name).to_owned(),
                                );
                            ui.label(key);
                            ui.monospace(sensor.rest_adc.to_string());
                            ui.monospace(sensor.bottom_adc.to_string());
                            ui.monospace((sensor.bottom_adc - sensor.rest_adc).to_string());
                            ui.end_row();
                        }
                    });
            });
    }

    fn page_header(&mut self, ui: &mut egui::Ui, compact: bool) {
        let lang = self.language;
        let heading_size = if compact { 25.0 } else { 29.0 };
        let title = RichText::new(self.page.name(lang))
            .size(heading_size)
            .strong();
        if self.page.uses_keyboard_edit_profile() && self.paired.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.heading(title);
                ui.add_space(16.0);
                self.keyboard_profile_selector(ui);
            });
        } else if matches!(
            self.page,
            Page::MousePerformance | Page::MouseButtons | Page::MouseProfiles
        ) && self.mouse_profiles.is_some()
        {
            ui.horizontal_wrapped(|ui| {
                ui.heading(title);
                ui.add_space(16.0);
                self.mouse_profile_selector(ui);
            });
        } else {
            ui.heading(title);
        }
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        if self.take_settings_anchor(settings_search::SettingsAnchor::PageTop) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        match self.page {
            Page::Home => self.home(ui),
            Page::Actuation => self.actuation(ui),
            Page::Rapid => self.rapid_trigger_page(ui),
            Page::FlashTap => self.flash_tap_page(ui),
            Page::Rgb => self.rgb(ui),
            Page::Performance => self.performance(ui),
            Page::Mapping => self.assignments_page(ui),
            Page::Profiles => self.profiles(ui),
            Page::Diagnostics => self.diagnostics(ui),
            Page::MousePerformance | Page::MouseButtons | Page::MouseDeviceSettings => {
                self.peripheral_editor_page(ui, DeviceKind::Mouse)
            }
            Page::MouseProfiles => self.mouse_profiles_page(ui),
            Page::HeadsetAudio(_) => self.peripheral_editor_page(ui, DeviceKind::Headset),
        }
        if !matches!(self.page, Page::Actuation | Page::Rgb | Page::Performance)
            && let Some(notice) = &self.notice
        {
            ui.add_space(12.0);
            ui.label(notice);
        }
    }

    fn keyboard_profile_selector(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        if self.page == Page::Actuation && self.viewing_actuation_backup() {
            if let Some(view) = self.current_actuation_view() {
                let slot = view.backup.table().profile.slot;
                ui.label(match lang {
                    Language::English => format!("Previewing a backup of slot {slot}"),
                    Language::Spanish => format!("Vista previa de una copia de la ranura {slot}"),
                });
            }
            return;
        }
        let mut selection = self.keyboard_edit_slot;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Profile to edit", "Perfil que editar"));
            let slot_label = |slot| {
                let profile = profile_settings::slot_label(lang, &self.slots, slot);
                let pending = if self.page == Page::Home {
                    Page::for_device(HomeDevice::Keyboard)
                        .iter()
                        .any(|&page| self.has_keyboard_profile_draft(page, slot))
                } else {
                    self.has_keyboard_profile_draft(self.page, slot)
                };
                if pending {
                    format!("{} · {profile}", lang.text("Draft", "Borrador"))
                } else {
                    profile
                }
            };
            let selected_text = selection.map_or_else(
                || {
                    self.keyboard_review_slot().map_or_else(
                        || {
                            lang.text("Follow active profile", "Seguir el perfil activo")
                                .to_owned()
                        },
                        |slot| {
                            let status = if self.keyboard_active_slot.is_some() {
                                lang.text("Following", "Siguiendo")
                            } else {
                                lang.text("Last active", "Último perfil activo")
                            };
                            format!("{status} · {}", slot_label(slot))
                        },
                    )
                },
                slot_label,
            );
            ui.add_enabled_ui(!self.memory_pending && !self.pairing_pending, |ui| {
                egui::ComboBox::from_id_salt("keyboard-edit-profile")
                    .width(270.0)
                    .truncate()
                    .selected_text(&selected_text)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut selection,
                            None,
                            lang.text("Follow active profile", "Seguir el perfil activo"),
                        );
                        for slot in 1..=5 {
                            ui.selectable_value(&mut selection, Some(slot), slot_label(slot));
                        }
                    })
                    .response
                    .labelled_by(label.id)
                    .on_hover_text(format!(
                        "{selected_text}\n{}",
                        lang.text(
                            "Choose the slot that will receive your changes.",
                            "Elige la ranura que recibirá los cambios.",
                        )
                    ));
            });
        });
        if selection != self.keyboard_edit_slot {
            self.select_edit_profile(selection);
        }
    }

    fn has_keyboard_profile_draft(&self, page: Page, slot: u8) -> bool {
        match page {
            Page::Rgb => self
                .lighting_editors
                .get(&slot)
                .is_some_and(profile_lighting::LightingEditors::has_draft),
            Page::Actuation => {
                self.advanced_actuation_editor.has_draft(slot)
                    || self.has_primary_actuation_draft(slot)
            }
            Page::Rapid => self
                .rapid_trigger_editors
                .get(&slot)
                .is_some_and(rapid_trigger::RapidTriggerEditor::has_draft),
            Page::FlashTap => self.flash_tap_editor.has_draft(slot),
            Page::Mapping => self.assignment_editor.has_draft(slot),
            Page::Profiles => self.profile_settings_editor.has_draft(slot),
            _ => false,
        }
    }

    fn has_primary_actuation_draft(&self, slot: u8) -> bool {
        self.actuation_previews
            .get(&slot)
            .is_some_and(PrimaryActuationEditor::has_draft)
    }

    fn page_draft_hint(&self, page: Page) -> Option<String> {
        let (pending, slots) = self.page_drafts(page);
        draft_hint(self.language, pending, &slots)
    }

    fn page_drafts(&self, page: Page) -> (bool, Vec<u16>) {
        if page.uses_keyboard_edit_profile() {
            let pending = match page {
                Page::Actuation => self.backup_draft_pending(),
                Page::Rgb => self.lighting_brightness.is_some(),
                _ => false,
            };
            (
                pending,
                (1..=5)
                    .filter(|&slot| self.has_keyboard_profile_draft(page, slot))
                    .map(u16::from)
                    .collect(),
            )
        } else if page == Page::Performance {
            (
                self.performance_drafts.has_draft() || self.game_mode_drafts.has_draft(),
                Vec::new(),
            )
        } else {
            self.peripheral_editors.pending_for_page(page)
        }
    }
}

fn draft_hint(lang: Language, pending: bool, slots: &[u16]) -> Option<String> {
    let status = lang.text("Unapplied changes", "Cambios sin aplicar");
    match slots {
        [] => pending.then(|| status.to_owned()),
        [slot] => Some(format!("{status} · {} {slot}", lang.text("Slot", "Ranura"))),
        slots => {
            let slots = slots
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            Some(format!(
                "{status} · {} {slots}",
                lang.text("Slots", "Ranuras")
            ))
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        background_reads::observe_input(ctx);
        self.dark = ctx.theme() == egui::Theme::Dark;
        if self.appearance_dirty && !ctx.input(|input| input.pointer.primary_down()) {
            self.save_appearance();
        }
        self.events();
        self.review_close_request(ctx);
        self.show_file_dialog(frame);
        if !self.is_registered(self.home_device)
            && let Some(device) = HomeDevice::ALL
                .into_iter()
                .find(|&device| self.is_registered(device))
        {
            self.select_device(device);
        }
        self.poll_device_card(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.poll_settings_shortcut(ui.ctx());
        let compact = navigation::compact(ui.available_width());
        let header_margin = if compact { 10 } else { 16 };
        egui::Panel::top("device")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(header_margin),
            )
            .show(ui, |ui| self.header(ui, compact));
        self.navigation(ui, compact);
        let page_margin = if compact { 12 } else { 18 };
        egui::Panel::top("editor-heading")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin {
                        left: page_margin,
                        right: page_margin,
                        top: 10,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                self.page_header(ui, compact);
                ui.add_space(4.0);
                ui.separator();
            });
        if self.page == Page::Actuation {
            self.actuation_footer(ui);
        } else if self.page == Page::Rapid {
            self.rapid_trigger_footer(ui);
        } else if self.page == Page::FlashTap {
            self.flash_tap_footer(ui);
        } else if self.page == Page::Rgb {
            self.rgb_footer(ui);
        } else if self.page == Page::Mapping {
            self.assignments_footer(ui);
        } else if self.page == Page::Performance {
            self.game_mode_footer(ui);
        } else if self.page == Page::Profiles {
            self.profile_settings_footer(ui);
        } else if matches!(self.page, Page::MousePerformance | Page::MouseButtons) {
            self.mouse_settings_footer(ui);
        } else if let Page::HeadsetAudio(section) = self.page {
            self.headset_draft_footer(ui, section);
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(page_margin),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("page-content", self.home_device, self.page))
                    .show(ui, |ui| self.page(ui));
            });
        if self.draft_dialog.is_open() {
            self.drafts_dialog(ui.ctx());
        } else if self.add_device_open {
            self.add_device_dialog(ui.ctx());
        } else {
            self.settings_search_dialog(ui.ctx());
        }
        if self.file_action.is_some() {
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save_appearance();
    }
}

fn brightness_percentage(value: u16, lang: Language) -> String {
    if value.is_multiple_of(10) {
        format!("{}%", value / 10)
    } else {
        format!("{}{}{}%", value / 10, lang.text(".", ","), value % 10)
    }
}

fn keyboard_brightness_editor(
    ui: &mut egui::Ui,
    lang: Language,
    status: Option<LightingStatus>,
    editable: bool,
    draft: &mut Option<peripheral_editor::Draft<u16>>,
) -> Option<Command> {
    if let Some(status) = status {
        let mode = match status.mode {
            LightingMode::Hardware => lang.text("Hardware mode", "Modo hardware").to_owned(),
            LightingMode::Software => lang.text("Software mode", "Modo software").to_owned(),
            LightingMode::Other(code) => format!("{} {code}", lang.text("Mode", "Modo")),
        };
        let percent = brightness_percentage(status.brightness_tenths_percent, lang);
        ui.weak(format!(
            "{} {percent} · {mode}",
            lang.text("On keyboard", "En el teclado")
        ));
    }
    let Some(status) = status.filter(|status| status.mode == LightingMode::Hardware) else {
        if let Some(pending) = *draft {
            let percent = brightness_percentage(pending.value, lang);
            ui.label(format!(
                "{} · {percent}",
                lang.text("Pending brightness", "Brillo pendiente")
            ));
            if ui.button(lang.text("Discard", "Descartar")).clicked() {
                *draft = None;
            }
        }
        return None;
    };

    let saved = status.brightness_tenths_percent;
    let previous = draft.map_or(saved, |pending| pending.value);
    let mut value = previous;
    let editing = editable && draft.is_none_or(|pending| pending.expected == saved);
    if ui
        .add_enabled(
            editing,
            egui::Slider::new(&mut value, 0..=1000)
                .custom_formatter(move |value, _| brightness_percentage(value as u16, lang))
                .custom_parser(|value| {
                    let percent = value.trim().trim_end_matches('%').trim().replace(',', ".");
                    percent
                        .parse::<f64>()
                        .ok()
                        .filter(|value| (0.0..=100.0).contains(value))
                        .map(|value| (value * 10.0).round())
                }),
        )
        .changed()
    {
        *draft = (value != saved).then_some(peripheral_editor::Draft {
            expected: saved,
            value,
        });
    }
    let pending = (*draft)?;
    peripheral_editor::draft_actions(ui, lang, draft, saved, editable).then_some(
        Command::SetBrightness {
            expected: status,
            brightness: pending.value,
        },
    )
}

fn main() -> eframe::Result {
    corsair_hid::init_selective_discovery();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(format!(
                "SPM — Standalone Peripheral Manager · v{APP_VERSION}"
            ))
            .with_inner_size([1100., 650.])
            .with_min_inner_size([720., 475.]),
        ..Default::default()
    };
    eframe::run_native(
        "SPM",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

#[cfg(test)]
mod actuation_editor_tests {
    use super::*;
    use corsair_devices::{ActuationEntry, KNOWN_FIRMWARE, PID, VID, iso_actuation_key_id};

    #[test]
    fn brightness_draft_can_be_resumed_after_usb_reconnect_with_its_original_baseline() {
        let context = egui::Context::default();
        let reading = LightingStatus {
            brightness_tenths_percent: 800,
            mode: LightingMode::Hardware,
        };
        let mut draft = Some(peripheral_editor::Draft {
            expected: 800,
            value: 600,
        });
        let mut render = |status, events| {
            let mut command = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        command = keyboard_brightness_editor(
                            ui,
                            Language::Spanish,
                            status,
                            status.is_some(),
                            &mut draft,
                        );
                    });
                },
            );
            output.textures_delta.clear();
            (output.shapes, command)
        };
        let at = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let click = |pos| {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        let (offline, command) = render(None, vec![]);
        assert!(command.is_none());
        assert!(at(&offline, "Brillo pendiente · 60%").is_some());

        let changed = Some(LightingStatus {
            brightness_tenths_percent: 750,
            ..reading
        });
        let (stale, _) = render(changed, vec![]);
        let (_, command) = render(changed, click(at(&stale, "Aplicar").unwrap()));
        assert!(command.is_none());

        let (resumed, _) = render(Some(reading), vec![]);
        let (_, command) = render(Some(reading), click(at(&resumed, "Aplicar").unwrap()));
        assert!(
            matches!(command, Some(Command::SetBrightness { expected, brightness: 600 }) if expected == reading)
        );
    }

    #[test]
    fn file_preview_survives_switching_slots_and_a_later_hardware_read() {
        let backup = |slot| {
            ActuationBackup::new(
                corsair_devices::Identity {
                    vid: VID,
                    pid: PID,
                    firmware: KNOWN_FIRMWARE,
                    region: Region::Iso,
                },
                ActuationTable {
                    profile: ProfileSlot {
                        slot,
                        name: format!("Profile {slot}"),
                        descriptor_resource: 0x6d60,
                        primary_actuation_resource: 0x6d69,
                    },
                    entries: vec![ActuationEntry {
                        key_id: iso_actuation_key_id(0x1a).unwrap(),
                        enabled: true,
                        tenths_mm: 20,
                    }],
                },
            )
            .unwrap()
        };
        let mut sources = ActuationSources::default();
        sources.install(backup(3), ActuationSource::File);
        sources.install(backup(1), ActuationSource::Device);
        assert_eq!(
            sources
                .current(Some(1))
                .unwrap()
                .backup
                .table()
                .profile
                .slot,
            3
        );
        sources.preview_file = false;
        assert_eq!(
            sources
                .current(Some(1))
                .unwrap()
                .backup
                .table()
                .profile
                .slot,
            1
        );
        assert!(sources.current(Some(2)).is_none());
        sources.install(backup(2), ActuationSource::Device);
        sources.preview_file = true;
        assert_eq!(
            sources
                .current(Some(2))
                .unwrap()
                .backup
                .table()
                .profile
                .slot,
            3
        );
    }

    #[test]
    fn sidebar_draft_hint_reports_only_slots_with_unapplied_changes() {
        assert_eq!(draft_hint(Language::Spanish, false, &[]), None);
        assert_eq!(
            draft_hint(Language::Spanish, true, &[]).as_deref(),
            Some("Cambios sin aplicar")
        );
        assert_eq!(
            draft_hint(Language::Spanish, false, &[3]).as_deref(),
            Some("Cambios sin aplicar · Ranura 3")
        );
        assert_eq!(
            draft_hint(Language::English, false, &[1, 5]).as_deref(),
            Some("Unapplied changes · Slots 1, 5")
        );
    }
}

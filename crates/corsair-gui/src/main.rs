#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod keyboard;
mod language;
mod worker;

use corsair_devices::{
    APP_VERSION, ActuationTable, InterfaceReport, KeyTravel, ProfileSlot, Region,
    iso_actuation_usage,
};
use corsair_profiles::{DeviceSnapshot, Layout, WorkspaceProfile};
use eframe::egui::{self, Align, Color32, Frame, Layout as UiLayout, RichText};
use language::Language;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use worker::{Command, Event, Worker};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Actuation,
    Rapid,
    FlashTap,
    Rgb,
    Performance,
    Mapping,
    Profiles,
    Diagnostics,
}

impl Page {
    const ALL: [Self; 8] = [
        Self::Actuation,
        Self::Rapid,
        Self::FlashTap,
        Self::Rgb,
        Self::Performance,
        Self::Mapping,
        Self::Profiles,
        Self::Diagnostics,
    ];

    fn name(self, lang: Language) -> &'static str {
        match self {
            Self::Actuation => lang.text("Actuation", "Actuación"),
            Self::Rapid => "Rapid Trigger",
            Self::FlashTap => "FlashTap",
            Self::Rgb => lang.text("RGB Lighting", "Iluminación RGB"),
            Self::Performance => lang.text("Performance", "Rendimiento"),
            Self::Mapping => lang.text("Key Mapping", "Asignaciones"),
            Self::Profiles => lang.text("Profiles", "Perfiles"),
            Self::Diagnostics => lang.text("Diagnostics", "Diagnóstico"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Monitor {
    Off,
    Starting,
    On,
    Stopping,
}

struct App {
    page: Page,
    language: Language,
    profile: WorkspaceProfile,
    saved: WorkspaceProfile,
    profile_path: String,
    snapshot: Option<DeviceSnapshot>,
    worker: Worker,
    interfaces: Vec<InterfaceReport>,
    scan_error: Option<String>,
    notice: Option<String>,
    read_pending: bool,
    memory_pending: bool,
    slots: Vec<ProfileSlot>,
    slot: u8,
    actuation_table: Option<ActuationTable>,
    monitor: Monitor,
    samples: BTreeMap<u16, KeyTravel>,
    pressed: BTreeSet<u16>,
    dark: bool,
}

fn theme(ctx: &egui::Context, dark: bool) {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    if dark {
        visuals.panel_fill = Color32::from_rgb(16, 23, 31);
        visuals.window_fill = Color32::from_rgb(23, 33, 44);
        visuals.extreme_bg_color = Color32::from_rgb(12, 18, 24);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 44, 56);
        visuals.widgets.inactive.bg_stroke.color = Color32::from_rgb(46, 65, 79);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(45, 65, 78);
        visuals.selection.bg_fill = Color32::from_rgb(27, 72, 69);
        visuals.selection.stroke.color = Color32::from_rgb(120, 234, 207);
    } else {
        visuals.panel_fill = Color32::from_rgb(245, 248, 250);
        visuals.window_fill = Color32::WHITE;
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(232, 240, 245);
        visuals.widgets.inactive.bg_stroke.color = Color32::from_rgb(203, 219, 230);
        visuals.selection.bg_fill = Color32::from_rgb(184, 233, 218);
        visuals.selection.stroke.color = Color32::from_rgb(10, 105, 86);
    }
    ctx.set_visuals(visuals);
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        theme(ctx, true);
        let language = Language::load();
        let mut profile = WorkspaceProfile::default();
        profile.name = language.text("My profile", "Mi perfil").into();
        Self {
            page: Page::Actuation,
            language,
            saved: profile.clone(),
            profile,
            profile_path: "k70-profile.json".into(),
            snapshot: None,
            worker: Worker::spawn(ctx.clone()),
            interfaces: Vec::new(),
            scan_error: None,
            notice: None,
            read_pending: false,
            memory_pending: false,
            slots: Vec::new(),
            slot: 1,
            actuation_table: None,
            monitor: Monitor::Off,
            samples: BTreeMap::new(),
            pressed: BTreeSet::new(),
            dark: true,
        }
    }

    fn accent(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(117, 225, 195)
        } else {
            Color32::from_rgb(0, 104, 81)
        }
    }

    fn control_present(&self) -> bool {
        self.interfaces
            .iter()
            .filter(|interface| interface.control)
            .count()
            == 1
    }

    fn events(&mut self) {
        while let Ok(event) = self.worker.events.try_recv() {
            match event {
                Event::Usb(Ok(interfaces)) => {
                    let same_device = self
                        .interfaces
                        .iter()
                        .filter(|item| item.control)
                        .map(|item| &item.interface.path)
                        .eq(interfaces
                            .iter()
                            .filter(|item| item.control)
                            .map(|item| &item.interface.path));
                    if !same_device {
                        self.snapshot = None;
                        self.samples.clear();
                        self.pressed.clear();
                        self.slots.clear();
                        self.actuation_table = None;
                    }
                    self.scan_error = None;
                    self.interfaces = interfaces;
                }
                Event::Usb(Err(error)) => {
                    self.interfaces.clear();
                    self.snapshot = None;
                    self.pressed.clear();
                    self.slots.clear();
                    self.actuation_table = None;
                    self.scan_error = Some(error);
                }
                Event::Snapshot(result) => {
                    self.read_pending = false;
                    match result {
                        Ok(mut snapshot) => {
                            if self.monitor == Monitor::Starting
                                && let Some(previous) = &self.snapshot
                                && previous.identity == snapshot.identity
                            {
                                snapshot.polling_hz = previous.polling_hz;
                            }
                            self.snapshot = Some(snapshot);
                        }
                        Err(error) => {
                            self.snapshot = None;
                            self.notice = Some(error);
                        }
                    }
                }
                Event::ProfileSlots(result) => {
                    self.memory_pending = false;
                    match result {
                        Ok(slots) => self.slots = slots,
                        Err(error) => self.notice = Some(error),
                    }
                }
                Event::ActuationTable(result) => {
                    self.memory_pending = false;
                    match result {
                        Ok(table) => self.actuation_table = Some(table),
                        Err(error) => self.notice = Some(error),
                    }
                }
                Event::Notice(notice) => self.notice = Some(notice),
                Event::Monitoring(active) => {
                    self.monitor = if active { Monitor::On } else { Monitor::Off };
                    if !active {
                        self.samples.clear();
                        self.pressed.clear();
                    } else if let Some(snapshot) = &self.snapshot {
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
                }
                Event::Samples(samples) => {
                    self.samples = samples.into_iter().map(|item| (item.usage, item)).collect()
                }
                Event::Pressed(pressed) => self.pressed = pressed.into_iter().collect(),
            }
        }
    }

    fn set_layout(&mut self, layout: Layout) {
        if self.profile.layout != layout {
            self.profile.layout = layout;
            self.profile.selected_usages.clear();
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
            && self.monitor == Monitor::Off
            && !self.read_pending
            && !self.memory_pending
    }

    fn read(&mut self) {
        if self.command(Command::Read) {
            self.read_pending = true;
        }
    }

    fn status(&self) -> &'static str {
        if self.scan_error.is_some() {
            self.language.text("HID error", "Error HID")
        } else if self.interfaces.is_empty() {
            self.language.text("USB disconnected", "USB desconectado")
        } else if self.control_present() {
            self.language.text("USB connected", "USB conectado")
        } else {
            self.language
                .text("HID control unavailable", "Control HID no disponible")
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("CKSM").size(23.0).strong());
                    ui.weak("Corsair K70 PRO TKL Hall Effect");
                });
                ui.horizontal(|ui| {
                    let status = if self.control_present() {
                        RichText::new(self.status()).color(self.accent())
                    } else {
                        RichText::new(self.status()).weak()
                    };
                    ui.label(status);
                    ui.label("·");
                    if let Some(snapshot) = &self.snapshot {
                        ui.label(format!(
                            "FW {}  ·  {}",
                            snapshot.identity.firmware, snapshot.identity.region
                        ));
                    } else {
                        ui.weak(lang.text("Firmware pending", "Firmware pendiente de lectura"));
                    }
                });
            });
            ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("language")
                    .selected_text(lang.name())
                    .show_ui(ui, |ui| {
                        for language in Language::ALL {
                            ui.selectable_value(&mut self.language, language, language.name());
                        }
                    })
                    .response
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
                if ui
                    .button(if self.dark {
                        lang.text("Light theme", "Tema claro")
                    } else {
                        lang.text("Dark theme", "Tema oscuro")
                    })
                    .clicked()
                {
                    self.dark = !self.dark;
                    theme(ui.ctx(), self.dark);
                }
                if ui
                    .add_enabled(
                        self.control_present()
                            && !self.read_pending
                            && !self.memory_pending
                            && self.monitor == Monitor::Off,
                        egui::Button::new(if self.read_pending {
                            lang.text("Reading…", "Leyendo…")
                        } else {
                            lang.text("Read from Device", "Leer del teclado")
                        }),
                    )
                    .clicked()
                {
                    self.read();
                }
            });
        });
    }

    fn actuation(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.label(lang.text(
            "Travel and key presses",
            "Recorrido magnético y pulsaciones",
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            match self.monitor {
                Monitor::Off => {
                    let enable =
                        self.control_present() && !self.read_pending && !self.memory_pending;
                    if ui
                        .add_enabled(
                            enable,
                            egui::Button::new(lang.text("Start monitor", "Iniciar monitor")),
                        )
                        .clicked()
                        && self.command(Command::Start)
                    {
                        self.monitor = Monitor::Starting;
                    }
                }
                Monitor::On => {
                    if ui
                        .button(lang.text("Stop monitor", "Detener monitor"))
                        .clicked()
                        && self.command(Command::Stop)
                    {
                        self.monitor = Monitor::Stopping;
                    }
                }
                Monitor::Starting | Monitor::Stopping => {
                    ui.spinner();
                }
            }
            let mut layout = self.profile.layout;
            egui::ComboBox::from_id_salt("layout")
                .selected_text(lang.layout_label(layout))
                .show_ui(ui, |ui| {
                    for option in Layout::ALL {
                        ui.selectable_value(&mut layout, option, lang.layout_label(option));
                    }
                });
            self.set_layout(layout);
            ui.weak(format!(
                "{} {}",
                self.profile.selected_usages.len(),
                lang.text("selected", "seleccionadas")
            ));
            if ui
                .add_enabled(
                    !self.profile.selected_usages.is_empty(),
                    egui::Button::new(lang.text("Clear selection", "Limpiar selección")),
                )
                .clicked()
            {
                self.profile.selected_usages.clear();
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
        let accent = self.accent();
        ui.add_space(15.0);
        Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(10)
            .corner_radius(9)
            .show(ui, |ui| {
                keyboard::show(
                    ui,
                    self.profile.layout,
                    &mut self.profile.selected_usages,
                    travel,
                    pressed,
                    accent,
                    lang,
                );
            });
        ui.add_space(9.0);
        if self.monitor == Monitor::On && !matching_layout {
            ui.weak(lang.text(
                "Select the physical keyboard layout to see travel and key presses.",
                "Selecciona la distribución física del dispositivo para ver recorrido y pulsaciones.",
            ));
        } else {
            ui.weak(lang.text(
                "Hold Ctrl or Shift while clicking to select multiple keys.",
                "Pulsa Ctrl o Mayús al hacer clic para seleccionar varias teclas.",
            ));
        }
        if self.monitor == Monitor::On && matching_layout {
            ui.weak(lang.text(
                "The highlighted outline indicates a key press. The bar shows magnetic travel.",
                "El contorno iluminado indica pulsación. La barra muestra el recorrido magnético.",
            ));
        }
        if !self.profile.selected_usages.is_empty() && !travel.is_empty() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for (usage, label) in keyboard::named_keys(self.profile.layout, lang)
                    .into_iter()
                    .filter(|(usage, _)| self.profile.selected_usages.contains(usage))
                {
                    if let Some(sample) = travel.get(&usage) {
                        ui.label(format!("{label} · {}", lang.distance(sample.tenths_mm)));
                    } else {
                        ui.weak(format!(
                            "{label} · {}",
                            lang.text("no sensor", "sin sensor")
                        ));
                    }
                }
            });
        }
        ui.add_space(16.0);
        ui.separator();
        ui.label(RichText::new(lang.text("Stored actuation", "Actuación guardada")).strong());
        let slot_label = lang.text("Slot", "Ranura");
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.memory_pending, |ui| {
                egui::ComboBox::from_id_salt("actuation_slot")
                    .selected_text(format!("{slot_label} {}", self.slot))
                    .show_ui(ui, |ui| {
                        for slot in 1..=5 {
                            ui.selectable_value(
                                &mut self.slot,
                                slot,
                                format!("{slot_label} {slot}"),
                            );
                        }
                    });
            });
            if ui
                .add_enabled(
                    self.can_read_memory(),
                    egui::Button::new(lang.text("Read actuation", "Leer actuación")),
                )
                .clicked()
                && self.command(Command::ActuationTable(self.slot))
            {
                self.actuation_table = None;
                self.memory_pending = true;
            }
            if self.memory_pending {
                ui.spinner();
            } else if self.monitor != Monitor::Off {
                ui.weak(lang.text(
                    "Stop the monitor to read onboard memory.",
                    "Detén el monitor para consultar la memoria.",
                ));
            }
        });
        if let Some(table) = &self.actuation_table
            && table.profile.slot == self.slot
        {
            self.stored_actuation(ui, table);
        }
    }

    fn stored_actuation(&self, ui: &mut egui::Ui, table: &ActuationTable) {
        let lang = self.language;
        ui.label(&table.profile.name);
        let filter =
            self.profile.layout == Layout::IsoEs && !self.profile.selected_usages.is_empty();
        if self.profile.layout == Layout::IsoEs && !filter {
            ui.weak(lang.text(
                "Select keys in the diagram to narrow the results.",
                "Selecciona teclas en el dibujo para filtrar los resultados.",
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
        ui.label(lang.text("Local workspace profile", "Perfil local de trabajo"));
        ui.weak(lang.text("Save the layout, selected keys and an optional diagnostic snapshot.", "Guarda la distribución, la selección de teclas y una instantánea opcional de diagnóstico."));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(lang.text("Name", "Nombre"));
            ui.text_edit_singleline(&mut self.profile.name);
        });
        ui.horizontal(|ui| {
            ui.label(lang.text("JSON file", "Archivo JSON"));
            ui.add(egui::TextEdit::singleline(&mut self.profile_path).desired_width(360.0));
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
                .button(lang.text("Export Profile", "Exportar perfil"))
                .clicked()
            {
                if let Some(snapshot) = &self.snapshot {
                    self.profile.device_snapshot = Some(snapshot.clone());
                }
                match corsair_profiles::export(Path::new(self.profile_path.trim()), &self.profile) {
                    Ok(()) => {
                        self.saved = self.profile.clone();
                        self.notice =
                            Some(lang.text("Profile exported", "Perfil exportado").into());
                    }
                    Err(error) => self.notice = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(
                    self.profile == self.saved,
                    egui::Button::new(lang.text("Restore Backup", "Cargar copia")),
                )
                .on_disabled_hover_text(lang.text(
                    "Export or discard your pending local changes first.",
                    "Exporta o descarta los cambios locales pendientes primero.",
                ))
                .clicked()
            {
                match corsair_profiles::load(Path::new(self.profile_path.trim())) {
                    Ok(profile) => {
                        self.profile = profile.clone();
                        self.saved = profile;
                        self.notice = Some(
                            lang.text(
                                "Backup loaded into the local profile",
                                "Copia restaurada en el perfil local",
                            )
                            .into(),
                        );
                    }
                    Err(error) => self.notice = Some(error.to_string()),
                }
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
                self.notice = Some(
                    lang.text("Local changes discarded", "Cambios locales descartados")
                        .into(),
                );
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
        ui.add_space(24.0);
        ui.separator();
        ui.add_space(12.0);
        ui.label(RichText::new(lang.text("Onboard memory", "Memoria interna")).strong());
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.can_read_memory(),
                    egui::Button::new(lang.text("Read slots", "Leer ranuras")),
                )
                .clicked()
                && self.command(Command::ProfileSlots)
            {
                self.slots.clear();
                self.memory_pending = true;
            }
            if self.memory_pending {
                ui.spinner();
            } else if self.monitor != Monitor::Off {
                ui.weak(lang.text(
                    "Stop the monitor to read onboard memory.",
                    "Detén el monitor para consultar la memoria.",
                ));
            }
        });
        for slot in &self.slots {
            ui.label(format!("{} · {}", slot.slot, slot.name));
        }
    }

    fn performance(&self, ui: &mut egui::Ui) {
        let lang = self.language;
        let polling = self.snapshot.as_ref().and_then(|item| item.polling_hz);
        ui.label(format!(
            "{} · {}",
            lang.text("Configured polling rate", "Polling configurado"),
            polling.map_or_else(
                || lang.text("pending", "pendiente de lectura").into(),
                |hz| format!("{hz} Hz")
            )
        ));
        ui.weak(lang.text("Use Read from Device to check the configured rate. The keyboard supports up to 8000 Hz.", "Usa Leer del teclado para consultar el valor. El hardware admite hasta 8000 Hz."));
        ui.add_space(14.0);
        ui.weak(lang.text("Changing the polling rate, Game Mode and the Windows-key lock requires testing how they behave per profile.", "Cambiar la frecuencia, el modo Juego y el bloqueo de Win requiere verificar su efecto y alcance por perfil."));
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
                    self.monitor == Monitor::Off,
                    egui::Button::new(lang.text("Rescan", "Volver a enumerar")),
                )
                .clicked()
            {
                self.command(Command::Scan);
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
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.label(RichText::new(self.page.name(lang)).size(29.0).strong());
        ui.add_space(12.0);
        match self.page {
            Page::Actuation => self.actuation(ui),
            Page::Rapid => {
                ui.label(lang.text("Press, release, reset and Dual Actuation thresholds require iCUE captures and per-key testing.", "Los umbrales de pulsación, liberación, reset y Dual Actuation requieren capturas de iCUE y validación por tecla."));
            }
            Page::FlashTap => {
                ui.label(lang.text("Key pairs and SOCD priority require protocol validation for this firmware.", "El par de teclas y la prioridad SOCD requieren validar el protocolo de la versión de firmware."));
            }
            Page::Rgb => {
                ui.label(lang.text("Onboard effects require the memory save sequence. Software effects require the application to stream updates.", "Los efectos hardware necesitan la secuencia de guardado en memoria interna. Los efectos software requieren un flujo continuo de la aplicación."));
            }
            Page::Performance => self.performance(ui),
            Page::Mapping => {
                ui.label(lang.text("Key assignments and macros require captures to verify reads, writes and per-profile behavior.", "La asignación de teclas y macros requiere capturas para comprobar la lectura, la escritura y su efecto por perfil."));
            }
            Page::Profiles => self.profiles(ui),
            Page::Diagnostics => self.diagnostics(ui),
        }
        if let Some(notice) = &self.notice {
            ui.add_space(12.0);
            ui.label(notice);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        self.events();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::Panel::top("device")
            .resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(16))
            .show(ui, |ui| self.header(ui));
        let lang = self.language;
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(156.0)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(10))
            .show(ui, |ui| {
                for page in Page::ALL {
                    let button = egui::Button::selectable(self.page == page, page.name(lang));
                    if ui.add_sized([ui.available_width(), 31.0], button).clicked() {
                        self.page = page;
                    }
                }
            });
        egui::Panel::bottom("actions").resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.weak(lang.text("Read-only mode", "Modo de solo lectura"));
                    ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled(false, egui::Button::new(lang.text("Save to Device", "Guardar en el teclado")))
                            .on_disabled_hover_text(lang.text("Writing to onboard memory requires hardware validation.", "La escritura en memoria interna requiere validación física."));
                        ui.add_enabled(false, egui::Button::new(lang.text("Apply", "Aplicar")))
                            .on_disabled_hover_text(lang.text("Writing settings requires hardware validation for this firmware.", "La escritura de ajustes requiere validación física en este firmware."));
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(ui.visuals().panel_fill).inner_margin(18))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.page(ui));
            });
    }
}

fn main() -> eframe::Result {
    corsair_hid::init_selective_discovery();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title(format!(
                "CKSM — Corsair Keyboard Standalone Manager · v{APP_VERSION}"
            ))
            .with_inner_size([1100., 650.])
            .with_min_inner_size([720., 475.]),
        ..Default::default()
    };
    eframe::run_native(
        "CKSM",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

mod keyboard;
mod worker;

use corsair_devices::{
    APP_VERSION, ActuationTable, InterfaceReport, KeyTravel, ProfileSlot, Region,
};
use corsair_profiles::{DeviceSnapshot, Layout, WorkspaceProfile};
use eframe::egui::{self, Align, Color32, Frame, Layout as UiLayout, RichText};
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

    fn name(self) -> &'static str {
        match self {
            Self::Actuation => "Actuation",
            Self::Rapid => "Rapid Trigger",
            Self::FlashTap => "FlashTap",
            Self::Rgb => "RGB Lighting",
            Self::Performance => "Performance",
            Self::Mapping => "Key Mapping",
            Self::Profiles => "Profiles",
            Self::Diagnostics => "Diagnostics",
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
        let profile = WorkspaceProfile::default();
        Self {
            page: Page::Actuation,
            saved: profile.clone(),
            profile,
            profile_path: "perfil-k70.json".into(),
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
                        Ok(mut table) => {
                            table.entries.sort_unstable_by_key(|entry| entry.key_id);
                            self.actuation_table = Some(table);
                        }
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
            self.notice = Some("El trabajador HID se ha cerrado".into());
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
            "Error HID"
        } else if self.interfaces.is_empty() {
            "USB desconectado"
        } else if self.control_present() {
            "USB conectado"
        } else {
            "Control HID no disponible"
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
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
                        ui.weak("Firmware pendiente de lectura");
                    }
                });
            });
            ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(if self.dark {
                        "Tema claro"
                    } else {
                        "Tema oscuro"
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
                            "Leyendo…"
                        } else {
                            "Read from Device"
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
        ui.label("Recorrido magnético y pulsaciones");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            match self.monitor {
                Monitor::Off => {
                    let enable =
                        self.control_present() && !self.read_pending && !self.memory_pending;
                    if ui
                        .add_enabled(enable, egui::Button::new("Iniciar monitor"))
                        .clicked()
                        && self.command(Command::Start)
                    {
                        self.monitor = Monitor::Starting;
                    }
                }
                Monitor::On => {
                    if ui.button("Detener monitor").clicked() && self.command(Command::Stop) {
                        self.monitor = Monitor::Stopping;
                    }
                }
                Monitor::Starting | Monitor::Stopping => {
                    ui.spinner();
                }
            }
            let mut layout = self.profile.layout;
            egui::ComboBox::from_id_salt("layout")
                .selected_text(layout.label())
                .show_ui(ui, |ui| {
                    for option in Layout::ALL {
                        ui.selectable_value(&mut layout, option, option.label());
                    }
                });
            self.set_layout(layout);
            ui.weak(format!(
                "{} seleccionadas",
                self.profile.selected_usages.len()
            ));
            if ui
                .add_enabled(
                    !self.profile.selected_usages.is_empty(),
                    egui::Button::new("Limpiar selección"),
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
                );
            });
        ui.add_space(9.0);
        if self.monitor == Monitor::On && !matching_layout {
            ui.weak(
                "Selecciona la distribución física del dispositivo para ver recorrido y pulsaciones.",
            );
        } else {
            ui.weak("Pulsa Ctrl o Mayús al hacer clic para seleccionar varias teclas.");
        }
        if self.monitor == Monitor::On && matching_layout {
            ui.weak(
                "El contorno iluminado indica pulsación. La barra muestra el recorrido magnético.",
            );
        }
        if !self.profile.selected_usages.is_empty() && !travel.is_empty() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for usage in &self.profile.selected_usages {
                    if let Some(sample) = travel.get(usage) {
                        ui.label(format!(
                            "0x{usage:02X}  ·  {:.1} mm",
                            f32::from(sample.tenths_mm) / 10.0
                        ));
                    } else {
                        ui.weak(format!("0x{usage:02X}  ·  sin sensor"));
                    }
                }
            });
        }
        ui.add_space(16.0);
        ui.separator();
        ui.label(RichText::new("Actuación guardada").strong());
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.memory_pending, |ui| {
                egui::ComboBox::from_id_salt("actuation_slot")
                    .selected_text(format!("Ranura {}", self.slot))
                    .show_ui(ui, |ui| {
                        for slot in 1..=5 {
                            ui.selectable_value(&mut self.slot, slot, format!("Ranura {slot}"));
                        }
                    });
            });
            if ui
                .add_enabled(self.can_read_memory(), egui::Button::new("Leer actuación"))
                .clicked()
                && self.command(Command::ActuationTable(self.slot))
            {
                self.actuation_table = None;
                self.memory_pending = true;
            }
            if self.memory_pending {
                ui.spinner();
            } else if self.monitor != Monitor::Off {
                ui.weak("Detén el monitor para consultar la memoria.");
            }
        });
        if let Some(table) = &self.actuation_table
            && table.profile.slot == self.slot
        {
            ui.label(&table.profile.name);
            egui::Grid::new("stored_actuation")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("ID de tecla");
                    ui.strong("Actuación");
                    ui.end_row();
                    for entry in &table.entries {
                        let label = if entry.key_id == 0x1a {
                            "W · 0x1A".into()
                        } else {
                            format!("0x{:02X}", entry.key_id)
                        };
                        ui.label(label);
                        if entry.enabled {
                            ui.label(format!("{:.1} mm", f32::from(entry.tenths_mm) / 10.0));
                        } else {
                            ui.weak("Desactivada");
                        }
                        ui.end_row();
                    }
                });
        }
    }

    fn profiles(&mut self, ui: &mut egui::Ui) {
        ui.label("Perfil local de trabajo");
        ui.weak("Guarda la distribución, la selección de teclas y una instantánea opcional de diagnóstico.");
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label("Nombre");
            ui.text_edit_singleline(&mut self.profile.name);
        });
        ui.horizontal(|ui| {
            ui.label("Archivo JSON");
            ui.add(egui::TextEdit::singleline(&mut self.profile_path).desired_width(360.0));
        });
        ui.weak(if self.profile == self.saved {
            "Perfil local sin cambios pendientes"
        } else {
            "Cambios locales pendientes de exportar"
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Export Profile").clicked() {
                if let Some(snapshot) = &self.snapshot {
                    self.profile.device_snapshot = Some(snapshot.clone());
                }
                match corsair_profiles::export(Path::new(self.profile_path.trim()), &self.profile) {
                    Ok(()) => {
                        self.saved = self.profile.clone();
                        self.notice = Some("Perfil exportado".into());
                    }
                    Err(error) => self.notice = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(
                    self.profile == self.saved,
                    egui::Button::new("Restore Backup"),
                )
                .on_disabled_hover_text(
                    "Exporta o descarta los cambios locales pendientes primero.",
                )
                .clicked()
            {
                match corsair_profiles::load(Path::new(self.profile_path.trim())) {
                    Ok(profile) => {
                        self.profile = profile.clone();
                        self.saved = profile;
                        self.notice = Some("Copia restaurada en el perfil local".into());
                    }
                    Err(error) => self.notice = Some(error.to_string()),
                }
            }
            if ui
                .add_enabled(
                    self.profile != self.saved,
                    egui::Button::new("Descartar cambios locales"),
                )
                .clicked()
            {
                self.profile = self.saved.clone();
                self.notice = Some("Cambios locales descartados".into());
            }
        });
        if let Some(snapshot) = &self.profile.device_snapshot {
            ui.add_space(5.0);
            ui.weak(format!(
                "Instantánea guardada: FW {} · {}",
                snapshot.identity.firmware, snapshot.identity.region
            ));
        }
        ui.add_space(24.0);
        ui.separator();
        ui.add_space(12.0);
        ui.label(RichText::new("Memoria interna").strong());
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.can_read_memory(), egui::Button::new("Leer ranuras"))
                .clicked()
                && self.command(Command::ProfileSlots)
            {
                self.slots.clear();
                self.memory_pending = true;
            }
            if self.memory_pending {
                ui.spinner();
            } else if self.monitor != Monitor::Off {
                ui.weak("Detén el monitor para consultar la memoria.");
            }
        });
        for slot in &self.slots {
            ui.label(format!("{} · {}", slot.slot, slot.name));
        }
    }

    fn performance(&self, ui: &mut egui::Ui) {
        let polling = self.snapshot.as_ref().and_then(|item| item.polling_hz);
        ui.label(format!(
            "Polling configurado: {}",
            polling.map_or_else(|| "pendiente de lectura".into(), |hz| format!("{hz} Hz"))
        ));
        ui.weak("Usa Read from Device para consultar el valor. El hardware admite hasta 8000 Hz.");
        ui.add_space(14.0);
        ui.weak("Cambiar la frecuencia, Game Mode y el bloqueo de Win requiere verificar su efecto y alcance por perfil.");
    }

    fn diagnostics(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Colecciones HID detectadas por Windows");
            if ui
                .add_enabled(
                    self.monitor == Monitor::Off,
                    egui::Button::new("Volver a enumerar"),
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
            ui.weak("Conecta el K70 PRO TKL por USB para ver sus colecciones.");
            return;
        }
        egui::Grid::new("hid-interfaces")
            .striped(true)
            .show(ui, |ui| {
                for text in [
                    "Interfaz", "Usage", "Entrada", "Salida", "Feature", "Función",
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
                        ui.label("Caps no disponibles").on_hover_text(error);
                    } else {
                        ui.weak("Enumerada");
                    }
                    ui.end_row();
                }
            });
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(self.page.name()).size(29.0).strong());
        ui.add_space(12.0);
        match self.page {
            Page::Actuation => self.actuation(ui),
            Page::Rapid => {
                ui.label("Los umbrales de pulsación, liberación, reset y Dual Actuation requieren capturas de iCUE y validación por tecla.");
            }
            Page::FlashTap => {
                ui.label("El par de teclas y la prioridad SOCD requieren validar el protocolo de la versión de firmware.");
            }
            Page::Rgb => {
                ui.label("Los efectos hardware necesitan la secuencia de guardado en memoria interna. Los efectos software requieren un flujo continuo de la aplicación.");
            }
            Page::Performance => self.performance(ui),
            Page::Mapping => {
                ui.label("La asignación de teclas y macros requiere capturas para comprobar la lectura, la escritura y su efecto por perfil.");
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
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(156.0)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(10))
            .show(ui, |ui| {
                for page in Page::ALL {
                    let button = egui::Button::selectable(self.page == page, page.name());
                    if ui.add_sized([ui.available_width(), 31.0], button).clicked() {
                        self.page = page;
                    }
                }
            });
        egui::Panel::bottom("actions").resizable(false)
            .frame(Frame::new().fill(ui.visuals().window_fill).inner_margin(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.weak("Modo de solo lectura");
                    ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled(false, egui::Button::new("Save to Device"))
                            .on_disabled_hover_text("La escritura en memoria interna requiere validación física.");
                        ui.add_enabled(false, egui::Button::new("Apply"))
                            .on_disabled_hover_text("La escritura de ajustes requiere validación física en este firmware.");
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

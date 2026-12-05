use crate::{
    App, Page,
    language::Language,
    mouse_profile_editor::MouseSection,
    performance_ui::settings_card,
    peripheral_editor::MouseDraftContext,
    peripherals::{DeviceKind, MouseProfileSlot, MouseProfiles, Peripheral},
    profile_settings::slot_label,
    ui_preferences,
    worker::Command,
};
use corsair_devices::{
    FlashTapPriority, FlashTapStatus, KeyboardId, LightingMode, MODEL, PID, VID,
};
use corsair_profiles::Layout;
use eframe::egui::{self, Color32, RichText, Stroke};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

mod shortcuts;

const SELECTED_DEVICE_FILE: &str = "selected-device.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeDevice {
    #[default]
    Keyboard,
    Mouse,
    Headset,
}

impl HomeDevice {
    pub(super) const ALL: [Self; 3] = [Self::Keyboard, Self::Mouse, Self::Headset];

    pub(super) fn preferred() -> Self {
        ui_preferences::folder()
            .and_then(|folder| ui_preferences::read(&folder.join(SELECTED_DEVICE_FILE)))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub(super) fn save_selection(self) -> io::Result<()> {
        ui_preferences::write(&ui_preferences::folder()?, SELECTED_DEVICE_FILE, &self)
    }

    pub(super) fn registered_selection(
        self,
        mut registered: impl FnMut(Self) -> bool,
    ) -> Option<Self> {
        std::iter::once(self)
            .chain(Self::ALL)
            .find(|&device| registered(device))
    }

    fn label(self) -> &'static str {
        match self {
            Self::Keyboard => "K70 PRO TKL",
            Self::Mouse => "PRO X SUPERLIGHT 2",
            Self::Headset => "ASTRO A50 (Gen 5)",
        }
    }

    pub(super) fn kind(self) -> Option<DeviceKind> {
        match self {
            Self::Keyboard => None,
            Self::Mouse => Some(DeviceKind::Mouse),
            Self::Headset => Some(DeviceKind::Headset),
        }
    }
}

pub struct DeviceImages {
    logo: Option<DeviceImage>,
    keyboard: Option<DeviceImage>,
    mouse: Option<DeviceImage>,
    headset: Option<DeviceImage>,
}

struct DeviceImage {
    texture: egui::TextureHandle,
    thumbnail_uv: egui::Rect,
}

const FULL_IMAGE: egui::Rect = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));

impl DeviceImages {
    pub fn load(ctx: &egui::Context) -> Self {
        Self {
            logo: load_image(ctx, "spm-logo", include_bytes!("../assets/spm-logo.png")),
            keyboard: load_image(
                ctx,
                "k70-pro-tkl",
                include_bytes!("../assets/k70-pro-tkl.png"),
            ),
            mouse: load_image(
                ctx,
                "pro-x-superlight-2",
                include_bytes!("../assets/pro-x-superlight-2.png"),
            ),
            headset: load_image(
                ctx,
                "astro-a50-gen-5",
                include_bytes!("../assets/astro-a50-gen-5.png"),
            ),
        }
    }

    fn get(&self, device: HomeDevice) -> Option<&DeviceImage> {
        match device {
            HomeDevice::Keyboard => self.keyboard.as_ref(),
            HomeDevice::Mouse => self.mouse.as_ref(),
            HomeDevice::Headset => self.headset.as_ref(),
        }
    }

    fn paint_row_art(
        &self,
        ui: &egui::Ui,
        device: HomeDevice,
        row: egui::Rect,
        trailing_padding: f32,
    ) -> egui::Rect {
        let thumbnail = egui::Rect::from_center_size(
            egui::pos2(row.left() + 34.0, row.center().y),
            egui::vec2(52.0, 33.0),
        );
        ui.painter()
            .rect_filled(thumbnail, 5.0, ui.visuals().extreme_bg_color);
        if let Some(image) = self.get(device) {
            paint_texture(
                ui,
                &image.texture,
                thumbnail.shrink(3.0),
                image.thumbnail_uv,
                Color32::WHITE,
            );
        }
        egui::Rect::from_min_max(
            egui::pos2(row.left() + 70.0, row.top()),
            egui::pos2(row.right() - trailing_padding, row.bottom()),
        )
    }
}

fn load_image(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<DeviceImage> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let texture = ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    Some(DeviceImage {
        texture,
        thumbnail_uv: thumbnail_uv(&image),
    })
}

fn thumbnail_uv(image: &image::RgbaImage) -> egui::Rect {
    let (width, height) = image.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (x, y, _) in image
        .enumerate_pixels()
        .filter(|(_, _, rgba)| rgba[3] >= 64)
    {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    if right <= left || bottom <= top {
        return FULL_IMAGE;
    }
    let padding = (right - left).max(bottom - top).div_ceil(40);
    let horizontal = padding.min(left).min(width - right);
    let vertical = padding.min(top).min(height - bottom);
    egui::Rect::from_min_max(
        egui::pos2(
            (left - horizontal) as f32 / width as f32,
            (top - vertical) as f32 / height as f32,
        ),
        egui::pos2(
            (right + horizontal) as f32 / width as f32,
            (bottom + vertical) as f32 / height as f32,
        ),
    )
}

fn image_size(texture: &egui::TextureHandle, uv: egui::Rect) -> egui::Vec2 {
    let size = texture.size_vec2();
    egui::vec2(size.x * uv.width(), size.y * uv.height())
}

fn paint_texture(
    ui: &egui::Ui,
    texture: &egui::TextureHandle,
    bounds: egui::Rect,
    uv: egui::Rect,
    tint: Color32,
) {
    let original = image_size(texture, uv);
    let scale = (bounds.width() / original.x).min(bounds.height() / original.y);
    ui.painter().image(
        texture.id(),
        egui::Rect::from_center_size(bounds.center(), original * scale),
        uv,
        tint,
    );
}

fn paint_device_text(ui: &egui::Ui, row: egui::Rect, lines: impl IntoIterator<Item = RichText>) {
    let lines: Vec<_> = lines
        .into_iter()
        .map(|line| {
            egui::WidgetText::from(line).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                row.width().max(0.0),
                egui::TextStyle::Body,
            )
        })
        .collect();
    let height = lines.iter().map(|line| line.size().y).sum::<f32>();
    let mut y = row.center().y - height / 2.0;
    for line in lines {
        let height = line.size().y;
        ui.painter()
            .galley(egui::pos2(row.left(), y), line, ui.visuals().text_color());
        y += height;
    }
}

const MAX_ACTIVE_PROFILE_WIDTH: f32 = 360.0;

fn banner_picker_bounds(
    bounds: egui::Rect,
    show_profile: bool,
) -> (egui::Rect, Option<egui::Rect>) {
    let gap = 8.0;
    let profile_width = if show_profile {
        (bounds.width() - 282.0 - gap).clamp(0.0, MAX_ACTIVE_PROFILE_WIDTH)
    } else {
        0.0
    };
    let selector_width = if profile_width > 0.0 {
        (bounds.width() - profile_width - gap).min(316.0)
    } else {
        bounds.width().min(332.0)
    };
    let selector =
        egui::Rect::from_min_size(bounds.min, egui::vec2(selector_width, bounds.height()));
    let profile = (profile_width > 0.0).then(|| {
        egui::Rect::from_min_size(
            egui::pos2(selector.right() + gap, bounds.top()),
            egui::vec2(profile_width, bounds.height()),
        )
    });
    (selector, profile)
}

pub(super) fn stacked_profile_width(ui: &egui::Ui) -> f32 {
    ui.available_width().min(MAX_ACTIVE_PROFILE_WIDTH)
}

fn device_card_body(
    ui: &mut egui::Ui,
    art: impl FnOnce(&mut egui::Ui, bool),
    details: impl FnOnce(&mut egui::Ui),
) {
    let width = ui.available_width();
    if width >= 710.0 {
        ui.columns(2, |columns| {
            art(&mut columns[0], false);
            details(&mut columns[1]);
        });
    } else if width >= 550.0 {
        ui.horizontal_top(|ui| {
            let artwork_width = (width * 0.38).floor();
            ui.allocate_ui(egui::vec2(artwork_width, 0.0), |ui| {
                ui.set_width(artwork_width);
                art(ui, true);
            });
            ui.add_space(8.0);
            ui.vertical(details);
        });
    } else {
        details(ui);
        ui.add_space(12.0);
        art(ui, true);
    }
}

fn device_art(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>, compact: bool) {
    let background = if ui.visuals().dark_mode {
        Color32::from_rgb(12, 21, 32)
    } else {
        Color32::from_rgb(223, 233, 242)
    };
    egui::Frame::new()
        .fill(background)
        .corner_radius(10)
        .inner_margin(14)
        .show(ui, |ui| {
            let width = ui.available_width().max(1.0);
            let height = if compact {
                (width * 0.60).clamp(100.0, 136.0)
            } else {
                (width * 0.60).clamp(125.0, 245.0)
            };
            let (bounds, _) =
                ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
            if let Some(texture) = texture {
                paint_texture(ui, texture, bounds, FULL_IMAGE, Color32::WHITE);
            }
        });
}

pub(super) fn reading_grid(
    ui: &mut egui::Ui,
    id: &str,
    lang: Language,
    readings: &[crate::Reading],
) {
    let width = ui.available_width();
    let label_width = (width * 0.40).clamp(110.0, 208.0);
    let value_width = (width - label_width - 16.0).max(64.0);
    egui::Grid::new(id).spacing([16.0, 7.0]).show(ui, |ui| {
        for reading in readings {
            for (width, text) in [
                (
                    label_width,
                    RichText::new(lang.text(reading.english, reading.spanish)).weak(),
                ),
                (value_width, RichText::new(reading.value(lang))),
            ] {
                let galley = egui::WidgetText::from(text).into_galley(
                    ui,
                    Some(egui::TextWrapMode::Wrap),
                    width,
                    egui::TextStyle::Body,
                );
                let height = galley.size().y;
                ui.allocate_ui_with_layout(
                    egui::vec2(width, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_size(egui::vec2(width, height));
                        ui.add(egui::Label::new(galley));
                    },
                );
            }
            ui.end_row();
        }
    });
}

impl App {
    pub(super) fn is_registered(&self, device: HomeDevice) -> bool {
        device.kind().map_or_else(
            || self.paired.is_some(),
            |kind| self.peripherals.registered(kind).is_some(),
        )
    }

    pub(crate) fn home(&mut self, ui: &mut egui::Ui) {
        self.device_selector(ui);
        ui.add_space(12.0);
        if !self.is_registered(self.home_device) {
            ui.label(self.language.text(
                "Add a supported peripheral to get started.",
                "Agrega un periférico compatible para empezar.",
            ));
            return;
        }
        let dark = ui.visuals().dark_mode;
        let card = if dark {
            Color32::from_rgb(25, 36, 47)
        } else {
            Color32::from_rgb(250, 252, 254)
        };
        let frame = egui::Frame::new()
            .fill(card)
            .stroke(Stroke::new(
                1.0,
                ui.visuals().widgets.inactive.bg_stroke.color,
            ))
            .corner_radius(14)
            .inner_margin(20);
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let texture = self
                .home_images
                .get(self.home_device)
                .map(|image| image.texture.clone());
            device_card_body(
                ui,
                |ui, compact| device_art(ui, texture.as_ref(), compact),
                |ui| self.device_details(ui),
            );
            self.home_card_profiles(ui);
        });
        if self.home_settings_shortcuts(ui) {
            return;
        }
        self.device_information(ui);
    }

    fn home_card_profiles(&mut self, ui: &mut egui::Ui) {
        if self.home_device == HomeDevice::Headset
            || (self.home_device == HomeDevice::Mouse && self.mouse_profiles.is_none())
        {
            return;
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            self.onboard_profile_selector(ui, false);
            match self.home_device {
                HomeDevice::Keyboard => self.keyboard_profile_selector(ui),
                HomeDevice::Mouse => self.mouse_profile_selector(ui),
                HomeDevice::Headset => {}
            }
        });
    }

    fn device_information(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let device = self.home_device;
        ui.add_space(12.0);
        let keyboard_details;
        let details = if let Some(kind) = device.kind() {
            self.peripheral_details.get(&kind).map(Vec::as_slice)
        } else {
            keyboard_details = self.keyboard_card_readings();
            (!keyboard_details.is_empty()).then_some(keyboard_details.as_slice())
        };
        if details.is_some() || device == HomeDevice::Headset {
            let response = egui::CollapsingHeader::new(
                lang.text("Device details", "Detalles del dispositivo"),
            )
            .id_salt(("reported-device-details", device.label()))
            .show(ui, |ui| {
                if let Some(details) = details {
                    reading_grid(ui, "reported-parameters", lang, details);
                } else {
                    self.headset_details_status(ui);
                }
            });
            if device == HomeDevice::Headset && self.page == Page::Home {
                self.set_headset_details_open(response.openness > 0.0, ui.ctx());
            }
        }
        egui::CollapsingHeader::new(
            lang.text("Model specifications", "Especificaciones del modelo"),
        )
        .id_salt(("published-device-specifications", device.label()))
        .show(ui, |ui| {
            let (specs, source) =
                crate::specifications::published(device, self.peripherals.mouse_model(), lang);
            reading_grid(ui, "published-parameters", lang, &specs);
            ui.add_space(6.0);
            ui.hyperlink_to(
                lang.text("Manufacturer specifications", "Ficha del fabricante"),
                source,
            );
        });
    }

    fn keyboard_card_readings(&self) -> Vec<crate::Reading> {
        let mut details = Vec::new();
        if let Some(key) = &self.paired
            && let Some(control) = self
                .interfaces
                .iter()
                .find(|row| row.control && key.matches(&row.interface))
        {
            details.push(crate::Reading::new(
                "USB descriptor release",
                "Revisión del descriptor USB",
                format!("0x{:04X}", control.interface.usb_release),
            ));
        }
        if let Some(version) = &self.keyboard_bootloader {
            details.push(crate::Reading::new(
                "Bootloader version",
                "Versión del cargador de arranque",
                version,
            ));
        }
        if let Some(status) = self.performance {
            let state = |enabled| {
                if enabled {
                    ("On", "Activado")
                } else {
                    ("Off", "Desactivado")
                }
            };
            for (english, spanish, enabled) in [
                ("Game Mode", "Modo Juego", status.game_mode),
                (
                    "Windows key lock",
                    "Bloqueo de tecla Windows",
                    status.win_lock,
                ),
                (
                    "Game polling override",
                    "Sondeo independiente en Modo Juego",
                    status.game_polling_override,
                ),
            ] {
                let (en, es) = state(enabled);
                details.push(crate::Reading::localized(english, spanish, en, es));
            }
            for (english, spanish, hz) in [
                (
                    "Effective polling",
                    "Sondeo efectivo",
                    status.active_polling_hz(),
                ),
                (
                    "Game Mode polling",
                    "Sondeo de Modo Juego",
                    status.game_polling_hz,
                ),
                (
                    "Reported polling limit",
                    "Límite de sondeo devuelto",
                    status.max_polling_hz,
                ),
            ] {
                details.push(crate::Reading::new(english, spanish, format!("{hz} Hz")));
            }
            details.push(crate::Reading::new(
                "Shortcut mask",
                "Máscara de atajos",
                format!("0x{:02X}", status.shortcut_mask),
            ));
        }
        if let Some(lighting) = self.lighting {
            let lang = self.language;
            details.push(crate::Reading::new(
                "Brightness",
                "Brillo",
                crate::brightness_percentage(lighting.brightness_tenths_percent, lang),
            ));
            let mode = match lighting.mode {
                LightingMode::Hardware => "Hardware".into(),
                LightingMode::Software => "Software".into(),
                LightingMode::Other(code) => format!("0x{code:X}"),
            };
            details.push(crate::Reading::new("Control mode", "Modo de control", mode));
        }
        details.extend(self.flash_tap_readings());
        details
    }

    fn flash_tap_readings(&self) -> Vec<crate::Reading> {
        self.flash_tap.map_or_else(Vec::new, |status| {
            flash_tap_readings(status, self.profile.layout, self.language)
        })
    }

    fn device_selector(&mut self, ui: &mut egui::Ui) {
        let compact = ui.available_width() < 790.0;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for device in HomeDevice::ALL {
                if !self.is_registered(device) {
                    continue;
                }
                let name = self.device_name(device);
                let caption = if compact {
                    match device {
                        HomeDevice::Keyboard => "K70 PRO TKL",
                        HomeDevice::Mouse
                            if self.peripherals.mouse_model()
                                == Some(Peripheral::SuperlightDexUsb) =>
                        {
                            "Superlight 2 DEX"
                        }
                        HomeDevice::Mouse => "Superlight 2",
                        HomeDevice::Headset => "ASTRO A50 (Gen 5)",
                    }
                } else {
                    name
                };
                let label = ui.painter().layout_no_wrap(
                    caption.to_owned(),
                    egui::TextStyle::Button.resolve(ui.style()),
                    Color32::PLACEHOLDER,
                );
                let (row, response) = ui.allocate_exact_size(
                    egui::vec2(
                        (label.size().x + 80.0).max(if compact { 136.0 } else { 186.0 }),
                        if compact { 40.0 } else { 48.0 },
                    ),
                    egui::Sense::click(),
                );
                let selected = device == self.home_device;
                let visuals = ui.style().interact_selectable(&response, selected);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                });
                ui.painter().rect(
                    row,
                    visuals.corner_radius,
                    visuals.weak_bg_fill,
                    visuals.bg_stroke,
                    egui::StrokeKind::Inside,
                );
                let text_bounds = self.home_images.paint_row_art(ui, device, row, 8.0);
                let label_pos = egui::pos2(
                    text_bounds.left(),
                    text_bounds.center().y - label.size().y / 2.0,
                );
                ui.painter().galley(label_pos, label, visuals.text_color());
                if response.on_hover_text(name).clicked() {
                    self.select_device(device);
                    ui.ctx().request_repaint();
                }
            }
            if ui
                .add(
                    egui::Button::new(self.language.text("+ Add device", "+ Agregar dispositivo"))
                        .min_size(if compact {
                            egui::vec2(114.0, 40.0)
                        } else {
                            egui::vec2(160.0, 48.0)
                        }),
                )
                .clicked()
            {
                self.add_device_open = true;
                self.scan_devices();
            }
        });
    }

    pub(super) fn scan_devices(&mut self) {
        if !self.device_scan_pending && self.command(Command::Scan) {
            self.device_scan_pending = true;
        }
    }

    pub(super) fn add_device_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.language;
        let dialog = egui::Modal::new(egui::Id::unique("add-supported-device")).show(ctx, |ui| {
            ui.set_min_width(350.0);
            ui.heading(lang.text("Add device", "Agregar dispositivo"));
            ui.label(lang.text(
                "Connect a supported device by USB or through its receiver.",
                "Conecta un dispositivo compatible por USB o mediante su receptor.",
            ));
            ui.weak("Corsair K70 PRO TKL · PRO X SUPERLIGHT 2 / DEX · ASTRO A50 (Gen 5)");
            ui.add_space(8.0);

            if self.device_scan_pending {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(lang.text("Scanning for devices…", "Buscando dispositivos…"));
                });
            } else {
                self.pairing_results(ui);
            }

            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.device_scan_pending
                            && !self.pairing_pending
                            && self.peripheral_pending.is_none(),
                        egui::Button::new(lang.text("Scan", "Escanear")),
                    )
                    .clicked()
                {
                    self.scan_devices();
                }
                if ui.button(lang.text("Close", "Cerrar")).clicked() {
                    self.add_device_open = false;
                }
            });
        });
        if dialog.should_close() {
            self.add_device_open = false;
        }
    }

    fn pairing_results(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let mut have_results = false;
        for device in HomeDevice::ALL {
            if self.is_registered(device) {
                continue;
            }
            if let Some(kind) = device.kind() {
                if self.peripheral_scan_error.is_some() || !self.peripherals.detected(kind) {
                    continue;
                }
                have_results = true;
                ui.strong(self.device_name(device));
                self.register_peripheral(ui, kind);
                if let Some(error) = self.peripheral_errors.get(&kind) {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.add_space(8.0);
            } else if self.scan_error.is_none() && !self.interfaces.is_empty() {
                have_results = true;
                ui.strong(MODEL);
                self.pair_keyboard(ui);
                ui.add_space(8.0);
            }
        }
        if !have_results {
            ui.label(lang.text(
                "No new supported devices found.",
                "No se encontraron dispositivos compatibles nuevos.",
            ));
        }
        if self.pairing_pending || self.peripheral_pending.is_some() {
            ui.spinner();
        }
        for error in [&self.scan_error, &self.peripheral_scan_error, &self.notice]
            .into_iter()
            .flatten()
        {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn device_details(&mut self, ui: &mut egui::Ui) {
        let Some(kind) = self.home_device.kind() else {
            self.keyboard_details(ui);
            return;
        };

        let lang = self.language;
        ui.label(
            RichText::new(self.device_name(self.home_device))
                .size(24.0)
                .strong(),
        );
        ui.weak("Logitech G");

        let registered = self.peripherals.registered(kind).cloned();
        let online = self.peripherals.connected(kind);
        let status = RichText::new(self.peripheral_status(kind));
        ui.label(if online {
            status.color(self.accent())
        } else {
            status
        });
        ui.add_space(12.0);

        if let Some(device) = registered {
            if let Some(transport) = Peripheral::from_pid(device.pid) {
                ui.weak(format!(
                    "{} · USB {:04X}:{:04X}",
                    transport_label(lang, transport),
                    Peripheral::LOGITECH_VID,
                    device.pid
                ));
            }
            let identity = device
                .unit_id
                .as_deref()
                .and_then(corsair_hid::UsbSerial::parse)
                .unwrap_or(device.serial);
            ui.weak(format!(
                "{} · {}",
                lang.text("Unit ID", "ID de unidad"),
                identity.masked()
            ));
            ui.add_space(10.0);
            if ui
                .add_enabled(
                    self.peripheral_pending.is_none(),
                    egui::Button::new(lang.text("Forget device", "Desvincular")),
                )
                .clicked()
                && self.command(Command::ForgetPeripheral(kind))
            {
                self.peripheral_readings.remove(&kind);
                self.peripheral_details.remove(&kind);
                self.peripheral_errors.remove(&kind);
                self.peripheral_pending = Some(kind);
            }
        }
        self.show_peripheral_readings(ui, kind);
    }

    pub(super) fn device_name(&self, device: HomeDevice) -> &'static str {
        match device {
            HomeDevice::Keyboard => MODEL,
            HomeDevice::Mouse
                if self.peripherals.mouse_model() == Some(Peripheral::SuperlightDexUsb) =>
            {
                "PRO X SUPERLIGHT 2 DEX"
            }
            _ => device.label(),
        }
    }

    pub(super) fn peripheral_status(&self, kind: DeviceKind) -> &'static str {
        let lang = self.language;
        let registered = self.peripherals.registered(kind).is_some();
        if registered && !self.peripheral_connections_known {
            return if self.peripheral_scan_error.is_some() {
                lang.text(
                    "Registered · connection check unavailable",
                    "Registrado · comprobación de conexión no disponible",
                )
            } else {
                lang.text(
                    "Registered · checking connection…",
                    "Registrado · comprobando conexión…",
                )
            };
        }
        if kind == DeviceKind::Mouse && self.peripherals.waiting_for_wireless_mouse() {
            return lang.text(
                "Receiver connected · waiting for mouse",
                "Receptor conectado · esperando ratón",
            );
        }
        let online = self.peripherals.connected(kind);
        if kind == DeviceKind::Headset && registered && online {
            return lang.text(
                "Registered · base station connected",
                "Registrado · base conectada",
            );
        }
        match (registered, online, self.peripherals.detected(kind)) {
            (true, true, _) => lang.text("Registered and connected", "Registrado y conectado"),
            (true, false, _) => lang.text("Registered · disconnected", "Registrado · desconectado"),
            (false, _, true) => lang.text("Detected · unregistered", "Detectado · sin registrar"),
            (false, _, false) => lang.text("USB disconnected", "USB desconectado"),
        }
    }

    pub(super) fn peripheral_connection_hint(&self, kind: DeviceKind) -> &'static str {
        if !self.peripheral_connections_known {
            if self.peripheral_scan_error.is_some() {
                self.language.text(
                    "Scan for the device again in Devices.",
                    "Vuelve a escanear en Dispositivos.",
                )
            } else {
                self.language.text(
                    "Controls will be available when SPM verifies the connection.",
                    "Los controles estarán disponibles cuando SPM verifique la conexión.",
                )
            }
        } else if kind == DeviceKind::Mouse && self.peripherals.waiting_for_wireless_mouse() {
            self.language.text(
                "Move the mouse to wake it. The controls will appear when it responds.",
                "Mueve el ratón para despertarlo. Los controles aparecerán cuando responda.",
            )
        } else {
            self.language.text(
                "Reconnect the registered device to load its controls.",
                "Vuelve a conectar el dispositivo registrado para cargar sus controles.",
            )
        }
    }

    pub(super) fn show_peripheral_readings(&self, ui: &mut egui::Ui, kind: DeviceKind) {
        let lang = self.language;
        let online = self.peripherals.connected(kind);
        if online && let Some(readings) = self.peripheral_readings.get(&kind) {
            if readings.is_empty() {
                ui.weak(lang.text(
                    "The device returned no supported values.",
                    "El dispositivo no devolvió valores compatibles.",
                ));
            } else {
                ui.add_space(12.0);
                reading_grid(ui, "logitech-parameter-values", lang, readings);
            }
        }
        if self.peripheral_pending == Some(kind) {
            ui.spinner();
        }
        if let Some(error) = self.peripheral_errors.get(&kind) {
            ui.weak(error);
        }
    }

    pub(super) fn peripheral_settings_page(&self, ui: &mut egui::Ui, kind: DeviceKind) {
        self.show_peripheral_readings(ui, kind);
        if self.peripherals.connected(kind)
            && let Some(details) = self.peripheral_details.get(&kind)
        {
            ui.add_space(12.0);
            ui.separator();
            reading_grid(ui, "peripheral-settings-details", self.language, details);
        }
    }

    pub(super) fn headset_eq_details(
        &self,
        ui: &mut egui::Ui,
        values: &crate::peripherals::AstroSettings,
    ) {
        let lang = self.language;
        ui.add_space(12.0);
        egui::CollapsingHeader::new(lang.text(
            "Equalizer slots on the A50",
            "Ranuras de ecualización de los A50",
        ))
        .id_salt("headset-eq-onboard-slots")
        .show(ui, |ui| {
            let slots = values.describe_eq_slots();
            reading_grid(ui, "active-eq-matches", lang, &slots.matches);
            ui.add_space(6.0);
            for (id, name, readings) in [
                (
                    "headphone-eq-slots",
                    lang.text(
                        "Stored headphone EQ curves",
                        "Curvas guardadas de auriculares",
                    ),
                    &slots.headphones,
                ),
                (
                    "microphone-eq-slots",
                    lang.text(
                        "Stored microphone EQ curves",
                        "Curvas guardadas del micrófono",
                    ),
                    &slots.microphone,
                ),
            ] {
                if !readings.is_empty() {
                    egui::CollapsingHeader::new(name)
                        .id_salt(id)
                        .show(ui, |ui| {
                            reading_grid(ui, id, lang, readings);
                        });
                }
            }
        });
    }

    pub(super) fn headset_details_status(&self, ui: &mut egui::Ui) {
        let lang = self.language;
        if !self.peripherals.connected(DeviceKind::Headset) {
            ui.weak(lang.text(
                "Connect the A50 base to read its details.",
                "Conecta la base A50 para leer sus detalles.",
            ));
        } else {
            ui.weak(lang.text(
                "Reading device details…",
                "Leyendo detalles del dispositivo…",
            ));
        }
    }

    fn register_peripheral(&mut self, ui: &mut egui::Ui, kind: DeviceKind) {
        let lang = self.language;
        let candidates: Vec<_> = self
            .peripherals
            .candidates
            .iter()
            .filter(|candidate| candidate.transport.kind() == kind)
            .cloned()
            .collect();
        if candidates.is_empty() {
            if self.peripherals.detected(kind) {
                ui.weak(lang.text(
                    "Registration requires a verifiable unique ID from this connection.",
                    "El registro requiere un identificador único verificable en esta conexión.",
                ));
            }
            return;
        }

        let idle = self.peripheral_pending.is_none() && !self.pairing_pending;
        let describe = |candidate: &crate::peripherals::Connection| {
            let transport = transport_label(lang, candidate.transport);
            if let Some(serial) = &candidate.serial {
                format!("{transport} · {}", serial.masked())
            } else {
                transport.to_owned()
            }
        };
        ui.add_enabled_ui(idle, |ui| {
            if candidates.len() > 1 {
                egui::ComboBox::from_id_salt("logitech-registration-target")
                    .selected_text(
                        self.peripheral_choice
                            .as_ref()
                            .filter(|item| candidates.contains(item))
                            .map(describe)
                            .unwrap_or_else(|| {
                                lang.text("Select a unit", "Selecciona una unidad").into()
                            }),
                    )
                    .show_ui(ui, |ui| {
                        for candidate in &candidates {
                            ui.selectable_value(
                                &mut self.peripheral_choice,
                                Some(candidate.clone()),
                                describe(candidate),
                            );
                        }
                    });
            } else if let Some(candidate) = candidates.first() {
                ui.weak(describe(candidate));
            }
            let selected = if candidates.len() == 1 {
                candidates.first()
            } else {
                self.peripheral_choice
                    .as_ref()
                    .filter(|item| candidates.contains(item))
            };
            if ui
                .add_enabled(
                    selected.is_some(),
                    egui::Button::new(lang.text("Pair in SPM", "Vincular en SPM")),
                )
                .clicked()
                && let Some(selected) = selected.cloned()
                && self.command(Command::RegisterPeripheral(selected))
            {
                self.peripheral_errors.remove(&kind);
                self.peripheral_pending = Some(kind);
            }
        });
    }

    pub(super) fn header_logo(&self, ui: &egui::Ui, bounds: egui::Rect) {
        if let Some(logo) = &self.home_images.logo {
            paint_texture(ui, &logo.texture, bounds, FULL_IMAGE, self.accent());
        } else {
            ui.painter().text(
                bounds.center(),
                egui::Align2::CENTER_CENTER,
                "SPM",
                egui::FontId::proportional(23.0),
                ui.visuals().text_color(),
            );
        }
        ui.interact(bounds, ui.scope_id().with("spm-logo"), egui::Sense::hover())
            .on_hover_text("SPM — Standalone Peripheral Manager");
    }

    pub(super) fn has_active_profile_selector(&self) -> bool {
        self.page != Page::Home
            && match self.home_device {
                HomeDevice::Keyboard => self.keyboard_active_slot.is_some(),
                HomeDevice::Mouse => self.mouse_profiles.is_some(),
                HomeDevice::Headset => false,
            }
    }

    pub(super) fn selected_device_banner(
        &mut self,
        ui: &mut egui::Ui,
        bounds: egui::Rect,
        inline_profile: bool,
    ) {
        let lang = self.language;
        if !self.is_registered(self.home_device) {
            ui.painter().text(
                bounds.left_center(),
                egui::Align2::LEFT_CENTER,
                lang.text("No registered devices", "Sin dispositivos registrados"),
                egui::FontId::proportional(14.0),
                ui.visuals().weak_text_color(),
            );
            return;
        }
        let has_profile = inline_profile && self.has_active_profile_selector();
        let (selector, profile_bounds) = banner_picker_bounds(bounds, has_profile);
        let name = self.device_name(self.home_device);
        let (status, detail) = self.header_device_details();
        let response = ui
            .interact(
                selector,
                ui.scope_id().with("registered-devices"),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(lang.text(
                "Select a registered device",
                "Selecciona un dispositivo registrado",
            ));
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(
                egui::Role::ComboBox,
                true,
                lang.text("Selected device", "Dispositivo seleccionado"),
            );
            info.current_text_value = Some(format!("{name} · {status}"));
            info
        });
        let visuals = ui.style().interact(&response);
        ui.painter().rect(
            selector,
            8.0,
            visuals.weak_bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let arrow = egui::pos2(selector.right() - 14.0, selector.center().y);
        ui.painter().add(egui::Shape::line(
            vec![
                arrow + egui::vec2(-4.0, -2.0),
                arrow + egui::vec2(0.0, 2.0),
                arrow + egui::vec2(4.0, -2.0),
            ],
            Stroke::new(1.5, ui.visuals().text_color()),
        ));
        let text_bounds = self
            .home_images
            .paint_row_art(ui, self.home_device, selector, 29.0);
        paint_device_text(
            ui,
            text_bounds,
            [
                Some(RichText::new(name).size(15.0).strong()),
                Some(RichText::new(status).size(12.0).weak()),
                detail.map(|detail| RichText::new(detail).size(11.0).weak()),
            ]
            .into_iter()
            .flatten(),
        );
        if let Some(profile_bounds) = profile_bounds {
            let mut profile_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("header-device-profile")
                    .max_rect(profile_bounds)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            self.onboard_profile_selector(&mut profile_ui, true);
        }
        egui::Popup::menu(&response)
            .width(selector.width().max(260.0))
            .show(|ui| {
                for device in HomeDevice::ALL {
                    if !self.is_registered(device) {
                        continue;
                    }
                    let status = device
                        .kind()
                        .map_or_else(|| self.status(), |kind| self.peripheral_status(kind));
                    let name = self.device_name(device);
                    let selected = device == self.home_device;
                    let (row, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 46.0),
                        egui::Sense::click(),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::ListBoxOption,
                            true,
                            selected,
                            format!("{name} · {status}"),
                        )
                    });
                    let visuals = ui.style().interact(&response);
                    if selected || response.hovered() || response.has_focus() {
                        let fill = if selected {
                            ui.visuals().selection.bg_fill
                        } else {
                            visuals.weak_bg_fill
                        };
                        ui.painter().rect_filled(row, 6.0, fill);
                    }
                    let text_bounds = self.home_images.paint_row_art(ui, device, row, 29.0);
                    paint_device_text(
                        ui,
                        text_bounds,
                        [
                            RichText::new(name).size(14.0).strong(),
                            RichText::new(status).size(12.0).weak(),
                        ],
                    );
                    if selected {
                        let center = egui::pos2(row.right() - 14.0, row.center().y);
                        ui.painter().add(egui::Shape::line(
                            vec![
                                center + egui::vec2(-4.0, 0.0),
                                center + egui::vec2(-1.0, 3.0),
                                center + egui::vec2(5.0, -4.0),
                            ],
                            Stroke::new(1.5, self.accent()),
                        ));
                    }
                    if response.clicked() {
                        self.select_device(device);
                        ui.close();
                    }
                }
            });
    }

    fn header_device_details(&self) -> (&'static str, Option<String>) {
        if let Some(kind) = self.home_device.kind() {
            let detail = self
                .peripheral_readings
                .get(&kind)
                .and_then(|values| values.first())
                .map(|reading| {
                    format!(
                        "{} · {}",
                        self.language.text(reading.english, reading.spanish),
                        reading.value(self.language)
                    )
                });
            (self.peripheral_status(kind), detail)
        } else {
            let detail = self.snapshot.as_ref().map(|snapshot| {
                let identity = &snapshot.identity;
                let polling = snapshot
                    .polling_hz
                    .map_or_else(String::new, |hz| format!(" · {hz} Hz"));
                format!("FW {} · {}{polling}", identity.firmware, identity.region)
            });
            (self.status(), detail)
        }
    }

    pub(super) fn onboard_profile_selector(&mut self, ui: &mut egui::Ui, compact: bool) {
        let lang = self.language;
        let label = lang.text("Active profile", "Perfil activo");
        let width = if compact {
            stacked_profile_width(ui)
        } else {
            205.0
        };
        match self.home_device {
            HomeDevice::Keyboard => {
                let Some(active) = self.keyboard_active_slot else {
                    return;
                };
                let mut selected = active;
                let slot_name = |slot| slot_label(lang, &self.slots, slot);
                let active_name = slot_name(active);
                let can_select = self.keyboard_profile_activation_available();
                let mut draw = |ui: &mut egui::Ui| {
                    let title = ui.label(label);
                    ui.add_enabled_ui(can_select, |ui| {
                        egui::ComboBox::from_id_salt("keyboard-active-profile")
                            .width(width)
                            .truncate()
                            .selected_text(&active_name)
                            .show_ui(ui, |ui| {
                                for slot in 1..=5 {
                                    ui.selectable_value(&mut selected, slot, slot_name(slot));
                                }
                            })
                            .response
                            .labelled_by(title.id)
                            .on_hover_text(&active_name)
                            .on_disabled_hover_text(format!(
                                "{active_name}\n{}",
                                lang.text(
                                    "Profile selection requires the keyboard's hardware mode.",
                                    "La selección de perfil requiere el modo hardware del teclado.",
                                )
                            ));
                    });
                };
                if compact {
                    ui.vertical(draw);
                } else {
                    draw(ui);
                }
                if selected != active {
                    self.activate_keyboard_profile(selected);
                }
            }
            HomeDevice::Mouse => {
                let Some(profiles) = &self.mouse_profiles else {
                    return;
                };
                let active = profiles.active;
                let mut selected = active;
                let active_name = self.mouse_profile_label(active);
                let can_select = self.peripheral_pending.is_none()
                    && self.peripherals.connected(DeviceKind::Mouse)
                    && !profiles.available.is_empty();
                let mut draw = |ui: &mut egui::Ui| {
                    let title = ui.label(label);
                    ui.add_enabled_ui(can_select, |ui| {
                        egui::ComboBox::from_id_salt("mouse-active-profile")
                            .width(width)
                            .truncate()
                            .selected_text(&active_name)
                            .show_ui(ui, |ui| {
                                for &slot in &profiles.available {
                                    ui.selectable_value(
                                        &mut selected,
                                        slot,
                                        self.mouse_profile_label(slot),
                                    );
                                }
                            })
                            .response
                            .labelled_by(title.id)
                            .on_hover_text(&active_name)
                            .on_disabled_hover_text(&active_name);
                    });
                };
                if compact {
                    ui.vertical(draw);
                } else {
                    draw(ui);
                }
                if selected != active {
                    self.activate_mouse_profile(selected);
                }
            }
            HomeDevice::Headset => {}
        }
    }

    pub(super) fn mouse_profile_label(&self, sector: u16) -> String {
        let name = self
            .mouse_profile_memory
            .as_ref()
            .and_then(|memory| memory.name(sector));
        mouse_profile_label(self.language, sector, name)
    }

    pub(super) fn mouse_profile_to_edit(&self) -> Option<u16> {
        self.mouse_edit_sector
            .or_else(|| self.mouse_profiles.as_ref().map(|profiles| profiles.active))
    }

    fn activate_mouse_profile(&mut self, target: u16) {
        let kind = DeviceKind::Mouse;
        if self.peripheral_pending.is_some() || !self.peripherals.connected(kind) {
            return;
        }
        let Some((profiles, device)) = self
            .mouse_profiles
            .as_ref()
            .zip(self.peripherals.registered(kind))
        else {
            return;
        };
        if target != profiles.active
            && profiles.available.contains(&target)
            && self.command(Command::SelectMouseProfile {
                device: device.clone(),
                expected: profiles.active,
                target,
            })
        {
            self.peripheral_errors.remove(&kind);
            self.mouse_profile_error = None;
            self.mouse_profile_activation = Some(target);
            self.peripheral_pending = Some(kind);
        }
    }

    pub(super) fn mouse_profiles_page(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let kind = DeviceKind::Mouse;
        let connected = self.peripherals.connected(kind);
        if connected {
            ui.horizontal_wrapped(|ui| {
                let active = self.mouse_profiles.as_ref().map(|profiles| profiles.active);
                if ui
                    .button(if active.is_some() {
                        lang.text("Open performance", "Abrir rendimiento")
                    } else {
                        lang.text("Change mouse mode", "Cambiar modo del ratón")
                    })
                    .clicked()
                {
                    self.select_page(Page::MousePerformance);
                }
                if let Some(target) = self.mouse_profile_activation {
                    ui.spinner();
                    ui.weak(match lang {
                        Language::English => {
                            format!("Activating {}…", self.mouse_profile_label(target))
                        }
                        Language::Spanish => {
                            format!("Activando {}…", self.mouse_profile_label(target))
                        }
                    });
                }
            });
            if let Some(error) = &self.mouse_profile_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(12.0);
        } else {
            settings_card(ui, |ui| {
                ui.strong(self.peripheral_status(kind));
                ui.weak(self.peripheral_connection_hint(kind));
            });
        }
        self.mouse_profile_recovery(ui);
        let Some(memory) = &self.mouse_profile_memory else {
            if self.peripherals.connected(DeviceKind::Mouse) {
                if self.card_refresh_pending
                    || !self.peripheral_details.contains_key(&DeviceKind::Mouse)
                {
                    ui.weak(lang.text(
                        "Waiting for the mouse to report its stored profiles.",
                        "Esperando a que el ratón devuelva sus perfiles guardados.",
                    ));
                } else {
                    ui.weak(lang.text(
                        "The mouse did not report a supported profile-memory layout.",
                        "El ratón no devolvió un formato compatible de memoria de perfiles.",
                    ));
                }
            }
            return;
        };
        if !self.mouse_profile_memory_confirmed {
            ui.weak(lang.text(
                "Last profile reading · waiting for confirmation",
                "Última lectura de perfiles · pendiente de confirmación",
            ));
        }
        let profiles = self.mouse_profiles.as_ref();
        let edit_sector = self.mouse_profile_to_edit();
        let ready =
            connected && self.mouse_profile_memory_confirmed && self.peripheral_pending.is_none();
        let mut action = None;
        for (capacity, heading, slots, user) in [
            (
                memory.user_capacity,
                lang.text("User profiles", "Perfiles de usuario"),
                memory.user.as_deref(),
                true,
            ),
            (
                memory.factory_capacity,
                lang.text("Factory profiles", "Perfiles de fábrica"),
                memory.factory.as_deref(),
                false,
            ),
        ] {
            if capacity == 0 {
                continue;
            }
            ui.heading(format!("{heading} ({capacity})"));
            match slots {
                Some([]) => {
                    ui.weak(lang.text("No profiles listed.", "No hay perfiles en el directorio."));
                }
                Some(slots) => {
                    for slot in slots {
                        let editable = user
                            && self.peripherals.supports_mouse_profile_editing()
                            && (slot.settings.is_some()
                                || profiles.is_some_and(|profiles| {
                                    profiles.user_slots().any(|sector| sector == slot.sector)
                                }));
                        let state = MouseProfileRow {
                            profiles,
                            editing: editable && edit_sector == Some(slot.sector),
                            has_draft: self
                                .peripheral_editors
                                .mouse_onboard_drafts()
                                .has_draft(slot.sector),
                            editable,
                            ready,
                            availability_ready: ready
                                && self.verified_mouse_slot(slot.sector).is_some(),
                        };
                        if let Some(clicked) = mouse_stored_profile(ui, lang, slot, state) {
                            action = Some((slot.sector, clicked));
                        }
                        ui.add_space(6.0);
                    }
                }
                None => {
                    ui.weak(lang.text(
                        "Could not read the profile directory.",
                        "No se pudo leer el directorio de perfiles.",
                    ));
                }
            }
            ui.add_space(12.0);
        }
        match action {
            Some((slot, MouseProfileAction::Activate)) => self.activate_mouse_profile(slot),
            Some((slot, MouseProfileAction::ManageAvailability)) => {
                self.select_mouse_edit_profile(Some(slot));
                ui.ctx().request_repaint();
            }
            Some((slot, MouseProfileAction::ChangeAvailability)) => {
                self.change_mouse_slot_availability(slot);
            }
            Some((slot, MouseProfileAction::Edit)) => {
                self.select_page(Page::MousePerformance);
                self.select_mouse_edit_profile(Some(slot));
                self.peripheral_editors
                    .open_mouse_section(MouseSection::Sensitivity);
                self.peripheral_editors
                    .open_mouse_draft(MouseDraftContext::Onboard);
            }
            None => {}
        }
    }

    fn keyboard_details(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        ui.label(RichText::new(MODEL).size(24.0).strong());
        ui.weak("Hall Effect");
        let status = RichText::new(self.status()).strong();
        if self.control_present() {
            ui.label(status.color(self.accent()));
        } else {
            ui.label(status);
        }
        ui.add_space(12.0);

        let serial = self.paired.as_ref().map(KeyboardId::masked_serial);
        let snapshot = self.snapshot.as_ref();
        let firmware = snapshot.map(|snapshot| snapshot.identity.firmware.to_string());
        let layout = snapshot.map(|snapshot| snapshot.identity.region.to_string());
        let polling = snapshot
            .and_then(|snapshot| snapshot.polling_hz)
            .map(|hz| format!("{hz} Hz"));
        let usb = format!("{VID:04X}:{PID:04X}");
        egui::Grid::new("paired-keyboard-identification")
            .num_columns(2)
            .spacing([16.0, 7.0])
            .show(ui, |ui| {
                for (label, value) in [
                    ("USB ID", Some(usb.as_str())),
                    (lang.text("USB serial", "Serie USB"), serial.as_deref()),
                    ("Firmware", firmware.as_deref()),
                    (
                        lang.text("Layout region", "Región del teclado"),
                        layout.as_deref(),
                    ),
                    (lang.text("Base polling", "Sondeo base"), polling.as_deref()),
                ] {
                    ui.weak(label);
                    ui.label(value.unwrap_or("—"));
                    ui.end_row();
                }
            });

        ui.add_space(14.0);
        let idle = !self.read_pending && !self.memory_pending && !self.pairing_pending;
        if ui
            .add_enabled(idle, egui::Button::new(lang.text("Unpair", "Desvincular")))
            .clicked()
            && self.command(Command::SetPairing(None))
        {
            self.pairing_pending = true;
        }
        if self.read_pending || self.pairing_pending {
            ui.spinner();
        }
        if let Some(error) = &self.device_error {
            ui.weak(error);
        }
    }

    fn pair_keyboard(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let mut counts = BTreeMap::new();
        for item in self.interfaces.iter().filter(|item| item.control) {
            if let Some(key) = KeyboardId::from_interface(&item.interface) {
                *counts.entry(key).or_insert(0) += 1;
            }
        }
        let candidates: Vec<KeyboardId> = counts
            .into_iter()
            .filter_map(|(key, count)| (count == 1).then_some(key))
            .collect();
        if candidates.is_empty() {
            ui.weak(lang.text(
                "Pairing needs an available control interface with a unique USB serial.",
                "El vínculo requiere una interfaz de control disponible con una serie USB única.",
            ));
            return;
        }
        let idle = !self.pairing_pending && self.peripheral_pending.is_none();
        ui.horizontal_wrapped(|ui| {
            if candidates.len() > 1 {
                ui.add_enabled_ui(idle, |ui| {
                    egui::ComboBox::from_id_salt("home-pairing-target")
                        .selected_text(
                            self.pairing_choice
                                .as_ref()
                                .filter(|key| candidates.contains(key))
                                .map(KeyboardId::masked_serial)
                                .unwrap_or_else(|| {
                                    lang.text("Select a serial", "Selecciona una serie").into()
                                }),
                        )
                        .show_ui(ui, |ui| {
                            for key in &candidates {
                                ui.selectable_value(
                                    &mut self.pairing_choice,
                                    Some(key.clone()),
                                    key.masked_serial(),
                                );
                            }
                        });
                });
            } else {
                ui.weak(candidates[0].masked_serial());
            }
            let selected = if candidates.len() == 1 {
                candidates.first()
            } else {
                self.pairing_choice
                    .as_ref()
                    .filter(|key| candidates.contains(key))
            };
            if ui
                .add_enabled(
                    idle && selected.is_some(),
                    egui::Button::new(lang.text("Pair in SPM", "Vincular en SPM")),
                )
                .clicked()
                && let Some(key) = selected.cloned()
                && self.command(Command::SetPairing(Some(key)))
            {
                self.pairing_pending = true;
            }
        });
    }
}

pub(super) fn flash_tap_readings(
    status: FlashTapStatus,
    layout: Layout,
    lang: Language,
) -> Vec<crate::Reading> {
    let names = crate::keyboard::named_keys(layout, lang);
    let keys = status.keys.map(|usage| {
        names
            .iter()
            .find(|(code, _)| *code == u16::from(usage))
            .map_or_else(|| format!("0x{usage:02X}"), |(_, name)| (*name).to_owned())
    });
    let (state_en, state_es) = if status.enabled {
        ("On", "Activado")
    } else {
        ("Off", "Desactivado")
    };
    let (priority_en, priority_es) = match status.priority {
        FlashTapPriority::Neutral => ("Neutral", "Neutral"),
        FlashTapPriority::LastKey => ("Last pressed", "Última pulsada"),
        FlashTapPriority::FirstKey => ("First pressed", "Primera pulsada"),
    };
    vec![
        crate::Reading::localized("FlashTap", "FlashTap", state_en, state_es),
        crate::Reading::new("FlashTap keys", "Teclas de FlashTap", keys.join(" + ")),
        crate::Reading::localized(
            "FlashTap priority",
            "Prioridad de FlashTap",
            priority_en,
            priority_es,
        ),
    ]
}

struct MouseProfileRow<'a> {
    profiles: Option<&'a MouseProfiles>,
    editing: bool,
    has_draft: bool,
    editable: bool,
    ready: bool,
    availability_ready: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum MouseProfileAction {
    Activate,
    Edit,
    ManageAvailability,
    ChangeAvailability,
}

fn mouse_stored_profile(
    ui: &mut egui::Ui,
    lang: Language,
    slot: &MouseProfileSlot,
    state: MouseProfileRow<'_>,
) -> Option<MouseProfileAction> {
    let active = state
        .profiles
        .is_some_and(|profiles| profiles.active == slot.sector);
    let available = state
        .profiles
        .is_some_and(|profiles| profiles.available.contains(&slot.sector));
    ui.push_id(slot.sector, |ui| {
        settings_card(ui, |ui| {
            let name = mouse_profile_label(lang, slot.sector, slot.name.as_deref());
            ui.horizontal_wrapped(|ui| {
                    ui.strong(&name);
                    if active {
                        ui.weak(lang.text("Active", "Activo"));
                    } else if !slot.directory_listed {
                        ui.weak(lang.text("Outside the directory", "Fuera del directorio"));
                    } else if state.profiles.is_some() && !available {
                        ui.weak(lang.text("Disabled", "Deshabilitado"));
                    }
                    if state.editing {
                        ui.weak(lang.text("Editing", "En edición"));
                    }
                    if state.has_draft {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            lang.text("Draft", "Borrador"),
                        );
                    }
                });
            let action = ui
                .horizontal_wrapped(|ui| {
                    let activate_label = lang.text("Activate saved profile", "Activar perfil guardado");
                    let activate = available
                        && !active
                        && ui
                            .add_enabled(
                                state.ready,
                                egui::Button::new(activate_label),
                            )
                            .accessible_name(format!("{activate_label} · {name}"))
                            .clicked();
                    let edit_label = lang.text("Edit settings", "Editar ajustes");
                    let edit = state.editable
                        && ui
                            .add_enabled(
                                state.ready,
                                egui::Button::new(edit_label),
                            )
                            .accessible_name(format!("{edit_label} · {name}"))
                            .clicked();
                    let mut availability = None;
                    if state.editable && !active && state.profiles.is_some() {
                        if state.editing {
                            let (label, detail) = if available {
                                (
                                    lang.text("Disable slot", "Deshabilitar ranura"),
                                    lang.text(
                                        "Removes the slot from Active profile and keeps its stored settings.",
                                        "Retira la ranura de Perfil activo y conserva sus ajustes guardados.",
                                    ),
                                )
                            } else {
                                (
                                    lang.text("Enable slot", "Habilitar ranura"),
                                    lang.text(
                                        "Adds the slot to Active profile and keeps the current profile in use.",
                                        "Añade la ranura a Perfil activo y mantiene el perfil en uso.",
                                    ),
                                )
                            };
                            if ui
                                .add_enabled(state.availability_ready, egui::Button::new(label))
                                .accessible_name(format!("{label} · {name}"))
                                .on_hover_text(detail)
                                .on_disabled_hover_text(lang.text(
                                    "SPM needs a verified reading of this slot.",
                                    "SPM necesita una lectura verificada de esta ranura.",
                                ))
                                .clicked()
                            {
                                availability = Some(MouseProfileAction::ChangeAvailability);
                            }
                        } else {
                            let manage = lang.text("Manage availability…", "Gestionar disponibilidad…");
                            if ui.add_enabled(state.ready, egui::Button::new(manage))
                                .accessible_name(format!("{manage} · {name}"))
                                .clicked()
                            {
                                availability = Some(MouseProfileAction::ManageAvailability);
                            }
                        }
                    }
                    activate
                        .then_some(MouseProfileAction::Activate)
                        .or(edit.then_some(MouseProfileAction::Edit))
                        .or(availability)
                })
                .inner;
            egui::CollapsingHeader::new(lang.text("Saved settings", "Ajustes guardados"))
                .id_salt("mouse-stored-profile-details")
                .default_open(active)
                .show(ui, |ui| {
                    if let Some(settings) = slot
                        .settings
                        .as_deref()
                        .filter(|settings| !settings.is_empty())
                    {
                        if slot.verified_by_copy {
                            ui.weak(lang.text(
                                "Verified against a matching copy in user memory.",
                                "Verificado con una copia idéntica en la memoria de usuario.",
                            ));
                        }
                        reading_grid(ui, "mouse-stored-profile-settings", lang, settings);
                    } else {
                        ui.weak(lang.text(
                            "No verified settings available.",
                            "No hay ajustes verificados disponibles.",
                        ));
                    }
                });
            action
        })
    })
    .inner
}

pub(super) fn mouse_profile_label(lang: Language, slot: u16, name: Option<&str>) -> String {
    let label = if slot > 0x100 {
        format!(
            "{} {}",
            lang.text("Factory profile", "Perfil de fábrica"),
            slot - 0x100
        )
    } else {
        format!("{} {slot}", lang.text("Profile", "Perfil"))
    };
    match name {
        Some(name) => format!("{name} · {label}"),
        None => label,
    }
}

fn transport_label(lang: Language, transport: Peripheral) -> &'static str {
    match transport {
        Peripheral::Superlight2Usb | Peripheral::SuperlightDexUsb => {
            lang.text("Wired USB", "USB por cable")
        }
        Peripheral::SuperlightReceiver => lang.text("LIGHTSPEED receiver", "Receptor LIGHTSPEED"),
        Peripheral::A50Base => lang.text("USB base station", "Base USB"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_device_round_trips_and_falls_back_to_registered_devices() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join(SELECTED_DEVICE_FILE);
        assert_eq!(ui_preferences::read::<HomeDevice>(&path)?, None);
        ui_preferences::write(folder.path(), SELECTED_DEVICE_FILE, &HomeDevice::Headset)?;
        let preferred = ui_preferences::read::<HomeDevice>(&path)?.unwrap();
        assert_eq!(
            preferred.registered_selection(|_| true),
            Some(HomeDevice::Headset)
        );
        assert_eq!(
            preferred.registered_selection(|device| device == HomeDevice::Mouse),
            Some(HomeDevice::Mouse),
        );
        assert_eq!(preferred.registered_selection(|_| false), None);
        ui_preferences::write(folder.path(), SELECTED_DEVICE_FILE, &HomeDevice::Mouse)?;
        assert_eq!(ui_preferences::read(&path)?, Some(HomeDevice::Mouse));
        Ok(())
    }

    #[test]
    fn device_card_prioritizes_details_as_available_width_shrinks() {
        let render = |width| {
            let ctx = egui::Context::default();
            let mut artwork = None;
            let mut details = None;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(width);
                device_card_body(
                    ui,
                    |ui, compact| {
                        let start = ui.next_widget_position();
                        device_art(ui, None, compact);
                        artwork =
                            Some((egui::Rect::from_min_max(start, ui.min_rect().max), compact));
                    },
                    |ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 60.0),
                            egui::Sense::hover(),
                        );
                        details = Some(rect);
                    },
                );
            });
            output.textures_delta.clear();
            (artwork.unwrap(), details.unwrap())
        };

        let ((artwork, compact), details) = render(650.0);
        assert!(compact);
        assert!(artwork.right() < details.left());
        assert_eq!(artwork.top(), details.top());
        assert!(artwork.width() < details.width());
        assert!(artwork.height() <= 164.0);

        let ((artwork, compact), details) = render(480.0);
        assert!(compact);
        assert!(details.bottom() < artwork.top());
    }

    #[test]
    fn desktop_banner_makes_space_for_long_active_profile_names() {
        for width in [536.0, 736.0, 1000.0] {
            let bounds =
                egui::Rect::from_min_size(egui::pos2(130.0, 42.0), egui::vec2(width, 54.0));
            let (device, profile) = banner_picker_bounds(bounds, true);
            let profile = profile.unwrap();
            assert!(device.width() >= 282.0);
            assert!(device.right() < profile.left());
            assert!(profile.right() <= bounds.right());
            assert_eq!(device.center().y, profile.center().y);
            assert!(profile.width() > 230.0);
            if width >= 736.0 {
                assert_eq!(profile.width(), MAX_ACTIVE_PROFILE_WIDTH);
            }
        }
    }

    #[test]
    fn mouse_profile_cards_distinguish_editing_from_activating_a_saved_slot() {
        let ctx = egui::Context::default();
        let slot = MouseProfileSlot {
            sector: 2,
            directory_listed: true,
            verified_by_copy: false,
            name: Some("Quiet work".into()),
            settings: Some(vec![crate::peripherals::Reading::new(
                "Stored DPI",
                "DPI guardado",
                "1600 DPI",
            )]),
        };
        let available = MouseProfiles {
            active: 1,
            available: vec![1, 2],
        };
        let disabled = MouseProfiles {
            active: 1,
            available: vec![1],
        };
        let active = MouseProfiles {
            active: 2,
            available: vec![1, 2],
        };
        let render =
            |profiles, ready, editing, availability_ready, position: Option<egui::Pos2>| {
                let events = position.map_or_else(Vec::new, |pos| {
                    let button = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    };
                    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
                });
                let mut action = None;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(540.0, 620.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        action = mouse_stored_profile(
                            ui,
                            Language::Spanish,
                            &slot,
                            MouseProfileRow {
                                profiles,
                                editing,
                                has_draft: true,
                                editable: true,
                                ready,
                                availability_ready,
                            },
                        )
                    },
                );
                output.textures_delta.clear();
                (output, action)
            };
        let position = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let (inactive, action) = render(Some(&available), true, true, true, None);
        assert!(action.is_none());
        assert!(position(&inactive, "Activo").is_none());
        assert!(position(&inactive, "En edición").is_some());
        assert!(position(&inactive, "Borrador").is_some());
        let use_saved = "Activar perfil guardado";
        let activate = position(&inactive, use_saved).expect("The enabled slot can be activated");
        let edit = position(&inactive, "Editar ajustes").expect("The profile can be edited");
        assert_eq!(
            render(Some(&available), true, true, true, Some(activate)).1,
            Some(MouseProfileAction::Activate)
        );
        assert_eq!(
            render(Some(&available), true, true, true, Some(edit)).1,
            Some(MouseProfileAction::Edit)
        );
        let disable = position(&inactive, "Deshabilitar ranura").unwrap();
        assert_eq!(
            render(Some(&available), true, true, true, Some(disable)).1,
            Some(MouseProfileAction::ChangeAvailability)
        );
        render(Some(&available), false, true, false, None);
        assert!(
            render(Some(&available), false, true, false, Some(activate))
                .1
                .is_none()
        );

        let (unselected, _) = render(Some(&disabled), true, false, false, None);
        let manage = position(&unselected, "Gestionar disponibilidad…").unwrap();
        assert!(position(&unselected, "Habilitar ranura").is_none());
        assert_eq!(
            render(Some(&disabled), true, false, false, Some(manage)).1,
            Some(MouseProfileAction::ManageAvailability)
        );
        let (unavailable, _) = render(Some(&disabled), true, true, false, None);
        assert!(position(&unavailable, "Deshabilitado").is_some());
        assert!(position(&unavailable, use_saved).is_none());
        let enable = position(&unavailable, "Habilitar ranura").unwrap();
        assert!(
            render(Some(&disabled), true, true, false, Some(enable))
                .1
                .is_none()
        );
        render(Some(&disabled), true, true, true, None);
        assert_eq!(
            render(Some(&disabled), true, true, true, Some(enable)).1,
            Some(MouseProfileAction::ChangeAvailability)
        );
        let (in_use, _) = render(Some(&active), true, true, true, None);
        assert!(position(&in_use, "Activo").is_some());
        assert!(position(&in_use, use_saved).is_none());
        assert!(position(&in_use, "Deshabilitar ranura").is_none());
        let (cached, _) = render(None, false, true, false, None);
        assert!(position(&cached, "Quiet work · Perfil 2").is_some());
        assert!(position(&cached, "Activo").is_none());
        assert!(position(&cached, use_saved).is_none());
        if position(&cached, "1600 DPI").is_none() {
            let details =
                position(&cached, "Ajustes guardados").expect("Cached settings can be opened");
            render(None, false, true, false, Some(details));
        }
        let (cached, _) = render(None, false, true, false, None);
        assert!(position(&cached, "1600 DPI").is_some());
        let edit = position(&cached, "Editar ajustes")
            .expect("Cached profile shows its unavailable action");
        assert!(render(None, false, true, false, Some(edit)).1.is_none());
    }

    #[test]
    fn selector_artwork_aligns_with_text_for_all_devices() {
        let ctx = egui::Context::default();
        let images = DeviceImages::load(&ctx);
        let mut rows = Vec::new();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            rows.clear();
            for device in HomeDevice::ALL {
                let (row, _) =
                    ui.allocate_exact_size(egui::vec2(320.0, 46.0), egui::Sense::hover());
                let text = images.paint_row_art(ui, device, row, 29.0);
                assert_eq!(text.left(), row.left() + 70.0);
                paint_device_text(
                    ui,
                    text,
                    [RichText::new(device.label()), RichText::new("Registered")],
                );
                rows.push(row);
            }
        });
        output.textures_delta.clear();

        assert_eq!(rows.len(), HomeDevice::ALL.len());
        for (device, row) in HomeDevice::ALL.into_iter().zip(rows) {
            let image = images.get(device).expect("product artwork embedded");
            let mesh = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Mesh(mesh) if mesh.texture_id == image.texture.id() => Some(mesh),
                    _ => None,
                });
            let bounds = mesh.expect("product artwork rendered").calc_bounds();
            assert!((bounds.center().y - row.center().y).abs() <= 0.1);
            assert!(bounds.right() < row.left() + 70.0);
            assert_ne!(image.thumbnail_uv, FULL_IMAGE);

            let lines = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if row.contains(text.pos) => Some(text),
                    _ => None,
                });
            let mut lines = lines.take(2);
            let title = lines.next().expect("title rendered");
            let status = lines.next().expect("status rendered");
            let center = (title.pos.y + status.pos.y + status.galley.size().y) / 2.0;
            assert!((center - bounds.center().y).abs() <= 0.1);
        }
    }
}

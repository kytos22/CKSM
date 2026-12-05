use crate::{
    App, AstroSection, Page, language::Language, mouse_profile_editor::MouseSection,
    settings_search::SettingsAnchor,
};
use eframe::egui;

use super::HomeDevice;

struct Shortcut {
    page: Page,
    mouse_section: Option<MouseSection>,
    description: (&'static str, &'static str),
}

impl Shortcut {
    const fn page(page: Page, english: &'static str, spanish: &'static str) -> Self {
        Self {
            page,
            mouse_section: None,
            description: (english, spanish),
        }
    }

    const fn mouse(section: MouseSection, english: &'static str, spanish: &'static str) -> Self {
        Self {
            page: Page::MousePerformance,
            mouse_section: Some(section),
            description: (english, spanish),
        }
    }

    fn name(&self, lang: Language) -> &'static str {
        self.mouse_section
            .map_or_else(|| self.page.name(lang), |section| section.label(lang))
    }
}

const KEYBOARD: &[Shortcut] = &[
    Shortcut::page(
        Page::Actuation,
        "Key travel and press points",
        "Recorrido y puntos de pulsación",
    ),
    Shortcut::page(
        Page::Rapid,
        "Mode and sensitivity per key",
        "Modo y sensibilidad por tecla",
    ),
    Shortcut::page(
        Page::FlashTap,
        "Key pair and priority",
        "Par de teclas y prioridad",
    ),
    Shortcut::page(
        Page::Rgb,
        "Colors, effects and brightness",
        "Colores, efectos y brillo",
    ),
    Shortcut::page(
        Page::Performance,
        "Polling and Game Mode",
        "Sondeo y Modo Juego",
    ),
    Shortcut::page(
        Page::Mapping,
        "Primary and secondary actions",
        "Acciones primarias y secundarias",
    ),
    Shortcut::page(
        Page::Profiles,
        "Onboard slots, dial and indicators",
        "Ranuras, dial e indicadores",
    ),
];

const MOUSE: &[Shortcut] = &[
    Shortcut::mouse(
        MouseSection::Sensitivity,
        "DPI levels and lift-off distance",
        "Niveles de DPI y distancia de despegue",
    ),
    Shortcut::mouse(
        MouseSection::Polling,
        "USB and LIGHTSPEED rates",
        "Tasas por USB y LIGHTSPEED",
    ),
    Shortcut::mouse(
        MouseSection::Tracking,
        "Angle snapping and Bunny Hopping",
        "Rectificación y Bunny Hopping",
    ),
    Shortcut::mouse(
        MouseSection::Power,
        "Idle and power-off timers",
        "Tiempos de reposo y apagado",
    ),
    Shortcut::page(
        Page::MouseButtons,
        "Assignments and onboard macros",
        "Asignaciones y macros integradas",
    ),
    Shortcut::page(
        Page::MouseDeviceSettings,
        "LIGHTFORCE and surface mode",
        "LIGHTFORCE y modo de superficie",
    ),
    Shortcut::page(
        Page::MouseProfiles,
        "Onboard slots and backups",
        "Ranuras integradas y copias",
    ),
];

const HEADSET: &[Shortcut] = &[
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::Listening),
        "Volume and game/voice balance",
        "Volumen y balance de juego y voz",
    ),
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::Microphone),
        "Sidetone, noise gate and boom",
        "Retorno, puerta de ruido y brazo",
    ),
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::Equalizer),
        "Listening and microphone curves",
        "Curvas de escucha y micrófono",
    ),
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::StreamPort),
        "Mix and mute stream channels",
        "Mezcla y silencio para la transmisión",
    ),
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::Base),
        "Brightness, sleep and alerts",
        "Brillo, suspensión y avisos",
    ),
    Shortcut::page(
        Page::HeadsetAudio(AstroSection::WindowsAudio),
        "Playback and recording levels",
        "Niveles de reproducción y grabación",
    ),
];

impl App {
    pub(super) fn home_settings_shortcuts(&mut self, ui: &mut egui::Ui) -> bool {
        let all = match self.home_device {
            HomeDevice::Keyboard => KEYBOARD,
            HomeDevice::Mouse => MOUSE,
            HomeDevice::Headset => HEADSET,
        };
        let lang = self.language;
        let columns = ((ui.available_width() + 8.0) / 212.0)
            .floor()
            .clamp(1.0, 3.0) as usize;
        let mut selected = None;
        ui.add_space(16.0);
        ui.heading(lang.text("Settings", "Ajustes"));
        ui.add_space(4.0);
        for row in all.chunks(columns) {
            ui.columns(columns, |parts| {
                for (shortcut, ui) in row.iter().zip(parts) {
                    let name = shortcut.name(lang);
                    let description = lang.text(shortcut.description.0, shortcut.description.1);
                    let mut text = egui::text::LayoutJob {
                        halign: egui::Align::Min,
                        ..Default::default()
                    };
                    text.append(
                        name,
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(15.0),
                            color: ui.visuals().strong_text_color(),
                            ..Default::default()
                        },
                    );
                    text.append(
                        &format!("\n{description}"),
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(12.0),
                            color: ui.visuals().weak_text_color(),
                            ..Default::default()
                        },
                    );
                    let response = ui.add_sized(
                        [ui.available_width(), 59.0],
                        egui::Button::new(text).wrap().corner_radius(8.0),
                    );
                    if shortcut.mouse_section.is_none()
                        && let Some(hint) = self.page_draft_hint(shortcut.page)
                    {
                        ui.painter().circle_filled(
                            response.rect.right_top() + egui::vec2(-10.0, 10.0),
                            3.0,
                            ui.visuals().warn_fg_color,
                        );
                        response
                            .clone()
                            .accessible_name(format!("{name} · {hint}"))
                            .on_hover_text(hint);
                    }
                    if response.clicked() {
                        selected = Some(shortcut);
                    }
                }
            });
            ui.add_space(5.0);
        }
        if let Some(shortcut) = selected {
            self.select_page(shortcut.page);
            if shortcut.page.uses_keyboard_edit_profile() {
                self.select_edit_profile(self.keyboard_edit_slot);
            }
            if let Some(section) = shortcut.mouse_section {
                self.peripheral_editors.open_mouse_section(section);
            }
            self.settings_anchor = Some(SettingsAnchor::PageTop);
            ui.ctx().request_repaint();
        }
        selected.is_some()
    }
}

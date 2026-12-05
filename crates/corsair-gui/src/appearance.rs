use crate::{language::Language, ui_preferences};
use eframe::egui::{self, Color32, Rgba, Theme, ThemePreference};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ThemeMode {
    #[default]
    Automatic,
    Light,
    Dark,
}

impl ThemeMode {
    const ALL: [Self; 3] = [Self::Automatic, Self::Light, Self::Dark];

    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Automatic => lang.text("Automatic", "Automático"),
            Self::Light => lang.text("Light", "Claro"),
            Self::Dark => lang.text("Dark", "Oscuro"),
        }
    }

    fn preference(self) -> ThemePreference {
        match self {
            Self::Automatic => ThemePreference::System,
            Self::Light => ThemePreference::Light,
            Self::Dark => ThemePreference::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Appearance {
    mode: ThemeMode,
    accent: [u8; 3],
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: ThemeMode::default(),
            accent: [68, 139, 232],
        }
    }
}

impl Appearance {
    pub(crate) fn load() -> io::Result<Self> {
        Self::read_at(&ui_preferences::folder()?.join("appearance.json"))
    }

    fn read_at(path: &Path) -> io::Result<Self> {
        Ok(ui_preferences::read(path)?.unwrap_or_default())
    }

    pub(crate) fn save(self) -> io::Result<()> {
        self.save_in(&ui_preferences::folder()?)
    }

    fn save_in(self, folder: &Path) -> io::Result<()> {
        ui_preferences::write(folder, "appearance.json", &self)
    }

    pub(crate) fn controls(&mut self, ui: &mut egui::Ui, lang: Language) {
        egui::ComboBox::from_id_salt("appearance")
            .width(75.0)
            .height(350.0)
            .selected_text(lang.text("Theme", "Tema"))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(210.0);
                for mode in ThemeMode::ALL {
                    ui.selectable_value(&mut self.mode, mode, mode.label(lang));
                }
                ui.separator();
                ui.label(lang.text("Accent color", "Color de acento"));
                ui.spacing_mut().slider_width = 190.0;
                let mut color = self.color();
                if egui::color_picker::color_picker_color32(
                    ui,
                    &mut color,
                    egui::color_picker::Alpha::Opaque,
                ) {
                    self.accent = [color.r(), color.g(), color.b()];
                }
            })
            .response
            .accessible_name(lang.text("Theme", "Tema"))
            .on_hover_text(self.mode.label(lang));
    }

    pub(crate) fn apply(self, ctx: &egui::Context) {
        ctx.set_visuals_of(Theme::Dark, self.visuals(true));
        ctx.set_visuals_of(Theme::Light, self.visuals(false));
        ctx.set_theme(self.mode.preference());
    }

    fn color(self) -> Color32 {
        let [red, green, blue] = self.accent;
        Color32::from_rgb(red, green, blue)
    }

    pub(crate) fn accent(self, dark: bool) -> Color32 {
        let rgba = Rgba::from(self.color());
        let luminance = 0.2126 * rgba.r() + 0.7152 * rgba.g() + 0.0722 * rgba.b();
        let adjusted = if dark && luminance < 0.37 {
            let amount = (0.37 - luminance) / (1.0 - luminance);
            rgba * (1.0 - amount) + Rgba::WHITE * amount
        } else if !dark && luminance > 0.12 {
            let amount = 0.12 / luminance;
            rgba * amount + Rgba::BLACK * (1.0 - amount)
        } else {
            rgba
        };
        Color32::from(adjusted)
    }

    fn visuals(self, dark: bool) -> egui::Visuals {
        let mut visuals = if dark {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = Color32::from_rgb(16, 23, 31);
            visuals.window_fill = Color32::from_rgb(23, 33, 44);
            visuals.weak_text_color = Some(Color32::from_rgb(166, 184, 199));
            visuals.extreme_bg_color = Color32::from_rgb(12, 18, 24);
            visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 44, 56);
            visuals.widgets.inactive.bg_stroke.color = Color32::from_rgb(46, 65, 79);
            visuals.widgets.hovered.bg_fill = Color32::from_rgb(45, 65, 78);
            visuals
        } else {
            let mut visuals = egui::Visuals::light();
            visuals.panel_fill = Color32::from_rgb(245, 248, 250);
            visuals.window_fill = Color32::WHITE;
            visuals.weak_text_color = Some(Color32::from_rgb(69, 84, 101));
            visuals.widgets.inactive.bg_fill = Color32::from_rgb(232, 240, 245);
            visuals.widgets.inactive.bg_stroke.color = Color32::from_rgb(203, 219, 230);
            visuals
        };
        let accent = self.accent(dark);
        visuals.selection.bg_fill = visuals.window_fill.lerp_to_gamma(accent, 0.24);
        visuals.selection.stroke.color = accent;
        visuals.hyperlink_color = accent;
        visuals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_text_has_contrast_on_panels_and_buttons_in_both_themes() {
        let luminance = |color| {
            let linear = Rgba::from(color);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        for dark in [true, false] {
            let visuals = Appearance::default().visuals(dark);
            let text = luminance(visuals.weak_text_color());
            for background in [
                visuals.panel_fill,
                visuals.window_fill,
                visuals.widgets.inactive.bg_fill,
                visuals.widgets.hovered.bg_fill,
            ] {
                let background = luminance(background);
                let contrast = (text.max(background) + 0.05) / (text.min(background) + 0.05);
                assert!(contrast >= 4.5, "dark={dark}, contrast={contrast}");
            }
        }
    }

    #[test]
    fn appearance_defaults_then_round_trips_updates() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("appearance.json");
        assert_eq!(Appearance::read_at(&path)?, Appearance::default());
        let mut appearance = Appearance {
            mode: ThemeMode::Dark,
            accent: [160, 76, 182],
        };
        appearance.save_in(folder.path())?;
        assert_eq!(Appearance::read_at(&path)?, appearance);
        appearance.mode = ThemeMode::Light;
        appearance.save_in(folder.path())?;
        assert_eq!(Appearance::read_at(&path)?, appearance);
        Ok(())
    }

    #[test]
    fn automatic_tracks_the_system_theme_and_manual_modes_override_it() {
        let ctx = egui::Context::default();
        let mut appearance = Appearance::default();
        appearance.apply(&ctx);
        for system in [Theme::Light, Theme::Dark, Theme::Light] {
            let input = egui::RawInput {
                system_theme: Some(system),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |_| assert_eq!(ctx.theme(), system));
            output.textures_delta.clear();
        }
        appearance.mode = ThemeMode::Dark;
        appearance.apply(&ctx);
        assert_eq!(ctx.theme(), Theme::Dark);
        appearance.mode = ThemeMode::Light;
        appearance.apply(&ctx);
        assert_eq!(ctx.theme(), Theme::Light);
    }
}

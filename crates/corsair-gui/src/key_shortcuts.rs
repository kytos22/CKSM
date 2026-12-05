use crate::{
    ActuationSource, App, Page, keyboard, language::Language, settings_search::SettingsAnchor,
};
use corsair_devices::{
    ActuationEntry, is_stored_remap_key, iso_actuation_key_id, iso_lighting_key_id,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyEditor {
    RapidTrigger,
    Assignment { usage: u8, secondary: bool },
    OnboardColor,
}

fn key_editors(
    usages: &BTreeSet<u16>,
    primary: &[ActuationEntry],
    secondary: Option<&[ActuationEntry]>,
) -> Vec<KeyEditor> {
    if usages.is_empty() {
        return Vec::new();
    }
    let mut editors = Vec::new();
    let has_magnetic_key = |usage| {
        iso_actuation_key_id(usage).is_some_and(|id| {
            primary
                .iter()
                .any(|entry| entry.key_id == id && entry.enabled)
        })
    };
    if usages.iter().copied().all(has_magnetic_key) {
        editors.push(KeyEditor::RapidTrigger);
    }
    if usages.len() == 1
        && let Some(&usage) = usages.first()
        && let Ok(source) = u8::try_from(usage)
        && is_stored_remap_key(source)
    {
        editors.push(KeyEditor::Assignment {
            usage: source,
            secondary: false,
        });
        if let Some(id) = iso_actuation_key_id(usage)
            && secondary.is_some_and(|entries| entries.iter().any(|entry| entry.key_id == id))
        {
            editors.push(KeyEditor::Assignment {
                usage: source,
                secondary: true,
            });
        }
    }
    if usages
        .iter()
        .all(|&usage| iso_lighting_key_id(usage).is_some())
    {
        editors.push(KeyEditor::OnboardColor);
    }
    editors
}

fn menu_title(lang: Language, usages: &BTreeSet<u16>) -> String {
    if let Some(&usage) = usages.first().filter(|_| usages.len() == 1) {
        let name = keyboard::named_keys(Layout::IsoEs, lang)
            .into_iter()
            .find_map(|(id, name)| (id == usage).then_some(name));
        if let Some(name) = name {
            return format!("{} {name}…", lang.text("Edit", "Editar"));
        }
        return lang
            .text("Edit selected key…", "Editar tecla seleccionada…")
            .into();
    }
    let count = usages.len();
    match lang {
        Language::English => format!("Edit {count} selected keys…"),
        Language::Spanish => format!("Editar {count} teclas seleccionadas…"),
    }
}

fn key_editor_menu(
    ui: &mut egui::Ui,
    lang: Language,
    usages: &BTreeSet<u16>,
    editors: &[KeyEditor],
) -> Option<KeyEditor> {
    if editors.is_empty() {
        return None;
    }
    let mut selected = None;
    ui.menu_button(menu_title(lang, usages), |ui| {
        for &editor in editors {
            let label = match editor {
                KeyEditor::RapidTrigger => "Rapid Trigger",
                KeyEditor::Assignment {
                    secondary: false, ..
                } => lang.text("Primary action", "Acción principal"),
                KeyEditor::Assignment {
                    secondary: true, ..
                } => lang.text("Secondary action", "Acción secundaria"),
                KeyEditor::OnboardColor => {
                    lang.text("Onboard key color", "Color guardado por tecla")
                }
            };
            if ui.button(label).clicked() {
                selected = Some(editor);
                ui.close();
            }
        }
    });
    selected
}

impl App {
    pub(super) fn key_editor_shortcuts(&mut self, ui: &mut egui::Ui) -> bool {
        if self.profile.layout != Layout::IsoEs || !self.control_present() {
            return false;
        }
        let Some(view) = self.current_actuation_view() else {
            return false;
        };
        if view.source != ActuationSource::Device {
            return false;
        }
        let table = view.backup.table();
        let slot = table.profile.slot;
        let secondary = self
            .advanced_actuation
            .as_ref()
            .filter(|table| table.profile.slot == slot)
            .and_then(|table| table.secondary.as_deref());
        let usages = &self.profile.selected_usages;
        let editors = key_editors(usages, &table.entries, secondary);
        let Some(editor) = key_editor_menu(ui, self.language, usages, &editors) else {
            return false;
        };
        let usages = usages.clone();
        self.select_edit_profile(Some(slot));
        match editor {
            KeyEditor::RapidTrigger => {
                if self.rapid_trigger_live {
                    self.rapid_trigger_live = false;
                    self.invalidate_rapid_trigger();
                }
                self.rapid_trigger_editors
                    .entry(slot)
                    .or_default()
                    .select_keys(usages);
                self.select_page(Page::Rapid);
                self.settings_anchor = Some(SettingsAnchor::PageTop);
            }
            KeyEditor::Assignment { usage, secondary } => {
                self.assignment_editor.edit_key(usage, secondary);
                self.select_page(Page::Mapping);
            }
            KeyEditor::OnboardColor => {
                self.lighting_editors
                    .entry(slot)
                    .or_default()
                    .select_keys(usages);
                self.select_page(Page::Rgb);
                self.settings_anchor = Some(SettingsAnchor::KeyboardLighting);
            }
        }
        ui.ctx().request_repaint();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(usage: u16, enabled: bool) -> ActuationEntry {
        ActuationEntry {
            key_id: iso_actuation_key_id(usage).unwrap(),
            enabled,
            tenths_mm: 20,
        }
    }

    #[test]
    fn shortcuts_follow_the_physical_key_and_the_slots_supported_features() {
        let w = 0x1a;
        let a = 0x04;
        let f8 = 0x41;
        let primary = [entry(w, true), entry(a, true)];
        let secondary = [entry(w, true)];
        assert!(
            key_editors(&BTreeSet::from([w]), &primary, Some(&secondary))
                == [
                    KeyEditor::RapidTrigger,
                    KeyEditor::Assignment {
                        usage: w as u8,
                        secondary: false
                    },
                    KeyEditor::Assignment {
                        usage: w as u8,
                        secondary: true
                    },
                    KeyEditor::OnboardColor,
                ]
        );
        assert!(
            key_editors(&BTreeSet::from([f8]), &primary, Some(&secondary))
                == [
                    KeyEditor::Assignment {
                        usage: f8 as u8,
                        secondary: false
                    },
                    KeyEditor::OnboardColor,
                ]
        );
        assert!(
            key_editors(&BTreeSet::from([w, a]), &primary, Some(&secondary))
                == [KeyEditor::RapidTrigger, KeyEditor::OnboardColor]
        );
        assert!(
            key_editors(&BTreeSet::from([w, f8]), &primary, Some(&secondary))
                == [KeyEditor::OnboardColor]
        );
        assert!(key_editors(&BTreeSet::from([0xfff0]), &primary, None).is_empty());
    }

    #[test]
    fn key_menu_opens_the_requested_secondary_assignment_from_a_named_key() {
        let context = egui::Context::default();
        let usages = BTreeSet::from([0x1a]);
        let w = entry(0x1a, true);
        let editors = key_editors(&usages, &[w], Some(&[w]));
        let render = |events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| action = key_editor_menu(ui, Language::Spanish, &usages, &editors),
            );
            output.textures_delta.clear();
            (output.shapes, action)
        };
        let click = |shapes: &[egui::epaint::ClippedShape], label| {
            let pos = shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let press = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        let (initial, _) = render(vec![]);
        let (_, edit) = render(click(&initial, "Editar W…"));
        assert!(edit.is_none());
        let (menu, _) = render(vec![]);
        let (_, edit) = render(click(&menu, "Acción secundaria"));
        assert!(
            edit == Some(KeyEditor::Assignment {
                usage: 0x1a,
                secondary: true
            })
        );
    }
}

use crate::{
    game_mode_editor::distance_slider, keyboard, language::Language, performance_ui::settings_card,
    worker::Command,
};
use corsair_devices::{
    ActuationEntry, ActuationThreshold, AdvancedActuationChange, AdvancedActuationTable,
    KeyboardId, iso_actuation_key_id, iso_actuation_usage,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct AdvancedActuationEditor {
    key: Option<u8>,
    last_selection: BTreeSet<u16>,
    key_filter: String,
    drafts: BTreeMap<(u8, u8), AdvancedDraft>,
    pending_write: Option<(KeyboardId, u8)>,
    write_feedback: BTreeMap<u8, Result<(), String>>,
}

struct AdvancedDraft {
    expected: AdvancedActuationTable,
    values: AdvancedActuationChange,
}

impl AdvancedActuationEditor {
    pub(super) fn has_draft(&self, slot: u8) -> bool {
        self.drafts.keys().any(|&(profile, _)| profile == slot)
    }

    fn discard_slot_draft(&mut self, slot: u8) {
        self.drafts.retain(|&(profile, _), _| profile != slot);
    }

    pub(super) fn write_started(&mut self, keyboard: KeyboardId, slot: u8) {
        self.pending_write = Some((keyboard, slot));
        self.write_feedback.remove(&slot);
    }

    pub(super) fn write_finished(
        &mut self,
        paired: Option<&KeyboardId>,
        slot: u8,
        result: Result<(), &str>,
    ) -> bool {
        if !self
            .pending_write
            .as_ref()
            .is_some_and(|(keyboard, pending)| paired == Some(keyboard) && slot == *pending)
        {
            return false;
        }
        self.pending_write = None;
        if result.is_ok() {
            self.discard_slot_draft(slot);
        }
        self.write_feedback
            .insert(slot, result.map_err(str::to_owned));
        true
    }

    fn is_saving(&self, slot: u8) -> bool {
        self.pending_write
            .as_ref()
            .is_some_and(|(_, writing)| *writing == slot)
    }

    pub(super) fn show_write_feedback(&self, ui: &mut egui::Ui, lang: Language, slot: u8) {
        if self.is_saving(slot) {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.weak(lang.text("Saving and verifying…", "Guardando y verificando…"));
            });
        } else if let Some(result) = self.write_feedback.get(&slot) {
            match result {
                Ok(()) => {
                    ui.weak(lang.text(
                        "Secondary actuation and reset saved and verified.",
                        "Actuación secundaria y rearme guardados y verificados.",
                    ));
                }
                Err(error) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        lang.text(
                            "Could not verify the entire save. Review the values read from the keyboard.",
                            "No se pudo verificar todo el guardado. Revisa los valores leídos del teclado.",
                        ),
                    )
                    .on_hover_text(error);
                }
            }
        }
    }

    pub(super) fn selected_key(&self) -> Option<u8> {
        self.key
    }

    fn follow_selection(&mut self, keys: &[(u8, &str)], selection: &BTreeSet<u16>) {
        if self.last_selection == *selection {
            return;
        }
        let mut selected = keys.iter().map(|&(key, _)| key).filter(|&key| {
            iso_actuation_usage(key).is_some_and(|usage| selection.contains(&usage))
        });
        if let Some(first) = selected.next()
            && self.key != Some(first)
            && !selected.any(|key| self.key == Some(key))
        {
            self.key = Some(first);
        }
        self.last_selection.clone_from(selection);
        self.key_filter.clear();
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        table: &AdvancedActuationTable,
        selection: &BTreeSet<u16>,
        editable: bool,
    ) -> Option<Command> {
        self.drafts.retain(|&(slot, key), draft| {
            if slot != table.profile.slot {
                return true;
            }
            let saved = key_values(table, key);
            if draft.values == saved {
                return false;
            }
            if draft.expected != *table
                && draft.expected.profile == table.profile
                && let Some(values) =
                    rebase_values(key_values(&draft.expected, key), saved, draft.values)
            {
                draft.expected = table.clone();
                draft.values = values;
            }
            draft.values != saved
        });
        let keys: Vec<_> = keyboard::named_keys(Layout::IsoEs, lang)
            .into_iter()
            .filter_map(|(usage, name)| {
                let key_id = iso_actuation_key_id(usage)?;
                let values = key_values(table, key_id);
                (values.secondary.is_some()
                    || values.primary_reset.is_some()
                    || values.secondary_reset.is_some())
                .then_some((key_id, name))
            })
            .collect();
        let Some(&(first, _)) = keys.first() else {
            ui.weak(lang.text(
                "This slot has no secondary actuation or reset entries.",
                "Esta ranura no tiene registros de actuación secundaria ni rearme.",
            ));
            return None;
        };
        self.follow_selection(&keys, selection);
        let mut key_id = self
            .key
            .filter(|id| keys.iter().any(|(key, _)| key == id))
            .unwrap_or(first);
        settings_card(ui, |ui| {
            ui.heading(lang.text(
                "Secondary actuation and reset",
                "Actuación secundaria y rearme",
            ));
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(if selection.len() > 1 {
                    lang.text("Source key", "Tecla de origen")
                } else {
                    lang.text("Key", "Tecla")
                });
                let name = keys
                    .iter()
                    .find(|(key, _)| *key == key_id)
                    .map_or("—", |(_, name)| *name);
                egui::ComboBox::from_id_salt("advanced-actuation-key")
                    .height(230.0)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        let filter = keyboard::search_field(ui, lang, &mut self.key_filter);
                        let mut matched = false;
                        for &(key, name) in &keys {
                            if keyboard::search_text(name).contains(&filter) {
                                matched = true;
                                if ui.selectable_value(&mut key_id, key, name).clicked() {
                                    self.key_filter.clear();
                                    ui.close();
                                }
                            }
                        }
                        if !matched {
                            ui.weak(lang.text("No matching keys", "No hay teclas que coincidan"));
                        }
                    })
                    .response
                    .labelled_by(label.id);
                if let Some(primary) = table.primary_entry(key_id) {
                    if primary.enabled {
                        ui.weak(format!(
                            "{} · {}",
                            lang.text("Saved primary actuation", "Actuación principal guardada"),
                            lang.distance(primary.tenths_mm)
                        ));
                    } else {
                        ui.weak(lang.text(
                            "Primary actuation is off",
                            "La actuación principal está desactivada",
                        ));
                    }
                }
            });
            self.key = Some(key_id);
            self.edit_key(ui, lang, table, key_id, editable);
            let source_name = keys
                .iter()
                .find_map(|&(id, name)| (id == key_id).then_some(name))
                .unwrap_or("—");
            self.copy_to_selection(ui, lang, table, (key_id, source_name), selection, editable);
        });
        self.review(ui, lang, table.profile.slot, Some(table), &keys, editable)
    }

    fn edit_key(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: &AdvancedActuationTable,
        key_id: u8,
        editable: bool,
    ) {
        let key = (current.profile.slot, key_id);
        let actual = key_values(current, key_id);
        let draft = self.drafts.get(&key);
        let stale = draft.is_some_and(|draft| draft.expected != *current);
        let previous = draft.map_or(actual, |draft| draft.values);
        let mut value = previous;
        let primary = current.primary_entry(key_id);
        ui.add_enabled_ui(editable && !stale, |ui| {
            thresholds(ui, lang, primary, &mut value);
        });
        if value == actual {
            self.drafts.remove(&key);
        } else if value != previous {
            self.drafts.insert(
                key,
                AdvancedDraft {
                    expected: current.clone(),
                    values: value,
                },
            );
        }
    }

    fn copy_to_selection(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: &AdvancedActuationTable,
        (source, source_name): (u8, &str),
        selection: &BTreeSet<u16>,
        editable: bool,
    ) {
        let slot = current.profile.slot;
        if selection.len() < 2 {
            return;
        }
        let Some(source) = self.drafts.get(&(slot, source)) else {
            ui.weak(match lang {
                Language::English => {
                    format!("Edit {source_name} to copy its changes to the selection.")
                }
                Language::Spanish => {
                    format!("Edita {source_name} para copiar los cambios a la selección.")
                }
            });
            return;
        };
        if source.expected != *current {
            return;
        }
        let original = key_values(current, source.values.key_id);
        let mut proposals = Vec::new();
        let mut incompatible = Vec::new();
        for &usage in selection {
            let Some(key) = iso_actuation_key_id(usage) else {
                incompatible.push(usage);
                continue;
            };
            let stored = key_values(current, key);
            let previous = self.drafts.get(&(slot, key));
            let value = copy_changed_values(
                previous.map_or(stored, |draft| draft.values),
                original,
                source.values,
            );
            if previous.is_some_and(|draft| draft.expected != *current)
                || current.check_change(difference(stored, value)).is_err()
            {
                incompatible.push(usage);
                continue;
            }
            if value != previous.map_or(stored, |draft| draft.values) {
                proposals.push((usage, key, stored, value));
            }
        }
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        if !incompatible.is_empty() {
            let names = incompatible
                .iter()
                .map(|usage| {
                    keys.iter()
                        .find_map(|&(id, name)| (id == *usage).then_some(name.to_owned()))
                        .unwrap_or_else(|| format!("0x{usage:02X}"))
                })
                .collect::<Vec<_>>()
                .join(", ");
            ui.weak(format!(
                "{} · {names}",
                lang.text(
                    "Review these keys' thresholds or earlier drafts",
                    "Revisa los umbrales o borradores previos de estas teclas",
                )
            ));
            return;
        }
        let count = proposals.len();
        if count == 0 {
            ui.weak(lang.text(
                "The selection already has these edited values.",
                "La selección ya tiene estos valores editados.",
            ));
            return;
        }
        let button = match (lang, count) {
            (Language::English, 1) => format!("Copy from {source_name} to 1 key"),
            (Language::English, _) => format!("Copy from {source_name} to {count} keys"),
            (Language::Spanish, 1) => format!("Copiar de {source_name} a 1 tecla"),
            (Language::Spanish, _) => format!("Copiar de {source_name} a {count} teclas"),
        };
        let recipients: Vec<_> = keys
            .iter()
            .filter_map(|&(usage, name)| proposals.iter().any(|p| p.0 == usage).then_some(name))
            .collect();
        let mut names = recipients[..recipients.len().min(5)].join(", ");
        if recipients.len() > 5 {
            names.push_str(&format!(" +{}", recipients.len() - 5));
        }
        let copy = ui
            .horizontal_wrapped(|ui| {
                let copy = ui
                    .add_enabled(editable, egui::Button::new(button))
                    .clicked();
                ui.weak(format!("{} · {names}", lang.text("Targets", "Destinos"),))
                    .on_hover_text(recipients.join(", "));
                copy
            })
            .inner;
        if copy {
            for (_, key, stored, value) in proposals {
                if stored == value {
                    self.drafts.remove(&(slot, key));
                } else {
                    self.drafts.insert(
                        (slot, key),
                        AdvancedDraft {
                            expected: current.clone(),
                            values: value,
                        },
                    );
                }
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn review_without_current(&mut self, ui: &mut egui::Ui, lang: Language, slot: u8) {
        if !self.has_draft(slot) {
            return;
        }
        let keys: Vec<_> = keyboard::named_keys(Layout::IsoEs, lang)
            .into_iter()
            .filter_map(|(usage, name)| Some((iso_actuation_key_id(usage)?, name)))
            .collect();
        self.review(ui, lang, slot, None, &keys, false);
    }

    fn review(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        current: Option<&AdvancedActuationTable>,
        keys: &[(u8, &str)],
        editable: bool,
    ) -> Option<Command> {
        if !self.has_draft(slot) {
            return None;
        }
        let saving = self.is_saving(slot);
        ui.add_space(12.0);
        settings_card(ui, |ui| {
            let mut changes = Vec::new();
            let mut discards = Vec::new();
            let mut valid = true;
            ui.heading(lang.text(
                "Review secondary and reset changes",
                "Revisar actuación secundaria y rearme",
            ));
            if current.is_none() {
                ui.weak(lang.text(
                    "Compared with the original reading. A current profile reading is needed to save.",
                    "Comparado con la lectura original. Para guardar hace falta una lectura actual del perfil.",
                ));
            }
            egui::ScrollArea::vertical()
                .id_salt(("advanced-actuation-review", slot))
                .max_height(136.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
            for (&(profile, key), draft) in &self.drafts {
                if profile != slot {
                    continue;
                }
                let original = key_values(&draft.expected, key);
                let change = difference(original, draft.values);
                let stale = current.is_some_and(|current| draft.expected != *current);
                let invalid = current.is_some_and(|current| !stale && current.check_change(change).is_err());
                valid &= !stale && !invalid;
                changes.push(change);
                let name = keys
                    .iter()
                    .find_map(|&(id, name)| (id == key).then_some(name));
                ui.push_id(key, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(name.map_or_else(|| format!("0x{key:02X}"), str::to_owned));
                        for (label, before, threshold) in [
                            (lang.text("Secondary", "Secundaria"), original.secondary, change.secondary),
                            (lang.text("Primary reset", "Rearme principal"), original.primary_reset, change.primary_reset),
                            (lang.text("Secondary reset", "Rearme secundario"), original.secondary_reset, change.secondary_reset),
                        ] {
                            if let Some(threshold) = threshold {
                                let after = threshold_label(lang, threshold);
                                let description = match before {
                                    Some(before) => lang.format_change(threshold_label(lang, before), after),
                                    None => after,
                                };
                                ui.label(format!("{label} · {description}"));
                            }
                        }
                        if stale {
                            ui.colored_label(ui.visuals().warn_fg_color, lang.text("Profile changed", "Perfil modificado"));
                        } else if invalid {
                            ui.colored_label(ui.visuals().error_fg_color, lang.text("Review threshold order", "Revisa el orden de los umbrales"))
                                .on_hover_text(lang.text(
                                    "Secondary actuation must be deeper than primary actuation. Each enabled reset must be above its actuation point.",
                                    "La actuación secundaria debe quedar más profunda que la principal. Cada rearme activado debe quedar por encima de su punto de actuación.",
                                ));
                        }
                        if ui.add_enabled(
                            !saving,
                            egui::Button::new(lang.text("Discard", "Descartar")).small(),
                        ).clicked() {
                            discards.push(key);
                        }
                    });
                });
            }
                });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let button = format!(
                    "{} {slot} ({})",
                    lang.text("Save to slot", "Guardar en ranura"),
                    changes.len()
                );
                let save = ui
                    .add_enabled(
                        current.is_some() && editable && !saving && valid && discards.is_empty(),
                        egui::Button::new(button).fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if changes.len() > 1
                    && ui
                        .add_enabled(
                            !saving,
                            egui::Button::new(lang.text("Discard all", "Descartar todo")),
                        )
                        .clicked()
                {
                    self.discard_slot_draft(slot);
                    return None;
                }
                for key in discards {
                    self.drafts.remove(&(slot, key));
                }
                let current = current?;
                save.then(|| Command::SaveAdvancedActuation {
                    expected: current.clone(),
                    changes,
                })
            })
            .inner
        })
    }
}

fn threshold_label(lang: Language, threshold: ActuationThreshold) -> String {
    if threshold.enabled {
        lang.distance(threshold.tenths_mm)
    } else {
        lang.text("Off", "Desactivado").into()
    }
}

fn rebase_values(
    original: AdvancedActuationChange,
    saved: AdvancedActuationChange,
    draft: AdvancedActuationChange,
) -> Option<AdvancedActuationChange> {
    let merge = |original, saved, draft| {
        if draft == original || draft == saved {
            Some(saved)
        } else if original == saved {
            Some(draft)
        } else {
            None
        }
    };
    Some(AdvancedActuationChange {
        key_id: draft.key_id,
        secondary: merge(original.secondary, saved.secondary, draft.secondary)?,
        primary_reset: merge(
            original.primary_reset,
            saved.primary_reset,
            draft.primary_reset,
        )?,
        secondary_reset: merge(
            original.secondary_reset,
            saved.secondary_reset,
            draft.secondary_reset,
        )?,
    })
}

fn difference(
    old: AdvancedActuationChange,
    new: AdvancedActuationChange,
) -> AdvancedActuationChange {
    let changed = |old, new| if old == new { None } else { new };
    AdvancedActuationChange {
        key_id: new.key_id,
        secondary: changed(old.secondary, new.secondary),
        primary_reset: changed(old.primary_reset, new.primary_reset),
        secondary_reset: changed(old.secondary_reset, new.secondary_reset),
    }
}

fn copy_changed_values(
    base: AdvancedActuationChange,
    original: AdvancedActuationChange,
    edited: AdvancedActuationChange,
) -> AdvancedActuationChange {
    let copy = |base: Option<ActuationThreshold>,
                old: Option<ActuationThreshold>,
                new: Option<ActuationThreshold>| {
        if old == new {
            return base;
        }
        let (Some(base), Some(old), Some(new)) = (base, old, new) else {
            return new;
        };
        Some(ActuationThreshold {
            enabled: if old.enabled != new.enabled {
                new.enabled
            } else {
                base.enabled
            },
            tenths_mm: if old.tenths_mm != new.tenths_mm {
                new.tenths_mm
            } else {
                base.tenths_mm
            },
        })
    };
    AdvancedActuationChange {
        key_id: base.key_id,
        secondary: copy(base.secondary, original.secondary, edited.secondary),
        primary_reset: copy(
            base.primary_reset,
            original.primary_reset,
            edited.primary_reset,
        ),
        secondary_reset: copy(
            base.secondary_reset,
            original.secondary_reset,
            edited.secondary_reset,
        ),
    }
}

fn key_values(table: &AdvancedActuationTable, key_id: u8) -> AdvancedActuationChange {
    let get = |entries: Option<&[ActuationEntry]>| {
        let entry = entries?.iter().find(|entry| entry.key_id == key_id)?;
        Some(ActuationThreshold {
            enabled: entry.enabled,
            tenths_mm: entry.tenths_mm,
        })
    };
    AdvancedActuationChange {
        key_id,
        secondary: get(table.secondary.as_deref()),
        primary_reset: get(table.primary_reset.as_deref()),
        secondary_reset: get(table.secondary_reset.as_deref()),
    }
}

fn thresholds(
    ui: &mut egui::Ui,
    lang: Language,
    primary: Option<ActuationEntry>,
    value: &mut AdvancedActuationChange,
) {
    ui.spacing_mut().slider_width = (ui.available_width() - 230.0).clamp(100.0, 250.0);
    let linked = value.secondary.is_some() && value.secondary_reset.is_some();
    let can_enable = linked && primary.is_some_and(|entry| entry.enabled && entry.tenths_mm < 40);
    egui::Grid::new("secondary-thresholds")
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            if let Some(reset) = &mut value.primary_reset {
                threshold_row(
                    ui,
                    lang,
                    lang.text("Primary reset", "Rearme principal"),
                    reset,
                    0,
                    Some(true),
                );
            }
            if let Some(secondary) = &mut value.secondary {
                let was_enabled = secondary.enabled;
                threshold_row(
                    ui,
                    lang,
                    lang.text("Secondary actuation", "Actuación secundaria"),
                    secondary,
                    1,
                    Some(can_enable || was_enabled),
                );
                if was_enabled != secondary.enabled
                    && let Some(reset) = &mut value.secondary_reset
                {
                    reset.enabled = secondary.enabled;
                    if secondary.enabled
                        && let Some(primary) = primary
                    {
                        prepare_secondary(primary.tenths_mm, secondary, reset);
                    }
                }
            }
            if let Some(reset) = &mut value.secondary_reset {
                threshold_row(
                    ui,
                    lang,
                    lang.text("Secondary reset", "Rearme secundario"),
                    reset,
                    0,
                    (!linked).then_some(true),
                );
            }
        });
    if !can_enable && value.secondary.is_some_and(|entry| !entry.enabled) {
        ui.weak(if linked {
            lang.text(
                "Enable primary actuation and set it below 4.0 mm to add a secondary point.",
                "Activa la actuación principal a menos de 4,0 mm para añadir el punto secundario.",
            )
        } else {
            lang.text(
                "This profile has no secondary reset entry for this key.",
                "Este perfil no tiene un registro de rearme secundario para esta tecla.",
            )
        });
    }
}

fn prepare_secondary(
    primary: u8,
    secondary: &mut ActuationThreshold,
    reset: &mut ActuationThreshold,
) {
    if secondary.tenths_mm <= primary {
        secondary.tenths_mm = 35.max(primary + 1);
        reset.tenths_mm = secondary.tenths_mm - 1;
    }
    if reset.tenths_mm >= secondary.tenths_mm {
        reset.tenths_mm = secondary.tenths_mm - 1;
    }
}

fn threshold_row(
    ui: &mut egui::Ui,
    lang: Language,
    label: &str,
    threshold: &mut ActuationThreshold,
    min: u8,
    toggle: Option<bool>,
) {
    let label = if let Some(allowed) = toggle {
        ui.add_enabled(allowed, egui::Checkbox::new(&mut threshold.enabled, label))
    } else {
        ui.label(label)
    };
    ui.add(distance_slider(lang, &mut threshold.tenths_mm, min..=40).trailing_fill(true))
        .labelled_by(label.id);
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_selection_keeps_the_advanced_editor_on_a_selected_key() {
        let w = iso_actuation_key_id(0x1a).unwrap();
        let a = iso_actuation_key_id(0x04).unwrap();
        let s = iso_actuation_key_id(0x16).unwrap();
        let d = iso_actuation_key_id(0x07).unwrap();
        let zero = iso_actuation_key_id(0x27).unwrap();
        let keys = [(zero, "0"), (w, "W"), (a, "A"), (s, "S"), (d, "D")];
        let mut editor = AdvancedActuationEditor {
            key: Some(zero),
            ..Default::default()
        };
        let wasd = BTreeSet::from([0x1a, 0x04, 0x16, 0x07]);
        editor.follow_selection(&keys, &wasd);
        assert_eq!(editor.selected_key(), Some(w));

        editor.key = Some(d);
        editor.follow_selection(&keys, &wasd);
        assert_eq!(editor.selected_key(), Some(d));
        editor.follow_selection(&keys, &BTreeSet::from([0x04, 0x07]));
        assert_eq!(editor.selected_key(), Some(d));
        editor.follow_selection(&keys, &BTreeSet::from([0x04]));
        assert_eq!(editor.selected_key(), Some(a));
    }

    #[test]
    fn write_feedback_follows_the_registered_keyboard_and_slot() {
        let keyboard = |serial: &str| {
            serde_json::from_value::<KeyboardId>(serde_json::json!({
                "vid": corsair_devices::VID,
                "pid": corsair_devices::PID,
                "serial": serial
            }))
            .unwrap()
        };
        let paired = keyboard("TEST-K70-01");
        let other = keyboard("TEST-K70-02");
        let mut editor = AdvancedActuationEditor::default();
        editor.write_started(paired.clone(), 5);
        assert!(editor.is_saving(5));
        assert!(!editor.is_saving(1));
        assert!(!editor.write_finished(Some(&paired), 1, Ok(())));
        assert!(!editor.write_finished(Some(&other), 5, Ok(())));
        assert!(editor.is_saving(5));
        assert!(editor.write_feedback.is_empty());

        assert!(editor.write_finished(Some(&paired), 5, Err("A reset table did not verify")));
        assert!(!editor.is_saving(5));
        assert_eq!(
            editor.write_feedback[&5].as_ref().unwrap_err(),
            "A reset table did not verify"
        );
        assert!(!editor.write_feedback.contains_key(&1));

        editor.write_started(paired.clone(), 1);
        assert!(editor.write_finished(Some(&paired), 1, Ok(())));
        assert_eq!(editor.write_feedback[&1], Ok(()));
        assert!(editor.write_feedback[&5].is_err());
        editor.write_started(paired, 5);
        assert!(!editor.write_feedback.contains_key(&5));
    }

    #[test]
    fn refreshing_advanced_thresholds_keeps_independent_edits_and_detects_conflicts() {
        let threshold = |tenths_mm| {
            Some(ActuationThreshold {
                enabled: true,
                tenths_mm,
            })
        };
        let original = AdvancedActuationChange {
            key_id: 0x1a,
            secondary: threshold(35),
            primary_reset: threshold(17),
            secondary_reset: threshold(30),
        };
        let draft = AdvancedActuationChange {
            secondary: threshold(36),
            primary_reset: threshold(15),
            ..original
        };
        // A primary actuation write refreshes the snapshot without touching these fields.
        assert_eq!(rebase_values(original, original, draft), Some(draft));

        let saved = AdvancedActuationChange {
            secondary: threshold(36),
            secondary_reset: threshold(29),
            ..original
        };
        let rebased = rebase_values(original, saved, draft).unwrap();
        assert_eq!(
            difference(saved, rebased),
            AdvancedActuationChange {
                key_id: original.key_id,
                primary_reset: threshold(15),
                ..Default::default()
            }
        );

        let conflicting = AdvancedActuationChange {
            primary_reset: threshold(14),
            ..saved
        };
        assert_eq!(rebase_values(original, conflicting, draft), None);
        assert_eq!(
            rebase_values(
                original,
                AdvancedActuationChange {
                    primary_reset: None,
                    ..saved
                },
                draft
            ),
            None
        );
    }

    #[test]
    fn copying_a_draft_preserves_the_targets_unedited_flags_and_distances() {
        let threshold = |enabled, tenths_mm| Some(ActuationThreshold { enabled, tenths_mm });
        let original = AdvancedActuationChange {
            key_id: 4,
            secondary: threshold(false, 35),
            primary_reset: threshold(true, 17),
            secondary_reset: threshold(false, 30),
        };
        let edited = AdvancedActuationChange {
            secondary: threshold(true, 35),
            primary_reset: threshold(true, 16),
            secondary_reset: threshold(true, 30),
            ..original
        };
        let target = AdvancedActuationChange {
            key_id: 7,
            secondary: threshold(false, 33),
            primary_reset: threshold(false, 19),
            secondary_reset: threshold(false, 23),
        };
        assert_eq!(
            copy_changed_values(target, original, edited),
            AdvancedActuationChange {
                key_id: 7,
                secondary: threshold(true, 33),
                primary_reset: threshold(false, 16),
                secondary_reset: threshold(true, 23),
            }
        );
    }

    #[test]
    fn enabling_secondary_moves_a_conflicting_stored_threshold_below_primary() {
        for (primary, previous, prior_reset, depth, release) in [
            (20, 20, 19, 35, 34),
            (20, 30, 29, 30, 29),
            (39, 38, 40, 40, 39),
        ] {
            let mut secondary = ActuationThreshold {
                enabled: true,
                tenths_mm: previous,
            };
            let mut reset = ActuationThreshold {
                enabled: true,
                tenths_mm: prior_reset,
            };
            prepare_secondary(primary, &mut secondary, &mut reset);
            assert_eq!(secondary.tenths_mm, depth);
            assert_eq!(reset.tenths_mm, release);
        }
    }
}

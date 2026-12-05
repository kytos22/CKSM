use crate::{
    game_mode_editor::distance_slider, keyboard, language::Language, peripheral_editor::Draft,
};
use corsair_devices::{
    ActuationEntry, ActuationTable, AdvancedActuationTable, ProfileSlot, iso_actuation_key_id,
    iso_actuation_usage,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct PrimaryActuationEditor {
    draft: Option<PrimaryActuationDraft>,
    review_open: bool,
}

struct PrimaryActuationDraft {
    profile: ProfileSlot,
    changes: BTreeMap<u8, Draft<u8>>,
}

impl PrimaryActuationDraft {
    fn matches_profile(&self, table: &ActuationTable) -> bool {
        self.profile.slot == table.profile.slot
            && self.profile.descriptor_resource == table.profile.descriptor_resource
            && self.profile.primary_actuation_resource == table.profile.primary_actuation_resource
    }
}

fn enabled_point(table: &ActuationTable, key_id: u8) -> Option<u8> {
    table
        .entries
        .iter()
        .find(|entry| entry.enabled && entry.key_id == key_id)
        .map(|entry| entry.tenths_mm)
}

impl PrimaryActuationEditor {
    pub(super) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    fn preview(&self, entry: &ActuationEntry) -> u8 {
        self.draft
            .as_ref()
            .and_then(|draft| draft.changes.get(&entry.key_id))
            .map_or(entry.tenths_mm, |draft| draft.value)
    }

    fn set_points(&mut self, current: &ActuationTable, entries: &[&ActuationEntry], point: u8) {
        let draft = self.draft.get_or_insert_with(|| PrimaryActuationDraft {
            profile: current.profile.clone(),
            changes: BTreeMap::new(),
        });
        for &entry in entries {
            if entry.tenths_mm == point {
                draft.changes.remove(&entry.key_id);
            } else {
                draft.changes.insert(
                    entry.key_id,
                    Draft {
                        expected: entry.tenths_mm,
                        value: point,
                    },
                );
            }
        }
        self.clear_empty_draft();
    }

    fn observe(&mut self, current: &ActuationTable) {
        if let Some(draft) = &mut self.draft
            && draft.matches_profile(current)
        {
            draft
                .changes
                .retain(|&id, point| enabled_point(current, id) != Some(point.value));
        }
        self.clear_empty_draft();
    }

    fn clear_empty_draft(&mut self) {
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.changes.is_empty())
        {
            self.draft = None;
            self.review_open = false;
        }
    }

    pub(super) fn footer(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        table: &ActuationTable,
        selected: &BTreeSet<u16>,
        can_save: bool,
        saving: bool,
    ) -> Option<ActuationTable> {
        self.observe(table);
        let entries: Vec<_> = table
            .entries
            .iter()
            .filter(|entry| {
                entry.enabled
                    && iso_actuation_usage(entry.key_id)
                        .is_some_and(|usage| selected.contains(&usage))
            })
            .collect();
        let changed_profile = self
            .draft
            .as_ref()
            .is_some_and(|draft| !draft.matches_profile(table));
        let conflicts: BTreeSet<_> = self
            .draft
            .iter()
            .flat_map(|draft| {
                draft.changes.iter().filter_map(|(&id, baseline)| {
                    (changed_profile || enabled_point(table, id) != Some(baseline.expected))
                        .then_some(id)
                })
            })
            .collect();
        if let Some(first) = entries.first() {
            let point = self.preview(first);
            let mut value = point.clamp(1, 40);
            let mixed = entries.iter().any(|entry| self.preview(entry) != point);
            let drafted = entries
                .iter()
                .any(|entry| self.preview(entry) != entry.tenths_mm);
            ui.horizontal_wrapped(|ui| {
                if entries.len() == 1
                    && let Some((_, name)) = keyboard::named_keys(Layout::IsoEs, lang)
                        .into_iter()
                        .find(|(usage, _)| Some(*usage) == iso_actuation_usage(first.key_id))
                {
                    ui.strong(name);
                } else {
                    let label = lang.text("selected keys", "teclas seleccionadas");
                    ui.label(format!("{} {label}", entries.len()));
                }
                if mixed {
                    ui.weak(lang.text("Mixed values", "Valores distintos"));
                } else {
                    let status = if drafted {
                        lang.text("Draft", "Borrador")
                    } else {
                        lang.text("Stored", "Guardado")
                    };
                    ui.weak(format!("{status} {}", lang.distance(point)));
                }
                ui.separator();
                ui.spacing_mut().slider_width = (ui.available_width() - 320.0).clamp(96.0, 170.0);
                let label = ui.label(lang.text("Press point", "Punto de pulsación"));
                let editable = !changed_profile
                    && !saving
                    && entries
                        .iter()
                        .all(|entry| !conflicts.contains(&entry.key_id));
                let edited = ui
                    .add_enabled(editable, distance_slider(lang, &mut value, 1..=40))
                    .labelled_by(label.id)
                    .changed();
                let use_for_selection = mixed
                    && ui
                        .add_enabled(
                            editable,
                            egui::Button::new(
                                lang.text("Use for selection", "Usar en la selección"),
                            ),
                        )
                        .clicked();
                if edited || use_for_selection {
                    self.set_points(table, &entries, value);
                    ui.ctx().request_repaint();
                }
            });
        } else {
            ui.weak(lang.text(
                "Select a magnetic key to set its press point.",
                "Selecciona una tecla magnética para ajustar su punto de pulsación.",
            ));
        }
        let save = self.draft_actions(ui, lang, can_save && conflicts.is_empty(), saving);
        if changed_profile {
            ui.weak(lang.text(
                "The profile's actuation table changed. Discard its draft to edit the new table.",
                "Cambió la tabla de actuación del perfil. Descarta su borrador para editar la tabla nueva.",
            ));
        } else if !conflicts.is_empty() {
            ui.weak(lang.text(
                "Review the keys whose saved points changed.",
                "Revisa las teclas cuyos puntos guardados cambiaron.",
            ));
        }
        let draft = self.draft.as_ref().filter(|_| save)?;
        let mut proposed = table.clone();
        for entry in &mut proposed.entries {
            if let Some(point) = draft.changes.get(&entry.key_id) {
                entry.tenths_mm = point.value;
            }
        }
        Some(proposed)
    }

    pub(super) fn draft_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        can_save: bool,
        saving: bool,
    ) -> bool {
        let Some(count) = self.draft.as_ref().map(|draft| draft.changes.len()) else {
            return false;
        };
        let (save, discard) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(match (lang, count) {
                    (Language::English, 1) => "1 key with changes".to_owned(),
                    (Language::English, _) => format!("{count} keys with changes"),
                    (Language::Spanish, 1) => "1 tecla con cambios".to_owned(),
                    (Language::Spanish, _) => format!("{count} teclas con cambios"),
                });
                if ui
                    .button(lang.text("Review primary changes", "Revisar actuación principal"))
                    .clicked()
                {
                    self.review_open = true;
                    ui.ctx().request_repaint();
                }
                let apply = egui::Button::new(lang.text("Save to profile", "Guardar en el perfil"))
                    .fill(ui.visuals().selection.bg_fill);
                let save = ui
                    .add_enabled(can_save && !saving, apply)
                    .on_disabled_hover_text(lang.text(
                        "Saving requires the current keyboard profile in hardware mode.",
                        "Para guardar necesitas el perfil actual del teclado en modo hardware.",
                    ))
                    .clicked();
                let discard = ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(lang.text("Discard", "Descartar")),
                    )
                    .clicked();
                if saving {
                    ui.spinner();
                    ui.weak(lang.text("Saving and verifying…", "Guardando y verificando…"));
                }
                (save, discard)
            })
            .inner;
        if discard {
            self.draft = None;
            self.review_open = false;
            ui.ctx().request_repaint();
            return false;
        }
        save
    }

    pub(super) fn review(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<&ActuationTable>,
        advanced: Option<&AdvancedActuationTable>,
        saving: bool,
    ) {
        if !self.review_open {
            return;
        }
        let Some(draft) = &mut self.draft else {
            return;
        };
        let same_profile = current.filter(|table| draft.matches_profile(table));
        let advanced = advanced
            .filter(|table| same_profile.is_some_and(|primary| table.profile == primary.profile));
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let review = egui::Modal::new(egui::Id::unique((
            "primary-actuation-draft",
            draft.profile.slot,
        )))
        .show(ctx, |ui| {
            ui.set_width((viewport.width() - 48.0).clamp(270.0, 620.0));
            ui.heading(lang.text("Primary actuation draft", "Borrador de actuación principal"));
            ui.weak(crate::profile_settings::slot_label(
                lang,
                std::slice::from_ref(&draft.profile),
                draft.profile.slot,
            ));
            ui.add_space(8.0);
            let mut restore = None;
            let mut keep = None;
            egui::ScrollArea::vertical()
                .max_height((viewport.height() - 150.0).clamp(110.0, 420.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (usage, name) in keyboard::named_keys(Layout::IsoEs, lang) {
                        let Some(id) = iso_actuation_key_id(usage) else {
                            continue;
                        };
                        let Some(&point) = draft.changes.get(&id) else {
                            continue;
                        };
                        let confirmed = same_profile.and_then(|table| enabled_point(table, id));
                        let conflict =
                            confirmed.is_some_and(|confirmed| confirmed != point.expected);
                        ui.push_id(id, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(name);
                                let saved = lang.distance(confirmed.unwrap_or(point.expected));
                                let proposed = lang.distance(point.value);
                                if conflict {
                                    ui.label(match lang {
                                        Language::English => {
                                            format!("On keyboard {saved} · Draft {proposed}")
                                        }
                                        Language::Spanish => {
                                            format!("En el teclado {saved} · Borrador {proposed}")
                                        }
                                    });
                                    if ui
                                        .add_enabled(
                                            !saving,
                                            egui::Button::new(
                                                lang.text("Keep draft", "Conservar borrador"),
                                            )
                                            .small(),
                                        )
                                        .clicked()
                                        && let Some(confirmed) = confirmed
                                    {
                                        keep = Some((id, confirmed));
                                    }
                                } else {
                                    ui.label(lang.format_change(saved, proposed));
                                    if current.is_some() && confirmed.is_none() {
                                        ui.weak(
                                            lang.text("Key unavailable", "Tecla no disponible"),
                                        );
                                    }
                                }
                                let label = if conflict {
                                    lang.text("Use keyboard value", "Usar valor del teclado")
                                        .to_owned()
                                } else {
                                    format!("{} {name}", lang.text("Restore", "Restaurar"))
                                };
                                if ui
                                    .add_enabled(!saving, egui::Button::new(label).small())
                                    .clicked()
                                {
                                    restore = Some(id);
                                }
                            });
                            if let Some(table) = advanced {
                                show_thresholds_crossed(ui, lang, table, id, point.value);
                            }
                        });
                    }
                });
            if let Some(id) = restore {
                draft.changes.remove(&id);
                ui.ctx().request_repaint();
            }
            if let Some((id, confirmed)) = keep
                && let Some(point) = draft.changes.get_mut(&id)
            {
                point.expected = confirmed;
                ui.ctx().request_repaint();
            }
            ui.add_space(6.0);
            ui.button(lang.text("Back to editing", "Volver a la edición"))
                .clicked()
        });
        if review.inner || review.should_close() {
            self.review_open = false;
            ui.ctx().request_repaint();
        }
        self.clear_empty_draft();
    }
}

fn show_thresholds_crossed(
    ui: &mut egui::Ui,
    lang: Language,
    table: &AdvancedActuationTable,
    key_id: u8,
    proposed: u8,
) {
    let enabled = |entries: Option<&[ActuationEntry]>| {
        entries?
            .iter()
            .find(|entry| entry.enabled && entry.key_id == key_id)
            .map(|entry| entry.tenths_mm)
    };
    if let Some(reset) = enabled(table.primary_reset.as_deref()).filter(|&value| proposed <= value)
    {
        let reset = lang.distance(reset);
        ui.colored_label(ui.visuals().warn_fg_color, match lang {
            Language::English => format!("Saved primary reset {reset} is at or above the draft press point."),
            Language::Spanish => format!("El rearme principal guardado ({reset}) iguala o supera el punto de pulsación del borrador."),
        });
    }
    if let Some(secondary) = enabled(table.secondary.as_deref()).filter(|&value| proposed >= value)
    {
        let secondary = lang.distance(secondary);
        ui.colored_label(ui.visuals().warn_fg_color, match lang {
            Language::English => format!("Saved secondary actuation {secondary} is at or below the draft press point."),
            Language::Spanish => format!("La actuación secundaria guardada ({secondary}) iguala o queda por debajo del punto de pulsación del borrador."),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_changes_accumulate_across_selections_and_keep_the_original_table() {
        let key = |usage, tenths_mm| ActuationEntry {
            key_id: iso_actuation_key_id(usage).unwrap(),
            enabled: true,
            tenths_mm,
        };
        let table = ActuationTable {
            profile: ProfileSlot {
                slot: 1,
                name: "Profile 1".into(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            entries: vec![key(0x1a, 20), key(0x04, 25), key(0x16, 30), key(0x07, 35)],
        };
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut editor = PrimaryActuationEditor::default();
        let mut render = |current: &ActuationTable,
                          selected: &BTreeSet<u16>,
                          pos: Option<egui::Pos2>,
                          saving| {
            let events = pos.map_or_else(Vec::new, |pos| {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            });
            let lang = Language::Spanish;
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = editor.footer(ui, lang, current, selected, true, saving);
                    editor.review(ui, lang, Some(current), None, saving);
                },
            );
            output.textures_delta.clear();
            (output, action)
        };
        let locate = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let use_value = "Usar en la selección";
        let save = "Guardar en el perfil";
        let first = BTreeSet::from([0x1a, 0x04]);
        let second = BTreeSet::from([0x16, 0x07]);
        let none = BTreeSet::new();
        let (initial, action) = render(&table, &first, None, false);
        assert!(action.is_none() && locate(&initial, save).is_none());
        assert!(
            render(&table, &first, locate(&initial, use_value), false)
                .1
                .is_none()
        );
        let (next, _) = render(&table, &second, None, false);
        assert!(
            render(&table, &second, locate(&next, use_value), false)
                .1
                .is_none()
        );

        let (staged, _) = render(&table, &none, None, false);
        assert!(locate(&staged, "2 teclas con cambios").is_some());
        let mut expected = table.clone();
        expected.entries[1].tenths_mm = 20;
        expected.entries[3].tenths_mm = 30;
        assert_eq!(
            render(&table, &none, locate(&staged, save), false).1,
            Some(expected.clone())
        );

        let (writing, _) = render(&table, &none, None, true);
        assert!(
            render(&table, &none, locate(&writing, "Descartar"), true)
                .1
                .is_none()
        );
        let (ready, _) = render(&table, &none, None, false);
        render(
            &table,
            &none,
            locate(&ready, "Revisar actuación principal"),
            false,
        );
        let (review, _) = render(&table, &none, None, false);
        let restore = locate(&review, "Restaurar A").expect("The review shows A");
        render(&table, &none, Some(restore), false);
        let (after_restore, _) = render(&table, &none, None, false);
        assert!(locate(&after_restore, "1 tecla con cambios").is_some());
        let back = "Volver a la edición";
        assert!(
            render(&table, &none, locate(&after_restore, back), false)
                .1
                .is_none()
        );
        let (after_restore, _) = render(&table, &none, None, false);
        expected.entries[1] = table.entries[1];
        assert_eq!(
            render(&table, &none, locate(&after_restore, save), false).1,
            Some(expected)
        );

        let mut newer = table;
        newer.entries[2].tenths_mm = 29;
        let (ready, _) = render(&newer, &none, None, false);
        let mut combined = newer.clone();
        combined.entries[3].tenths_mm = 30;
        assert_eq!(
            render(&newer, &none, locate(&ready, save), false).1,
            Some(combined.clone())
        );

        newer.entries[3].tenths_mm = 37;
        let (stale, _) = render(&newer, &none, None, false);
        assert!(
            render(&newer, &none, locate(&stale, save), false)
                .1
                .is_none()
        );
        let (stale, _) = render(&newer, &none, None, false);
        render(
            &newer,
            &none,
            locate(&stale, "Revisar actuación principal"),
            false,
        );
        let (review, _) = render(&newer, &none, None, false);
        assert!(locate(&review, "En el teclado 3,7 mm · Borrador 3,0 mm").is_some());
        let keep = locate(&review, "Conservar borrador").expect("The review offers to keep D");
        assert!(render(&newer, &none, Some(keep), false).1.is_none());
        let (review, _) = render(&newer, &none, None, false);
        assert!(
            render(&newer, &none, locate(&review, back), false)
                .1
                .is_none()
        );
        let (resolved, _) = render(&newer, &none, None, false);
        assert_eq!(
            render(&newer, &none, locate(&resolved, save), false).1,
            Some(combined)
        );

        let mut replacement = newer.clone();
        replacement.profile.primary_actuation_resource += 1;
        let (replaced, _) = render(&replacement, &none, None, false);
        assert!(locate(&replaced, "Conservar borrador").is_none());
        assert!(
            render(&replacement, &none, locate(&replaced, save), false)
                .1
                .is_none()
        );

        newer.entries[3].tenths_mm = 30;
        let (confirmed, _) = render(&newer, &none, None, false);
        assert!(locate(&confirmed, save).is_none());
    }
}

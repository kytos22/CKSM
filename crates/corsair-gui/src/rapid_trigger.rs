use crate::{App, keyboard, language::Language, performance_ui::settings_card, worker::Command};
use corsair_devices::{
    ActuationEntry, AdvancedActuationTable, LightingMode, RapidTriggerEntry, RapidTriggerMode,
    RapidTriggerSource, RapidTriggerTable, Region, iso_actuation_key_id, iso_actuation_usage,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

mod merge_review;
use merge_review::{ConflictReview, merge_changes};

#[derive(Default)]
pub(super) struct RapidTriggerEditor {
    selection: BTreeSet<u16>,
    multi_select: bool,
    draft: Option<RapidTriggerDraft>,
    review_open: bool,
}

struct RapidTriggerDraft {
    expected: RapidTriggerTable,
    changes: BTreeMap<u8, RapidTriggerEntry>,
    conflict: Option<ConflictReview>,
}

impl App {
    pub(super) fn rapid_trigger_source(&self) -> Option<RapidTriggerSource> {
        if self.rapid_trigger_live {
            Some(RapidTriggerSource::Live)
        } else {
            self.edit_profile_slot().map(RapidTriggerSource::Profile)
        }
    }

    pub(super) fn invalidate_rapid_trigger(&mut self) {
        self.rapid_trigger_table = None;
        self.rapid_trigger_error = None;
        self.next_device_read = None;
    }

    pub(super) fn finish_profile_rapid_trigger_save(
        &mut self,
        result: Result<RapidTriggerTable, String>,
    ) {
        self.memory_pending = false;
        self.next_device_read = None;
        let Some((keyboard, slot)) = self.rapid_trigger_write.take() else {
            return;
        };
        if self.paired.as_ref() != Some(&keyboard) {
            return;
        }
        let editing_slot = self.rapid_trigger_source() == Some(RapidTriggerSource::Profile(slot));
        let result = match result {
            Ok(table) => {
                if let Some(editor) = self.rapid_trigger_editors.get_mut(&slot) {
                    editor.draft = None;
                    editor.review_open = false;
                }
                if editing_slot && self.control_present() {
                    self.rapid_trigger_table = Some(table);
                    self.rapid_trigger_error = None;
                }
                Ok(())
            }
            Err(error) => {
                if editing_slot {
                    self.rapid_trigger_table = None;
                }
                Err(error)
            }
        };
        self.rapid_trigger_feedback = Some((slot, result));
    }

    fn verified_rapid_trigger_firmware(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|snapshot| {
            let identity = &snapshot.identity;
            identity.region == Region::Iso
                && (
                    identity.firmware.major,
                    identity.firmware.minor,
                    identity.firmware.build,
                ) == (1, 12, 54)
        })
    }

    fn rapid_trigger_is_saving(&self, slot: u8) -> bool {
        self.rapid_trigger_write
            .as_ref()
            .is_some_and(|(_, writing)| *writing == slot)
    }

    pub(super) fn rapid_trigger_footer(&mut self, ui: &mut egui::Ui) {
        let Some(slot) = self
            .keyboard_review_slot()
            .filter(|_| !self.rapid_trigger_live)
        else {
            return;
        };
        let saving = self.rapid_trigger_is_saving(slot);
        let feedback = self
            .rapid_trigger_feedback
            .as_ref()
            .filter(|(saved_slot, _)| *saved_slot == slot)
            .map(|(_, result)| result);
        let draft = self
            .rapid_trigger_editors
            .get(&slot)
            .and_then(|editor| editor.draft.as_ref());
        if draft.is_none() && feedback.is_none() {
            return;
        }
        let lang = self.language;
        let table = self.rapid_trigger_table.as_ref().filter(|table| {
            table
                .profile
                .as_ref()
                .is_some_and(|profile| profile.slot == slot)
        });
        let stale =
            matches!((table, draft), (Some(table), Some(draft)) if *table != draft.expected);
        let block = if saving {
            Some(lang.text("Saving and verifying…", "Guardando y verificando…"))
        } else if !self.control_present() {
            Some(lang.text(
                "Reconnect the keyboard to save.",
                "Reconecta el teclado para guardar.",
            ))
        } else if self.edit_profile_slot() != Some(slot)
            || table.is_none()
            || self.rapid_trigger_error.is_some()
            || !self.can_read_memory()
        {
            Some(lang.text(
                "Waiting for the slot readout…",
                "Esperando la lectura de la ranura…",
            ))
        } else if !self.verified_rapid_trigger_firmware() {
            Some(lang.text(
                "Saving requires the supported ISO firmware.",
                "Para guardar se necesita el firmware ISO compatible.",
            ))
        } else if self
            .lighting
            .is_none_or(|lighting| lighting.mode != LightingMode::Hardware)
        {
            Some(lang.text(
                "Switch to hardware mode to save.",
                "Activa el modo hardware para guardar.",
            ))
        } else if stale {
            Some(if draft.is_some_and(|draft| draft.conflict.is_some()) {
                lang.text(
                    "Some settings changed on the keyboard. Review changes to choose which values to keep.",
                    "Algunos ajustes cambiaron en el teclado. Revisa los cambios para elegir qué valores conservar.",
                )
            } else {
                lang.text(
                    "The stored Rapid Trigger table changed. Review or discard the draft.",
                    "La tabla de Rapid Trigger de la ranura cambió. Revisa o descarta el borrador.",
                )
            })
        } else {
            None
        };
        let action = egui::Panel::bottom("rapid-trigger-draft-actions")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Rapid Trigger");
                    ui.weak(crate::profile_settings::slot_label(lang, &self.slots, slot));
                    if saving {
                        ui.spinner();
                    }
                });
                match feedback {
                    Some(Err(error)) => {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    Some(Ok(())) if draft.is_none() => {
                        ui.weak(lang.text(
                            "Saved and verified on the keyboard.",
                            "Guardado y verificado en el teclado.",
                        ));
                    }
                    _ => {}
                }
                draft.and_then(|draft| draft_bar(ui, lang, draft.changes.len(), block, saving))
            })
            .inner;
        let Some(action) = action else {
            return;
        };
        let Some(editor) = self.rapid_trigger_editors.get_mut(&slot) else {
            return;
        };
        match action {
            DraftAction::Review => editor.review_open = true,
            DraftAction::Discard => {
                editor.draft = None;
                editor.review_open = false;
            }
            DraftAction::Save => {
                let Some((keyboard, draft)) = self.paired.clone().zip(editor.draft.as_ref()) else {
                    return;
                };
                let command = Command::SaveProfileRapidTrigger {
                    expected: draft.expected.clone(),
                    proposed: draft.changes.values().cloned().collect(),
                };
                if self.command(command) {
                    self.memory_pending = true;
                    self.rapid_trigger_write = Some((keyboard, slot));
                    self.rapid_trigger_feedback = None;
                }
            }
        }
        ui.ctx().request_repaint();
    }

    pub(super) fn rapid_trigger_page(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        if self.actuation_usage(ui, !self.rapid_trigger_live) {
            return;
        }
        let prior = self.rapid_trigger_live;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.memory_pending, |ui| {
                ui.selectable_value(
                    &mut self.rapid_trigger_live,
                    false,
                    lang.text("Saved settings", "Ajustes guardados"),
                );
                ui.selectable_value(
                    &mut self.rapid_trigger_live,
                    true,
                    lang.text("Live reading", "Lectura activa"),
                );
            });
        });
        if prior != self.rapid_trigger_live {
            self.invalidate_rapid_trigger();
            ui.ctx().request_repaint();
        }
        let source = self
            .rapid_trigger_source()
            .or_else(|| self.keyboard_review_slot().map(RapidTriggerSource::Profile));
        let Some(source) = source else {
            if self.control_present() {
                ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            } else {
                ui.label(self.status());
            }
            return;
        };
        if let Some(error) = &self.rapid_trigger_error {
            ui.weak(error);
        }
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        let connected = self.control_present();
        let Some(table) = self.rapid_trigger_table.as_ref().filter(|_| connected) else {
            if !connected {
                ui.label(self.status());
            } else if self.rapid_trigger_error.is_none() {
                ui.weak(lang.text("Reading Rapid Trigger…", "Leyendo Rapid Trigger…"));
            }
            if let RapidTriggerSource::Profile(slot) = source {
                let saving = self.rapid_trigger_is_saving(slot);
                if let Some(editor) = self.rapid_trigger_editors.get_mut(&slot) {
                    editor.review_draft(ui, lang, &names, None, saving);
                }
            }
            return;
        };
        ui.add_space(8.0);
        let in_hardware_mode = self
            .lighting
            .is_some_and(|lighting| lighting.mode == LightingMode::Hardware);
        let accent = self.accent();
        if let Some(profile) = &table.profile {
            let supported = self.verified_rapid_trigger_firmware();
            let editable =
                in_hardware_mode && self.can_read_memory() && self.rapid_trigger_error.is_none();
            let saving = self.rapid_trigger_is_saving(profile.slot);
            let editor = self.rapid_trigger_editors.entry(profile.slot).or_default();
            if supported {
                editor.show(ui, lang, table, &names, editable, accent);
                if !in_hardware_mode && !editor.has_draft() {
                    ui.weak(lang.text(
                        "Switch the keyboard to hardware mode to save.",
                        "Activa el modo hardware del teclado para guardar.",
                    ));
                }
            }
            editor.review_draft(
                ui,
                lang,
                &names,
                self.rapid_trigger_error.is_none().then_some(table),
                saving,
            );
            ui.add_space(12.0);
        }
        egui::CollapsingHeader::new(lang.text("All key settings", "Ajustes de todas las teclas"))
            .id_salt(("rapid-trigger-key-settings", table.profile.is_none()))
            .default_open(table.profile.is_none())
            .show(ui, |ui| rapid_trigger_readings(ui, lang, table, &names));
    }
}

impl RapidTriggerEditor {
    pub(super) fn select_keys(&mut self, selection: BTreeSet<u16>) {
        self.selection = selection;
    }

    pub(super) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn reconcile(&mut self, current: &RapidTriggerTable, lang: Language) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        if draft
            .conflict
            .as_ref()
            .is_some_and(|review| &review.saved == current)
        {
            return;
        }
        draft.conflict = None;
        if draft.expected == *current || !draft.expected.same_profile_resource(current) {
            return;
        }
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        let Some(merged) = merge_changes(
            lang,
            &names,
            &draft.expected.entries,
            &current.entries,
            &draft.changes,
            &[],
        ) else {
            return;
        };
        if merged.conflicts.is_empty() {
            draft.expected = current.clone();
            draft.changes = merged.changes;
            self.clear_empty_draft();
        } else {
            draft.conflict = Some(ConflictReview::new(current.clone()));
        }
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

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        table: &RapidTriggerTable,
        names: &[(u16, &'static str)],
        editable: bool,
        accent: egui::Color32,
    ) {
        let stale = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.expected != *table);
        let available: BTreeSet<_> = table
            .entries
            .iter()
            .filter_map(|entry| iso_actuation_usage(entry.key_id))
            .collect();
        self.selection.retain(|usage| available.contains(usage));

        settings_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut self.multi_select,
                    lang.text("Multi-select", "Selección múltiple"),
                )
                .on_hover_text(lang.text(
                    "Click to add or remove a key. Ctrl and Shift also work.",
                    "Haz clic para añadir o quitar teclas. También puedes usar Ctrl o Mayús.",
                ));
                keyboard::selection_menu(
                    ui,
                    lang,
                    &mut self.selection,
                    &available,
                    lang.text("All magnetic keys", "Todas las teclas magnéticas"),
                );
                keyboard::clear_selection(ui, lang, &mut self.selection);
            });
            let marked = table
                .entries
                .iter()
                .filter(|entry| self.preview(entry).mode != RapidTriggerMode::Disabled)
                .filter_map(|entry| iso_actuation_usage(entry.key_id))
                .collect();
            ui.add_space(6.0);
            let draw_keyboard = |editor: &mut Self, ui: &mut egui::Ui| {
                ui.set_max_width(ui.available_width().min(745.0));
                keyboard::show(
                    ui,
                    Layout::IsoEs,
                    &mut editor.selection,
                    keyboard::View::Select {
                        available: &available,
                        marked: &marked,
                        multi_select: editor.multi_select,
                        mark_label: lang.text(
                            "Rapid Trigger enabled in preview",
                            "Rapid Trigger activado en la vista previa",
                        ),
                    },
                    accent,
                    lang,
                );
            };
            let width = ui.available_width();
            if width >= 820.0 {
                let gap = 16.0;
                let controls_width = (width * 0.32).max(268.0);
                let keyboard_width = width - controls_width - gap;
                let control_spacing = ui.spacing().item_spacing.x;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let column = egui::Layout::top_down(egui::Align::Min);
                    ui.allocate_ui_with_layout(egui::vec2(keyboard_width, 0.0), column, |ui| {
                        ui.set_width(keyboard_width);
                        draw_keyboard(self, ui);
                    });
                    ui.allocate_ui_with_layout(egui::vec2(controls_width, 0.0), column, |ui| {
                        ui.set_width(controls_width);
                        ui.spacing_mut().item_spacing.x = control_spacing;
                        ui.spacing_mut().slider_width = 78.0;
                        self.edit_selection(ui, lang, table, names, editable && !stale);
                    });
                });
            } else {
                ui.scope(|ui| draw_keyboard(self, ui));
                ui.add_space(6.0);
                self.edit_selection(ui, lang, table, names, editable && !stale);
            }
        });
    }

    fn edit_selection(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        table: &RapidTriggerTable,
        names: &[(u16, &'static str)],
        editable: bool,
    ) {
        let selected: Vec<_> = table
            .entries
            .iter()
            .filter(|entry| {
                iso_actuation_usage(entry.key_id)
                    .is_some_and(|usage| self.selection.contains(&usage))
            })
            .collect();
        if selected.is_empty() {
            ui.weak(lang.text(
                "Select keys on the layout to edit them.",
                "Selecciona teclas en el dibujo para editarlas.",
            ));
            return;
        }
        selection_label(ui, lang, names, &self.selection);
        let shown: Vec<_> = selected.iter().map(|entry| self.preview(entry)).collect();
        let edits = ui
            .add_enabled_ui(editable, |ui| rapid_trigger_controls(ui, lang, &shown))
            .inner;
        if edits != RapidTriggerEdits::default() {
            let draft = self.draft.get_or_insert_with(|| RapidTriggerDraft {
                expected: table.clone(),
                changes: BTreeMap::new(),
                conflict: None,
            });
            patch_selection(&mut draft.changes, &selected, edits);
            self.clear_empty_draft();
            ui.ctx().request_repaint();
        }
    }

    fn preview<'a>(&'a self, stored: &'a RapidTriggerEntry) -> &'a RapidTriggerEntry {
        self.draft
            .as_ref()
            .and_then(|draft| draft.changes.get(&stored.key_id))
            .unwrap_or(stored)
    }

    fn review_draft(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        names: &[(u16, &'static str)],
        current: Option<&RapidTriggerTable>,
        saving: bool,
    ) {
        let Some(draft) = self.draft.as_mut().filter(|_| self.review_open) else {
            return;
        };
        let Some(profile) = &draft.expected.profile else {
            return;
        };
        if let Some(review) = draft
            .conflict
            .as_mut()
            .filter(|review| Some(&review.saved) == current)
        {
            let (changes, close) = review.show(
                ui.ctx(),
                lang,
                names,
                &draft.expected.entries,
                &draft.changes,
                !saving,
            );
            if let Some(changes) = changes {
                draft.expected = review.saved.clone();
                draft.changes = changes;
                draft.conflict = None;
            }
            if close {
                self.review_open = false;
                ui.ctx().request_repaint();
            }
            self.clear_empty_draft();
            return;
        }
        let original = current != Some(&draft.expected);
        let change_count = draft.changes.len();
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let review = egui::Modal::new(egui::Id::unique(("rapid-trigger-review", profile.slot)))
            .show(ctx, |ui| {
                ui.set_width((viewport.width() - 48.0).clamp(270.0, 620.0));
                ui.heading(lang.text("Review Rapid Trigger", "Revisar Rapid Trigger"));
                ui.strong(crate::profile_settings::slot_label(
                    lang,
                    std::slice::from_ref(profile),
                    profile.slot,
                ));
                ui.weak(if original {
                    lang.text(
                        "Draft compared with original saved values",
                        "Borrador comparado con los valores guardados al empezar",
                    )
                } else {
                    lang.text(
                        "Draft compared with saved values",
                        "Borrador comparado con los valores guardados",
                    )
                });
                ui.add_space(8.0);
                ui.add_enabled_ui(!saving, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((viewport.height() - 150.0).clamp(110.0, 420.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            review_changes(
                                ui,
                                lang,
                                names,
                                &draft.expected.entries,
                                &mut draft.changes,
                            );
                        });
                });
                ui.separator();
                ui.button(lang.text("Back to editing", "Volver a la edición"))
                    .clicked()
            });
        if review.inner || review.should_close() {
            self.review_open = false;
            ui.ctx().request_repaint();
        }
        if draft.changes.len() != change_count {
            draft.conflict = None;
            if let Some(table) = current {
                self.reconcile(table, lang);
            }
        }
        self.clear_empty_draft();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DraftAction {
    Review,
    Save,
    Discard,
}

fn draft_bar(
    ui: &mut egui::Ui,
    lang: Language,
    count: usize,
    blocked: Option<&str>,
    saving: bool,
) -> Option<DraftAction> {
    ui.horizontal_wrapped(|ui| {
        ui.strong(match (lang, count) {
            (Language::English, 1) => "1 key with changes".to_owned(),
            (Language::English, _) => format!("{count} keys with changes"),
            (Language::Spanish, 1) => "1 tecla con cambios".to_owned(),
            (Language::Spanish, _) => format!("{count} teclas con cambios"),
        });
        let review = ui
            .button(lang.text("Review changes", "Revisar cambios"))
            .clicked();
        let save = ui
            .add_enabled(
                blocked.is_none() && !saving,
                egui::Button::new(lang.text("Save to slot", "Guardar en ranura"))
                    .fill(ui.visuals().selection.bg_fill),
            )
            .clicked();
        let discard = ui
            .add_enabled(
                !saving,
                egui::Button::new(lang.text("Discard changes", "Descartar cambios")),
            )
            .clicked();
        if let Some(reason) = blocked {
            ui.weak(reason);
        }
        review
            .then_some(DraftAction::Review)
            .or(save.then_some(DraftAction::Save))
            .or(discard.then_some(DraftAction::Discard))
    })
    .inner
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct RapidTriggerEdits {
    mode: Option<RapidTriggerMode>,
    press: Option<u8>,
    release: Option<u8>,
}

fn patch_selection(
    changes: &mut BTreeMap<u8, RapidTriggerEntry>,
    selected: &[&RapidTriggerEntry],
    edits: RapidTriggerEdits,
) {
    for &current in selected {
        let mut next = changes.get(&current.key_id).unwrap_or(current).clone();
        if let Some(mode) = edits.mode {
            next.mode = mode;
        }
        if let Some(press) = edits.press {
            next.press_tenths_mm = press;
        }
        if let Some(release) = edits.release {
            next.release_tenths_mm = release;
        }
        if &next == current {
            changes.remove(&current.key_id);
        } else {
            changes.insert(current.key_id, next);
        }
    }
}

fn selection_label(
    ui: &mut egui::Ui,
    lang: Language,
    names: &[(u16, &'static str)],
    selection: &BTreeSet<u16>,
) {
    if selection.len() <= 6 {
        let names = names
            .iter()
            .filter_map(|(usage, name)| selection.contains(usage).then_some(*name))
            .collect::<Vec<_>>();
        ui.strong(names.join(", "));
    } else {
        let count = selection.len();
        ui.strong(match lang {
            Language::English => format!("{count} selected keys"),
            Language::Spanish => format!("{count} teclas seleccionadas"),
        });
    }
}

fn shared_value<T: Copy + Eq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn rapid_trigger_controls(
    ui: &mut egui::Ui,
    lang: Language,
    entries: &[&RapidTriggerEntry],
) -> RapidTriggerEdits {
    let mode = shared_value(entries.iter().map(|entry| entry.mode));
    let mut edits = RapidTriggerEdits::default();
    ui.label(lang.text("Mode", "Modo"));
    ui.horizontal_wrapped(|ui| {
        for option in [
            RapidTriggerMode::Disabled,
            RapidTriggerMode::Enabled,
            RapidTriggerMode::Continuous,
        ] {
            if ui
                .selectable_label(mode == Some(option), rapid_trigger_mode(lang, option))
                .clicked()
            {
                edits.mode = Some(option);
            }
        }
    });
    if mode.is_none() && edits.mode.is_none() {
        ui.weak(lang.text("Mixed modes", "Modos distintos"));
    }
    if edits.mode.or(mode) != Some(RapidTriggerMode::Disabled) {
        edits.press = selection_sensitivity(
            ui,
            lang,
            lang.text("Press sensitivity", "Sensibilidad al pulsar"),
            shared_value(entries.iter().map(|entry| entry.press_tenths_mm)),
        );
        edits.release = selection_sensitivity(
            ui,
            lang,
            lang.text("Release sensitivity", "Sensibilidad al soltar"),
            shared_value(entries.iter().map(|entry| entry.release_tenths_mm)),
        );
        if mode.is_none()
            && edits.mode.is_none()
            && entries
                .iter()
                .any(|entry| entry.mode == RapidTriggerMode::Disabled)
        {
            ui.weak(lang.text(
                "Sensitivity is set for every selected key and takes effect when Rapid Trigger is on.",
                "La sensibilidad se ajusta en todas las teclas seleccionadas y se usa cuando Rapid Trigger está activado.",
            ));
        }
    }
    edits
}

fn selection_sensitivity(
    ui: &mut egui::Ui,
    lang: Language,
    label: &str,
    current: Option<u8>,
) -> Option<u8> {
    ui.push_id(label, |ui| {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(label);
            let Some(mut value) = current.filter(|value| (1..=10).contains(value)) else {
                let summary = current.map_or_else(
                    || lang.text("Mixed values", "Valores distintos").to_owned(),
                    |value| lang.distance(value),
                );
                let mut chosen = None;
                egui::ComboBox::from_id_salt("selection-value")
                    .selected_text(summary)
                    .show_ui(ui, |ui| {
                        for level in 1..=10 {
                            ui.selectable_value(&mut chosen, Some(level), lang.distance(level));
                        }
                    })
                    .response
                    .labelled_by(label.id)
                    .on_hover_text(lang.text(
                        "Set one sensitivity for the selection",
                        "Ajustar una sensibilidad para toda la selección",
                    ));
                return chosen;
            };
            let changed = ui
                .add(
                    egui::Slider::new(&mut value, 1..=10)
                        .clamping(egui::SliderClamping::Edits)
                        .custom_formatter(|value, _| lang.distance(value as u8))
                        .custom_parser(|text| {
                            Some(
                                (text
                                    .trim()
                                    .trim_end_matches("mm")
                                    .trim()
                                    .replace(',', ".")
                                    .parse::<f64>()
                                    .ok()?
                                    * 10.0)
                                    .round(),
                            )
                        }),
                )
                .labelled_by(label.id)
                .changed();
            changed.then_some(value)
        })
        .inner
    })
    .inner
}

fn rapid_trigger_readings(
    ui: &mut egui::Ui,
    lang: Language,
    table: &RapidTriggerTable,
    names: &[(u16, &'static str)],
) {
    egui::Grid::new("rapid-trigger-keys")
        .striped(true)
        .spacing([20.0, 7.0])
        .show(ui, |ui| {
            for heading in [
                lang.text("Key", "Tecla"),
                lang.text("Mode", "Modo"),
                lang.text("Actuation", "Actuación"),
                lang.text("Press sensitivity", "Sensibilidad al pulsar"),
                lang.text("Release sensitivity", "Sensibilidad al soltar"),
            ] {
                ui.strong(heading);
            }
            ui.end_row();
            for &(usage, name) in names {
                let Some(key) = iso_actuation_key_id(usage)
                    .and_then(|id| table.entries.iter().find(|item| item.key_id == id))
                else {
                    continue;
                };
                ui.label(name);
                ui.label(rapid_trigger_mode(lang, key.mode));
                ui.label(lang.distance(key.actuation_tenths_mm));
                ui.label(lang.distance(key.press_tenths_mm));
                ui.label(lang.distance(key.release_tenths_mm));
                ui.end_row();
            }
        });
}

fn review_changes(
    ui: &mut egui::Ui,
    lang: Language,
    names: &[(u16, &'static str)],
    saved: &[RapidTriggerEntry],
    changes: &mut BTreeMap<u8, RapidTriggerEntry>,
) {
    let mut restore = None;
    for &(usage, name) in names {
        let Some(key) = iso_actuation_key_id(usage) else {
            continue;
        };
        let Some(proposed) = changes.get(&key) else {
            continue;
        };
        let Some(original) = saved.iter().find(|entry| entry.key_id == key) else {
            continue;
        };
        ui.push_id(key, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                rapid_trigger_difference(ui, lang, original, proposed);
                if ui
                    .small_button(format!("{} {name}", lang.text("Restore", "Restaurar")))
                    .on_hover_text(lang.text(
                        "Discard this key's pending changes",
                        "Descarta los cambios pendientes de esta tecla",
                    ))
                    .clicked()
                {
                    restore = Some(key);
                }
            });
            ui.add_space(4.0);
        });
    }
    if let Some(key) = restore {
        changes.remove(&key);
        ui.ctx().request_repaint();
    }
}

fn rapid_trigger_difference(
    ui: &mut egui::Ui,
    lang: Language,
    saved: &RapidTriggerEntry,
    proposed: &RapidTriggerEntry,
) {
    if saved.mode != proposed.mode {
        ui.label(format!(
            "{} · {}",
            lang.text("Mode", "Modo"),
            lang.format_change(
                rapid_trigger_mode(lang, saved.mode),
                rapid_trigger_mode(lang, proposed.mode),
            ),
        ));
    }
    for (label, before, after) in [
        (
            lang.text("Press", "Pulsación"),
            saved.press_tenths_mm,
            proposed.press_tenths_mm,
        ),
        (
            lang.text("Release", "Al soltar"),
            saved.release_tenths_mm,
            proposed.release_tenths_mm,
        ),
    ] {
        if before != after {
            ui.label(format!(
                "{label} · {}",
                lang.format_change(lang.distance(before), lang.distance(after)),
            ));
        }
    }
}

impl App {
    pub(super) fn stored_advanced_actuation(
        &self,
        ui: &mut egui::Ui,
        table: &AdvancedActuationTable,
    ) {
        let lang = self.language;
        ui.add_space(12.0);
        ui.strong(lang.text(
            "Secondary actuation and reset",
            "Actuación secundaria y rearme",
        ));
        ui.weak(&table.profile.name);
        let columns = [
            (
                lang.text("Secondary actuation", "Actuación secundaria"),
                table.secondary.as_deref(),
            ),
            (
                lang.text("Primary reset", "Rearme principal"),
                table.primary_reset.as_deref(),
            ),
            (
                lang.text("Secondary reset", "Rearme secundario"),
                table.secondary_reset.as_deref(),
            ),
        ];
        if columns.iter().all(|(_, entries)| entries.is_none()) {
            ui.weak(lang.text(
                "This slot has no secondary actuation or reset table.",
                "La ranura no contiene tablas de actuación secundaria ni de rearme.",
            ));
            return;
        }
        let filter =
            self.profile.layout == Layout::IsoEs && !self.profile.selected_usages.is_empty();
        egui::Grid::new("advanced-actuation-keys")
            .striped(true)
            .spacing([20.0, 7.0])
            .show(ui, |ui| {
                ui.strong(lang.text("Key", "Tecla"));
                for (name, _) in columns {
                    ui.strong(name);
                }
                ui.end_row();
                for (usage, name) in keyboard::named_keys(Layout::IsoEs, lang) {
                    if filter && !self.profile.selected_usages.contains(&usage) {
                        continue;
                    }
                    let Some(id) = iso_actuation_key_id(usage) else {
                        continue;
                    };
                    ui.label(name);
                    for (_, entries) in columns {
                        show_threshold(
                            ui,
                            lang,
                            entries.and_then(|items| items.iter().find(|entry| entry.key_id == id)),
                        );
                    }
                    ui.end_row();
                }
            });
    }
}

pub(super) fn rapid_trigger_mode(lang: Language, mode: RapidTriggerMode) -> &'static str {
    match mode {
        RapidTriggerMode::Disabled => lang.text("Off", "Desactivado"),
        RapidTriggerMode::Enabled => lang.text("On", "Activado"),
        RapidTriggerMode::Continuous => lang.text("Continuous", "Continuo"),
    }
}

fn show_threshold(ui: &mut egui::Ui, lang: Language, entry: Option<&ActuationEntry>) {
    if let Some(entry) = entry {
        let distance = lang.distance(entry.tenths_mm);
        if entry.enabled {
            ui.label(distance);
        } else {
            ui.weak(format!("{distance} · {}", lang.text("off", "inactivo")));
        }
    } else {
        ui.weak("—");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draft_bar_allows_review_without_enabling_an_unverified_write() {
        let context = egui::Context::default();
        let render = |pos: Option<egui::Pos2>, blocked, saving| {
            let events = pos.map_or_else(Vec::new, |pos| {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            });
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| action = draft_bar(ui, Language::Spanish, 4, blocked, saving),
            );
            output.textures_delta.clear();
            (output, action)
        };
        let offline = Some("Reconecta el teclado para guardar.");
        let (initial, _) = render(None, offline, false);
        let locate = |label| {
            initial
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect(label)
        };
        let save = Some(locate("Guardar en ranura"));
        let review = Some(locate("Revisar cambios"));
        let discard = Some(locate("Descartar cambios"));
        assert_eq!(render(save, offline, false).1, None);
        assert_eq!(render(review, offline, false).1, Some(DraftAction::Review));
        assert_eq!(
            render(discard, offline, false).1,
            Some(DraftAction::Discard)
        );
        let writing = Some("Guardando y verificando…");
        render(None, writing, true);
        assert_eq!(render(discard, writing, true).1, None);
        assert_eq!(render(save, writing, true).1, None);
        render(None, None, false);
        assert_eq!(render(save, None, false).1, Some(DraftAction::Save));
    }

    #[test]
    fn pending_review_compares_values_and_restores_one_key_in_both_languages() {
        let w = RapidTriggerEntry {
            key_id: iso_actuation_key_id(0x1a).unwrap(),
            mode: RapidTriggerMode::Enabled,
            actuation_tenths_mm: 19,
            press_tenths_mm: 4,
            release_tenths_mm: 3,
        };
        let a = RapidTriggerEntry {
            key_id: iso_actuation_key_id(0x04).unwrap(),
            release_tenths_mm: 6,
            ..w.clone()
        };
        let saved = [w.clone(), a.clone()];
        for language in [Language::English, Language::Spanish] {
            let names = keyboard::named_keys(Layout::IsoEs, language);
            let mut changes = BTreeMap::new();
            patch_selection(
                &mut changes,
                &[&w, &a],
                RapidTriggerEdits {
                    press: Some(2),
                    ..Default::default()
                },
            );
            patch_selection(
                &mut changes,
                &[&w],
                RapidTriggerEdits {
                    mode: Some(RapidTriggerMode::Continuous),
                    release: Some(8),
                    ..Default::default()
                },
            );

            let context = egui::Context::default();
            let mut render = |events| {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(440.0, 340.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| review_changes(ui, language, &names, &saved, &mut changes),
                );
                output.textures_delta.clear();
                output.shapes
            };
            let shapes = render(vec![]);
            let find = |expected| {
                shapes.iter().find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == expected => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
            };
            for label in [
                language.text("Mode · On to Continuous", "Modo · Activado a Continuo"),
                language.text("Press · 0.4 mm to 0.2 mm", "Pulsación · 0,4 mm a 0,2 mm"),
                language.text("Release · 0.3 mm to 0.8 mm", "Al soltar · 0,3 mm a 0,8 mm"),
            ] {
                assert!(find(label).is_some(), "Missing {label}");
            }
            let pos = find(language.text("Restore W", "Restaurar W")).unwrap();
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            render(vec![
                egui::Event::PointerMoved(pos),
                press(true),
                press(false),
            ]);
            assert_eq!(changes.len(), 1);
            assert_eq!(
                changes[&a.key_id],
                RapidTriggerEntry {
                    press_tenths_mm: 2,
                    ..a.clone()
                }
            );
        }
    }

    #[test]
    fn mixed_sensitivity_shows_no_common_value_or_implicit_edit() {
        let w = RapidTriggerEntry {
            key_id: 0x1a,
            mode: RapidTriggerMode::Enabled,
            actuation_tenths_mm: 19,
            press_tenths_mm: 4,
            release_tenths_mm: 3,
        };
        let a = RapidTriggerEntry {
            key_id: 0x04,
            press_tenths_mm: 6,
            ..w.clone()
        };
        for language in [Language::English, Language::Spanish] {
            let context = egui::Context::default();
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                assert!(
                    rapid_trigger_controls(ui, language, &[&w, &a]) == RapidTriggerEdits::default()
                );
            });
            output.textures_delta.clear();
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            assert!(labels.contains(&language.text("Mixed values", "Valores distintos")));
            assert!(labels.contains(&language.distance(3).as_str()));
            assert!(!labels.contains(&language.distance(2).as_str()));
        }
    }

    #[test]
    fn a_group_edit_preserves_mixed_values_and_merges_with_another_selection() {
        let w = RapidTriggerEntry {
            key_id: 0x1a,
            mode: RapidTriggerMode::Enabled,
            actuation_tenths_mm: 19,
            press_tenths_mm: 4,
            release_tenths_mm: 3,
        };
        let a = RapidTriggerEntry {
            key_id: 0x04,
            actuation_tenths_mm: 20,
            release_tenths_mm: 6,
            ..w.clone()
        };
        let mut draft = BTreeMap::new();
        patch_selection(
            &mut draft,
            &[&w, &a],
            RapidTriggerEdits {
                press: Some(2),
                ..Default::default()
            },
        );
        assert_eq!(
            draft[&w.key_id],
            RapidTriggerEntry {
                press_tenths_mm: 2,
                ..w.clone()
            }
        );
        assert_eq!(
            draft[&a.key_id],
            RapidTriggerEntry {
                press_tenths_mm: 2,
                ..a.clone()
            }
        );
        assert_eq!(
            shared_value(draft.values().map(|entry| entry.release_tenths_mm)),
            None
        );

        patch_selection(
            &mut draft,
            &[&w],
            RapidTriggerEdits {
                mode: Some(RapidTriggerMode::Continuous),
                ..Default::default()
            },
        );
        assert_eq!(draft[&w.key_id].press_tenths_mm, 2);
        assert_eq!(draft[&a.key_id].mode, RapidTriggerMode::Enabled);
        patch_selection(
            &mut draft,
            &[&a],
            RapidTriggerEdits {
                press: Some(a.press_tenths_mm),
                ..Default::default()
            },
        );
        assert_eq!(draft.len(), 1);
        assert_eq!(draft[&w.key_id].mode, RapidTriggerMode::Continuous);
    }
}

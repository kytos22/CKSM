use crate::keyboard::{search_field, search_text};
use crate::{
    App, DEVICE_REFRESH_INTERVAL, keyboard, language::Language, performance_ui::settings_card,
    settings_search::SettingsAnchor, worker::Command,
};
use corsair_devices::{
    AssignmentAction, KeyboardId, LightingMode, StoredAssignments, StoredMediaKey,
    StoredRemapChange, StoredRemapTarget, is_stored_remap_key, stored_remap_source_usage,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

mod target_picker;
use target_picker::TargetPicker;

#[derive(Default)]
pub(super) struct AssignmentEditor {
    source: Option<u8>,
    secondary: bool,
    reveal_source: bool,
    source_filter: String,
    target_picker: TargetPicker,
    drafts: BTreeMap<(u8, u8, bool), RemapDraft>,
    last_read: Option<(u8, Instant)>,
    read_error: Option<(u8, String)>,
    feedback: Option<(u8, Result<(), String>)>,
    pending_write: Option<(KeyboardId, u8)>,
    review_slot: Option<u8>,
    key_picker_open: bool,
}

struct RemapDraft {
    expected: StoredAssignments,
    target: Option<StoredRemapTarget>,
}

#[derive(Debug, PartialEq, Eq)]
enum RemapReadback {
    Confirmed,
    Rebase,
    Conflict,
}

fn compare_remap(
    original: Option<Option<StoredRemapTarget>>,
    confirmed: Option<Option<StoredRemapTarget>>,
    draft: Option<StoredRemapTarget>,
) -> RemapReadback {
    match confirmed {
        Some(target) if target == draft => RemapReadback::Confirmed,
        Some(_) if confirmed == original => RemapReadback::Rebase,
        _ => RemapReadback::Conflict,
    }
}

impl AssignmentEditor {
    pub(super) fn has_draft(&self, slot: u8) -> bool {
        self.drafts.keys().any(|&(profile, _, _)| profile == slot)
    }

    pub(super) fn refresh(&mut self) {
        self.last_read = None;
        self.review_slot = None;
        self.key_picker_open = false;
        self.target_picker = TargetPicker::default();
    }

    pub(super) fn reset_readings(&mut self) {
        self.refresh();
        self.read_error = None;
        self.feedback = None;
    }

    pub(super) fn edit_key(&mut self, source: u8, secondary: bool) {
        self.source = Some(source);
        self.secondary = secondary;
        self.reveal_source = true;
        self.source_filter.clear();
        self.target_picker = TargetPicker::default();
    }

    pub(super) fn read_result(
        &mut self,
        slot: u8,
        result: Result<StoredAssignments, String>,
        current: &mut Option<StoredAssignments>,
    ) {
        match result {
            Ok(assignments) => {
                self.reconcile_drafts(slot, &assignments);
                *current = Some(assignments);
                self.read_error = None;
            }
            Err(error) => self.read_error = Some((slot, error)),
        }
    }

    fn reconcile_drafts(&mut self, slot: u8, assignments: &StoredAssignments) {
        self.drafts
            .retain(|&(draft_slot, source, secondary), draft| {
                if draft_slot != slot {
                    return true;
                }
                match compare_remap(
                    remap_at(&draft.expected, source, secondary),
                    remap_at(assignments, source, secondary),
                    draft.target,
                ) {
                    RemapReadback::Confirmed => false,
                    RemapReadback::Rebase => {
                        if &draft.expected != assignments {
                            draft.expected = assignments.clone();
                        }
                        true
                    }
                    RemapReadback::Conflict => true,
                }
            });
    }

    pub(super) fn save_result(
        &mut self,
        paired: Option<&KeyboardId>,
        slot: u8,
        result: Result<StoredAssignments, String>,
        current: Option<&mut Option<StoredAssignments>>,
    ) {
        if !self
            .pending_write
            .as_ref()
            .is_some_and(|(keyboard, target)| paired == Some(keyboard) && slot == *target)
        {
            return;
        }
        self.pending_write = None;
        let feedback = match result {
            Ok(assignments) => {
                self.reconcile_drafts(slot, &assignments);
                if let Some(current) = current {
                    *current = Some(assignments);
                    self.read_error = None;
                }
                Ok(())
            }
            Err(error) => {
                self.refresh();
                if let Some(current) = current {
                    *current = None;
                }
                Err(error)
            }
        };
        self.feedback = Some((slot, feedback));
    }
}

impl App {
    pub(super) fn assignments_footer(&mut self, ui: &mut egui::Ui) {
        let Some(slot) = self
            .keyboard_review_slot()
            .filter(|&slot| self.assignment_editor.has_draft(slot))
        else {
            return;
        };
        let lang = self.language;
        let connected = self.control_present();
        let read_failed = self
            .assignment_editor
            .read_error
            .as_ref()
            .is_some_and(|(error_slot, _)| *error_slot == slot);
        let confirmed_slot = self.edit_profile_slot() == Some(slot);
        let current = self.stored_assignments.as_ref().filter(|table| {
            connected && confirmed_slot && !read_failed && table.profile.slot == slot
        });
        let editable = confirmed_slot
            && self.can_read_memory()
            && self
                .lighting
                .is_some_and(|info| info.mode == LightingMode::Hardware);
        let request = egui::Panel::bottom("assignment-draft-actions")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(lang.text("Assignment draft", "Borrador de asignaciones"));
                    ui.weak(crate::profile_settings::slot_label(lang, &self.slots, slot));
                });
                self.assignment_editor
                    .draft_actions(ui, lang, slot, current, editable)
            })
            .inner;
        if let Some((keyboard, request)) = self.paired.clone().zip(request)
            && self.command(request)
        {
            self.assignment_editor.pending_write = Some((keyboard, slot));
            self.assignment_editor.feedback = None;
            self.memory_pending = true;
        }
    }

    pub(super) fn assignments_page(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let connected = self.control_present();
        if !connected {
            ui.label(self.status());
            return;
        }
        let Some(slot) = self.edit_profile_slot() else {
            ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            return;
        };
        let hardware = self
            .lighting
            .is_some_and(|info| info.mode == LightingMode::Hardware);
        if self.lighting.is_some() && !hardware {
            ui.weak(lang.text(
                "Switch to hardware mode to save assignments.",
                "Activa el modo hardware para guardar asignaciones.",
            ));
        }
        let accent = self.accent();
        let editable = self.can_read_memory() && hardware;
        let threshold = self.assignment_editor.show(
            ui,
            lang,
            slot,
            self.stored_assignments.as_ref(),
            editable,
            accent,
        );
        if let Some(key) = threshold {
            self.select_page(crate::Page::Actuation);
            self.select_edit_profile(Some(slot));
            self.set_layout(Layout::IsoEs);
            self.profile.selected_usages = BTreeSet::from([u16::from(key)]);
            self.settings_anchor = Some(SettingsAnchor::SecondaryActuation);
            ui.ctx().request_repaint();
            return;
        }
        self.poll_assignments(ui, slot);
    }

    fn poll_assignments(&mut self, ui: &egui::Ui, slot: u8) {
        if !self.can_read_memory() {
            return;
        }
        let now = Instant::now();
        let periodic = self
            .assignment_editor
            .last_read
            .filter(|(previous, _)| *previous == slot);
        if let Some((_, due)) = periodic
            && now < due
        {
            ui.ctx().request_repaint_after(due - now);
            return;
        }
        if crate::background_reads::allowed(ui.ctx(), periodic.is_some())
            && self.command(Command::ReadAssignments(slot))
        {
            self.memory_pending = true;
            self.assignment_editor.last_read = Some((slot, now + DEVICE_REFRESH_INTERVAL));
            ui.ctx().request_repaint_after(DEVICE_REFRESH_INTERVAL);
        }
    }
}

impl AssignmentEditor {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        current: Option<&StoredAssignments>,
        editable: bool,
        accent: egui::Color32,
    ) -> Option<u8> {
        ui.add_space(12.0);
        if let Some((_, result)) = self
            .feedback
            .as_ref()
            .filter(|(result_slot, _)| *result_slot == slot)
        {
            match result {
                Ok(()) => ui.label(lang.text(
                    "Changes saved and verified in this profile.",
                    "Cambios guardados y verificados en este perfil.",
                )),
                Err(error) => ui.colored_label(ui.visuals().error_fg_color, error),
            };
        }
        let error = self
            .read_error
            .as_ref()
            .filter(|(result_slot, _)| *result_slot == slot);
        if let Some((_, error)) = error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(current) = current.filter(|data| data.profile.slot == slot) else {
            if error.is_none() {
                ui.weak(lang.text(
                    "Reading saved assignments…",
                    "Leyendo asignaciones guardadas…",
                ));
            }
            return None;
        };
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        let mut threshold = None;
        settings_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(lang.text("Actuation point", "Punto de actuación"));
                let primary = ui.selectable_value(
                    &mut self.secondary,
                    false,
                    lang.text("Primary", "Principal"),
                );
                let secondary = ui.selectable_value(
                    &mut self.secondary,
                    true,
                    lang.text("Secondary", "Secundario"),
                );
                if primary.changed() || secondary.changed() {
                    self.source_filter.clear();
                    self.target_picker = TargetPicker::default();
                }
            });
            if self.secondary {
                ui.weak(lang.text(
                    "This action uses the secondary threshold. Enable it for the same key and profile in Actuation.",
                    "Esta acción usa el umbral secundario. Actívalo para la misma tecla y el mismo perfil en Actuación.",
                ));
            }
        });
        ui.add_space(12.0);
        let editable_keys: BTreeSet<u16> = keys
            .iter()
            .filter_map(|&(usage, _)| {
                remap_at(current, u8::try_from(usage).ok()?, self.secondary).map(|_| usage)
            })
            .collect();
        let assigned_keys: BTreeSet<_> = current
            .entries
            .iter()
            .zip(current.activation_flags().into_iter().flatten())
            .filter_map(|(entry, flag)| {
                (flag == if self.secondary { 0x20 } else { 0 })
                    .then_some(u16::from(stored_remap_source_usage(entry.position)))
            })
            .collect();
        let pending_keys: BTreeSet<_> = self
            .drafts
            .keys()
            .filter_map(|&(profile, source, secondary)| {
                (profile == slot && secondary == self.secondary).then_some(u16::from(source))
            })
            .collect();
        let can_edit = editable && error.is_none();
        if let Some(&first) = editable_keys.first() {
            let mut source = self.source.unwrap_or(first as u8);
            settings_card(ui, |ui| {
                let heading = ui.heading(if self.secondary {
                    lang.text("Secondary action", "Acción secundaria")
                } else {
                    lang.text("Primary action", "Acción principal")
                });
                if std::mem::take(&mut self.reveal_source) {
                    heading.scroll_to_me(None);
                }
                let previous_source = source;
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label(lang.text("Physical key", "Tecla física"));
                    egui::ComboBox::from_id_salt("remap-source")
                        .height(210.0)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .selected_text(key_name(&keys, source))
                        .show_ui(ui, |ui| {
                            let filter = search_field(ui, lang, &mut self.source_filter);
                            let mut matched = false;
                            for &(usage, name) in &keys {
                                if editable_keys.contains(&usage)
                                    && search_text(name).contains(&filter)
                                {
                                    matched = true;
                                    if ui
                                        .selectable_value(&mut source, usage as u8, name)
                                        .clicked()
                                    {
                                        self.source_filter.clear();
                                        ui.close();
                                    }
                                }
                            }
                            if !matched {
                                ui.weak(
                                    lang.text("No matching keys", "No hay teclas que coincidan"),
                                );
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    if ui
                        .button(lang.text("Open keyboard…", "Abrir teclado…"))
                        .clicked()
                    {
                        self.key_picker_open = true;
                        ui.ctx().request_repaint();
                    }
                });
                if source != previous_source {
                    self.target_picker = TargetPicker::default();
                }
                if editable_keys.contains(&u16::from(source)) {
                    self.remap(ui, lang, current, &keys, source, can_edit);
                    if self.secondary
                        && ui
                            .link(
                                lang.text("Set secondary threshold…", "Ajustar umbral secundario…"),
                            )
                            .clicked()
                    {
                        threshold = Some(source);
                    }
                } else {
                    ui.weak(lang.text(
                        "This key's action cannot be edited in the selected slot. Choose another key to continue.",
                        "La acción de esta tecla no se puede editar en la ranura seleccionada. Elige otra tecla para continuar.",
                    ));
                }
                let mut selection = BTreeSet::from([u16::from(source)]);
                let draw_keyboard = |ui: &mut egui::Ui, selection: &mut BTreeSet<u16>| {
                    if !pending_keys.is_empty() {
                        ui.horizontal(|ui| {
                            let (mark, _) = ui
                                .allocate_exact_size(egui::Vec2::splat(4.0), egui::Sense::hover());
                            ui.painter()
                                .rect_filled(mark, 0, ui.visuals().warn_fg_color);
                            ui.weak(lang.text("Draft action", "Acción en borrador"));
                        });
                    }
                    keyboard::show(
                        ui,
                        Layout::IsoEs,
                        selection,
                        keyboard::View::Pick {
                            available: &editable_keys,
                            marked: &assigned_keys,
                            mark_label: lang.text("Saved assignment", "Asignación guardada"),
                            pending: Some(&pending_keys),
                        },
                        accent,
                        lang,
                    );
                };
                egui::CollapsingHeader::new(
                    lang.text("Choose on the keyboard", "Elegir en el teclado"),
                )
                .id_salt("remap-keyboard-layout")
                .default_open(true)
                .show(ui, |ui| draw_keyboard(ui, &mut selection));
                if self.key_picker_open {
                    let ctx = ui.ctx();
                    let picker = egui::Modal::new(egui::Id::unique(("remap-key-picker", slot)))
                        .show(ctx, |ui| {
                            ui.set_width((ctx.content_rect().width() - 48.0).clamp(270.0, 1000.0));
                            ui.heading(
                                lang.text("Choose a physical key", "Elige una tecla física"),
                            );
                            ui.weak(if self.secondary {
                                lang.text("Secondary action", "Acción secundaria")
                            } else {
                                lang.text("Primary action", "Acción principal")
                            });
                            ui.add_space(6.0);
                            ui.push_id("full-layout", |ui| draw_keyboard(ui, &mut selection));
                            ui.add_space(6.0);
                            ui.button(lang.text("Close", "Cerrar")).clicked()
                        });
                    let picked = !selection.contains(&u16::from(source));
                    if picked || picker.inner || picker.should_close() {
                        self.key_picker_open = false;
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(&usage) = selection.first() {
                    if source != usage as u8 {
                        self.source_filter.clear();
                        self.target_picker = TargetPicker::default();
                    }
                    source = usage as u8;
                }
            });
            self.source = Some(source);
        } else {
            ui.weak(if self.secondary {
                lang.text(
                    "This profile has no compatible keys for secondary assignments.",
                    "Este perfil no tiene teclas compatibles con asignaciones secundarias.",
                )
            } else {
                lang.text(
                    "This slot does not expose a compatible keyboard remap table.",
                    "Esta ranura no ofrece una tabla compatible para reasignar teclas.",
                )
            });
        }
        ui.add_space(10.0);
        egui::CollapsingHeader::new(lang.text("Saved assignments", "Asignaciones guardadas"))
            .id_salt("onboard-assignment-table-section")
            .show(ui, |ui| {
                if let Some((source, secondary)) = show_saved(ui, lang, current, &keys) {
                    self.edit_key(source, secondary);
                    ui.ctx().request_repaint();
                }
            });
        threshold
    }

    fn remap(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: &StoredAssignments,
        keys: &[(u16, &'static str)],
        source: u8,
        editable: bool,
    ) {
        let Some(confirmed) = remap_at(current, source, self.secondary) else {
            return;
        };
        let key = (current.profile.slot, source, self.secondary);
        let previous = self.drafts.get(&key);
        let stale = previous.is_some_and(|draft| draft.expected != *current);
        let mut target = previous.map_or(confirmed, |draft| draft.target);
        let before = target;
        let original = original_action(lang, keys, source, self.secondary);
        let can_choose = editable && !stale;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Sends", "Envía"));
            ui.strong(target.map_or_else(
                || original.clone(),
                |action| remap_label(lang, keys, action),
            ));
            if ui
                .add_enabled(
                    can_choose,
                    egui::Button::new(lang.text("Choose action…", "Elegir acción…")),
                )
                .labelled_by(label.id)
                .clicked()
            {
                self.target_picker.open(target);
            }
            ui.weak(format!(
                "{} · {}",
                lang.text("Saved in profile", "Guardada en el perfil"),
                confirmed.map_or_else(
                    || original.clone(),
                    |action| remap_label(lang, keys, action)
                )
            ));
        });
        self.target_picker.show(
            ui,
            lang,
            keys,
            (source, self.secondary),
            &mut target,
            can_choose,
        );
        if target != before {
            ui.ctx().request_repaint();
        }
        if target == confirmed {
            self.drafts.remove(&key);
        } else if target != before {
            self.drafts.insert(
                key,
                RemapDraft {
                    expected: current.clone(),
                    target,
                },
            );
        }
        if self.drafts.contains_key(&key) {
            ui.weak(lang.text("Draft action", "Acción en borrador"));
        }
    }

    fn draft_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        current: Option<&StoredAssignments>,
        editable: bool,
    ) -> Option<Command> {
        let saving = self
            .pending_write
            .as_ref()
            .is_some_and(|(_, target)| *target == slot);
        let mut count = 0;
        let mut stale = false;
        for (&(profile, _, _), draft) in &self.drafts {
            if profile == slot {
                count += 1;
                stale |= current.is_some_and(|table| draft.expected != *table);
            }
        }
        let (save, discard) = ui
            .horizontal_wrapped(|ui| {
                let button = format!(
                    "{} {slot} ({count})",
                    lang.text("Save to slot", "Guardar en ranura"),
                );
                let save = ui
                    .add_enabled(
                        editable
                            && current.is_some()
                            && !stale
                            && !saving
                            && self.review_slot != Some(slot),
                        egui::Button::new(button).fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if ui
                    .button(lang.text("Review changes…", "Revisar cambios…"))
                    .clicked()
                {
                    self.review_slot = Some(slot);
                    ui.ctx().request_repaint();
                }
                let discard = ui
                    .add_enabled(
                        !saving && self.review_slot != Some(slot),
                        egui::Button::new(lang.text("Discard changes", "Descartar cambios")),
                    )
                    .clicked();
                if saving {
                    ui.spinner();
                    ui.weak(lang.text("Saving and verifying…", "Guardando y verificando…"));
                } else if current.is_none() {
                    ui.weak(lang.text(
                        "A fresh keyboard read is needed to save.",
                        "Hace falta una lectura nueva del teclado para guardar.",
                    ));
                } else if stale {
                    ui.weak(lang.text(
                        "Resolve conflicts in Review changes.",
                        "Resuelve los conflictos en Revisar cambios.",
                    ));
                }
                (save, discard)
            })
            .inner;
        if discard {
            self.drafts.retain(|&(profile, _, _), _| profile != slot);
            ui.ctx().request_repaint();
        }
        if self.review_slot == Some(slot) {
            self.review(ui.ctx(), lang, slot, current, editable, saving);
        }
        if !save {
            return None;
        }
        let expected = current?.clone();
        let changes = self
            .drafts
            .iter()
            .filter_map(|(&(profile, source, secondary), draft)| {
                (profile == slot).then_some(StoredRemapChange {
                    source,
                    secondary,
                    target: draft.target,
                })
            })
            .collect();
        Some(Command::SaveKeyRemaps { expected, changes })
    }

    fn review(
        &mut self,
        ctx: &egui::Context,
        lang: Language,
        slot: u8,
        current: Option<&StoredAssignments>,
        editable: bool,
        saving: bool,
    ) {
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        let mut discards = Vec::new();
        let mut rebases = Vec::new();
        let modal =
            egui::Modal::new(egui::Id::unique(("assignment-review", slot))).show(ctx, |ui| {
                ui.set_width(ui.available_width().clamp(220.0, 620.0));
                ui.heading(lang.text("Review assignments", "Revisar asignaciones"));
                ui.weak(format!("{} {slot}", lang.text("Slot", "Ranura")));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 150.0).clamp(110.0, 420.0))
                    .show(ui, |ui| {
                        for (&key, draft) in &self.drafts {
                            let (profile, source, secondary) = key;
                            if profile != slot {
                                continue;
                            }
                            let draft_stale = current.is_some_and(|table| draft.expected != *table);
                            let label = |target: Option<StoredRemapTarget>| {
                                target.map_or_else(
                                    || original_action(lang, &keys, source, secondary),
                                    |action| remap_label(lang, &keys, action),
                                )
                            };
                            let saved =
                                remap_at(current.unwrap_or(&draft.expected), source, secondary);
                            ui.push_id(key, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(key_name(&keys, source));
                                    ui.weak(if secondary {
                                        lang.text("Secondary", "Secundaria")
                                    } else {
                                        lang.text("Primary", "Principal")
                                    });
                                    ui.weak(if current.is_some() {
                                        lang.text("On keyboard", "En el teclado")
                                    } else {
                                        lang.text("Original action", "Acción original")
                                    });
                                    let confirmed = saved.map_or_else(
                                        || {
                                            lang.text("Action unavailable", "Acción no disponible")
                                                .to_owned()
                                        },
                                        label,
                                    );
                                    ui.label(confirmed);
                                    ui.weak(lang.text("Draft", "Borrador"));
                                    ui.strong(label(draft.target));
                                    if draft_stale {
                                        ui.colored_label(
                                            ui.visuals().warn_fg_color,
                                            lang.text("Profile changed", "Perfil modificado"),
                                        );
                                    }
                                    let discard = if draft_stale && saved.is_some() {
                                        lang.text("Use keyboard value", "Usar valor del teclado")
                                    } else {
                                        lang.text("Discard", "Descartar")
                                    };
                                    if ui
                                        .add_enabled(!saving, egui::Button::new(discard).small())
                                        .clicked()
                                    {
                                        discards.push(key);
                                    }
                                    if draft_stale
                                        && saved.is_some()
                                        && ui
                                            .add_enabled(
                                                editable && !saving,
                                                egui::Button::new(
                                                    lang.text("Keep draft", "Conservar borrador"),
                                                )
                                                .small(),
                                            )
                                            .clicked()
                                    {
                                        rebases.push(key);
                                    }
                                });
                            });
                        }
                    });
                ui.add_space(8.0);
                ui.button(lang.text("Back to editing", "Volver a la edición"))
                    .clicked()
            });
        for key in discards {
            self.drafts.remove(&key);
        }
        if let Some(current) = current {
            for key in rebases {
                if let Some(draft) = self.drafts.get_mut(&key) {
                    draft.expected = current.clone();
                }
            }
        }
        if modal.inner || modal.should_close() || !self.has_draft(slot) {
            self.review_slot = None;
        }
    }
}

fn original_action(lang: Language, keys: &[(u16, &str)], source: u8, secondary: bool) -> String {
    if secondary {
        lang.text("No secondary action", "Sin acción secundaria")
            .to_owned()
    } else {
        format!(
            "{} · {}",
            lang.text("Original key", "Tecla original"),
            key_name(keys, source)
        )
    }
}

fn remap_at(
    assignments: &StoredAssignments,
    source: u8,
    secondary: bool,
) -> Option<Option<StoredRemapTarget>> {
    if secondary {
        assignments.simple_secondary_remap(source)
    } else {
        assignments.simple_remap(source)
    }
}

fn remap_menu(
    ui: &mut egui::Ui,
    lang: Language,
    keys: &[(u16, &'static str)],
    exclude_source: Option<u8>,
    filter: &str,
    target: &mut Option<StoredRemapTarget>,
) -> bool {
    let mut keys = keys
        .iter()
        .filter_map(|&(usage, label)| {
            let usage = u8::try_from(usage).ok()?;
            (Some(usage) != exclude_source
                && is_stored_remap_key(usage)
                && search_text(label).contains(filter))
            .then_some((StoredRemapTarget::Key(usage), label))
        })
        .peekable();
    let mut media = StoredMediaKey::ALL
        .into_iter()
        .filter_map(|action| {
            let name = media_label(lang, action);
            search_text(name)
                .contains(filter)
                .then_some((StoredRemapTarget::Media(action), name))
        })
        .peekable();
    let mut chosen = false;
    if keys.peek().is_some() {
        ui.separator();
        ui.strong(lang.text("Keyboard", "Teclado"));
        for (action, label) in keys {
            chosen |= ui.selectable_value(target, Some(action), label).clicked();
        }
    } else if media.peek().is_none() {
        ui.weak(lang.text("No matching actions", "No hay acciones que coincidan"));
    }
    if media.peek().is_some() {
        ui.separator();
        ui.strong(lang.text("Media", "Multimedia"));
        for (action, label) in media {
            chosen |= ui.selectable_value(target, Some(action), label).clicked();
        }
    }
    chosen
}

fn remap_label(lang: Language, keys: &[(u16, &str)], action: StoredRemapTarget) -> String {
    match action {
        StoredRemapTarget::Key(usage) => key_name(keys, usage),
        StoredRemapTarget::Media(action) => media_label(lang, action).to_owned(),
    }
}

fn media_label(lang: Language, action: StoredMediaKey) -> &'static str {
    match action {
        StoredMediaKey::PlayPause => lang.text("Play or pause", "Reproducir o pausar"),
        StoredMediaKey::Stop => lang.text("Stop playback", "Detener reproducción"),
        StoredMediaKey::PreviousTrack => lang.text("Previous track", "Pista anterior"),
        StoredMediaKey::NextTrack => lang.text("Next track", "Pista siguiente"),
        StoredMediaKey::VolumeUp => lang.text("Volume up", "Subir volumen"),
        StoredMediaKey::VolumeDown => lang.text("Volume down", "Bajar volumen"),
        StoredMediaKey::Mute => lang.text("Mute", "Silenciar"),
    }
}

fn key_name(keys: &[(u16, &str)], key: u8) -> String {
    keys.iter()
        .find(|(usage, _)| *usage == u16::from(key))
        .map_or_else(|| format!("0x{key:02X}"), |(_, name)| (*name).to_owned())
}

fn show_saved(
    ui: &mut egui::Ui,
    lang: Language,
    assignments: &StoredAssignments,
    keys: &[(u16, &'static str)],
) -> Option<(u8, bool)> {
    if assignments.entries.is_empty() {
        ui.weak(lang.text(
            "This slot contains no custom assignments.",
            "Esta ranura no tiene asignaciones personalizadas.",
        ));
        return None;
    }
    let flags = assignments.activation_flags();
    let mut edit = None;
    egui::Grid::new("onboard-assignment-table")
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            ui.strong(lang.text("Key", "Tecla"));
            if flags.is_some() {
                ui.strong(lang.text("Actuation", "Actuación"));
            }
            ui.strong(lang.text("Action", "Acción"));
            ui.end_row();
            for (index, entry) in assignments.entries.iter().enumerate() {
                let source = stored_remap_source_usage(entry.position);
                ui.strong(key_name(keys, source));
                if let Some(flags) = &flags {
                    let stage = match flags[index] {
                        0 => lang.text("Primary", "Principal").to_owned(),
                        0x20 => lang.text("Secondary", "Secundaria").to_owned(),
                        flag => format!("0x{flag:04X}"),
                    };
                    ui.label(stage);
                }
                ui.label(action_label(lang, &entry.action, keys));
                let secondary = flags.as_ref().and_then(|flags| match flags[index] {
                    0 => Some(false),
                    0x20 => Some(true),
                    _ => None,
                });
                if let Some(secondary) = secondary
                    .filter(|&secondary| remap_at(assignments, source, secondary).is_some())
                    && ui.small_button(lang.text("Edit…", "Editar…")).clicked()
                {
                    edit = Some((source, secondary));
                }
                ui.end_row();
            }
        });
    edit
}
pub(super) fn action_label(
    lang: Language,
    action: &AssignmentAction,
    keys: &[(u16, &str)],
) -> String {
    let AssignmentAction::Remap {
        target_type,
        targets,
        duration_ms,
    } = action
    else {
        return match action {
            AssignmentAction::Macro => "Macro".into(),
            AssignmentAction::Text => lang.text("Text", "Texto").into(),
            AssignmentAction::Unknown { file_type } => {
                format!(
                    "{} (0x{file_type:04X})",
                    lang.text("Unknown action", "Acción desconocida")
                )
            }
            AssignmentAction::Remap { .. } => unreachable!(),
        };
    };
    let label = match target_type {
        1 => lang.text("Keyboard shortcut", "Atajo de teclado"),
        2 => lang.text("Mouse button", "Botón del ratón"),
        3 => lang.text("Media control", "Control multimedia"),
        4 => lang.text("Internal function", "Función interna"),
        5 => lang.text("Game controller button", "Botón de mando"),
        _ => lang.text("Remap", "Reasignación"),
    };
    let values = targets
        .iter()
        .map(|&usage| {
            if *target_type == 1
                && let Some((_, name)) = keys.iter().find(|(code, _)| *code == usage)
            {
                return (*name).into();
            }
            if *target_type == 3
                && let Some(media) = StoredMediaKey::from_usage(usage)
            {
                return media_label(lang, media).to_owned();
            }
            format!("0x{usage:02X}")
        })
        .collect::<Vec<_>>()
        .join(" + ");
    [label.to_owned(), values, format!("{duration_ms} ms")]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtering_finds_localized_keyboard_and_media_names() {
        let context = egui::Context::default();
        let lang = Language::Spanish;
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        for (search, expected) in [
            ("mayus", "Mayús izq."),
            ("reproduccion", "Detener reproducción"),
            ("flecha arriba", "Flecha arriba"),
        ] {
            let mut selected = None;
            let mut output = context.run_ui(Default::default(), |ui| {
                remap_menu(
                    ui,
                    lang,
                    &keys,
                    Some(4),
                    &search_text(search),
                    &mut selected,
                );
            });
            output.textures_delta.clear();
            assert!(
                output.shapes.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == expected)
                }),
                "Missing {expected}"
            );
            assert!(selected.is_none());
        }
    }

    #[test]
    fn assignment_labels_distinguish_mute_from_the_same_keyboard_usage() {
        let language = Language::English;
        let keys = keyboard::named_keys(Layout::IsoEs, language);
        let action = |target_type| AssignmentAction::Remap {
            target_type,
            targets: vec![0xe2],
            duration_ms: 0,
        };
        assert!(action_label(language, &action(1), &keys).contains("Left Alt"));
        assert!(action_label(language, &action(3), &keys).contains("Mute"));
    }

    #[test]
    fn a_new_slot_read_distinguishes_compatible_drafts_from_conflicts() {
        let original_key = Some(None);
        let tab = Some(StoredRemapTarget::Key(0x2b));
        let mute = Some(StoredRemapTarget::Media(StoredMediaKey::Mute));
        assert_eq!(
            compare_remap(original_key, original_key, tab),
            RemapReadback::Rebase
        );
        assert_eq!(
            compare_remap(original_key, Some(mute), tab),
            RemapReadback::Conflict
        );
        assert_eq!(
            compare_remap(original_key, Some(tab), tab),
            RemapReadback::Confirmed
        );
        assert_eq!(
            compare_remap(Some(tab), original_key, None),
            RemapReadback::Confirmed
        );
        assert_eq!(
            compare_remap(Some(tab), None, None),
            RemapReadback::Conflict
        );
        assert_eq!(compare_remap(None, None, tab), RemapReadback::Conflict);
    }
}

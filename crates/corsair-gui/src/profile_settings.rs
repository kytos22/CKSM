use crate::{
    App, DEVICE_REFRESH_INTERVAL, HomeDevice, Page, Reading,
    assignments::action_label,
    draft_review::{Choice, Conflict, conflict_row},
    home::{flash_tap_readings, reading_grid},
    keyboard,
    language::Language,
    performance_ui::settings_card,
    settings_search::SettingsAnchor,
    worker::Command,
};
use corsair_devices::{
    DialMode, Indicator, LightingMode, ProfileSlot, StoredProfileSettings,
    StoredProfileSettingsDraft, StoredSettingsConflict,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::{collections::BTreeMap, time::Instant};

#[derive(Default)]
pub(super) struct ProfileSettingsEditor {
    drafts: BTreeMap<u8, ProfileSettingsDraft>,
    names: BTreeMap<u8, ProfileNameDraft>,
    last_request: Option<(u8, Instant)>,
    read_error: Option<(u8, String)>,
    feedback: Option<(u8, ProfileSave, Result<(), String>)>,
    conflict_review: Option<ProfileConflictReview>,
}

struct OnboardSlotRow {
    slot: u8,
    name: String,
    active: bool,
    editing: bool,
    draft: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum OnboardSlotAction {
    FollowActive,
    Edit(u8),
    Activate(u8),
}

fn onboard_slot_list(
    ui: &mut egui::Ui,
    lang: Language,
    rows: &[OnboardSlotRow],
    following: bool,
    can_activate: bool,
    activating: Option<u8>,
) -> Option<OnboardSlotAction> {
    settings_card(ui, |ui| {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading(lang.text("Onboard profiles", "Perfiles integrados"));
            if ui
                .selectable_label(
                    following,
                    lang.text("Follow active profile", "Seguir el perfil activo"),
                )
                .clicked()
                && !following
            {
                action = Some(OnboardSlotAction::FollowActive);
            }
        });
        for row in rows {
            ui.separator();
            ui.push_id(row.slot, |ui| ui.horizontal_wrapped(|ui| {
                ui.strong(&row.name);
                if row.active {
                    ui.weak(lang.text("Active", "Activo"));
                }
                if row.editing {
                    ui.weak(lang.text("Editing", "En edición"));
                }
                if row.draft {
                    ui.colored_label(ui.visuals().warn_fg_color, lang.text("Draft", "Borrador"));
                }
                let edit = lang.text("Edit settings", "Editar ajustes");
                if ui.button(edit).accessible_name(format!("{edit} · {}", row.name)).clicked() {
                    action = Some(OnboardSlotAction::Edit(row.slot));
                }
                if activating == Some(row.slot) {
                    ui.spinner();
                    ui.weak(lang.text("Activating…", "Activando…"));
                } else if !row.active {
                    let activate = lang.text("Activate saved profile", "Activar perfil guardado");
                    if ui.add_enabled(can_activate, egui::Button::new(activate))
                        .accessible_name(format!("{activate} · {}", row.name))
                        .on_disabled_hover_text(lang.text(
                            "Activation requires a connected keyboard in hardware mode and a confirmed active profile.",
                            "Para activar necesitas el teclado conectado en modo hardware y un perfil activo confirmado.",
                        )).clicked() {
                        action = Some(OnboardSlotAction::Activate(row.slot));
                    }
                }
            }));
        }
        action
    })
}

pub(super) fn slot_label(lang: Language, profiles: &[ProfileSlot], slot: u8) -> String {
    let prefix = format!("{} {slot}", lang.text("Slot", "Ranura"));
    if let Some(profile) = profiles
        .iter()
        .find(|profile| profile.slot == slot && !profile.name.trim().is_empty())
    {
        format!("{prefix} · {}", profile.name.trim())
    } else {
        prefix
    }
}

struct ProfileSettingsDraft {
    expected: StoredProfileSettings,
    proposed: StoredProfileSettingsDraft,
}

struct ProfileNameDraft {
    expected: StoredProfileSettings,
    name: String,
}

struct ProfileConflictReview {
    latest: StoredProfileSettings,
    choices: Vec<Option<Choice>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileSave {
    Settings,
    Name,
}

impl ProfileSettingsEditor {
    pub(super) fn has_draft(&self, slot: u8) -> bool {
        self.draft_locations(slot).next().is_some()
    }

    pub(super) fn draft_locations(&self, slot: u8) -> impl Iterator<Item = SettingsAnchor> {
        [
            (self.names.contains_key(&slot), SettingsAnchor::ProfileName),
            (
                self.drafts.contains_key(&slot),
                SettingsAnchor::ProfileSlotSettings,
            ),
        ]
        .into_iter()
        .filter_map(|(pending, anchor)| pending.then_some(anchor))
    }

    pub(super) fn refresh(&mut self) {
        self.last_request = None;
        self.conflict_review = None;
    }

    pub(super) fn reset_readings(&mut self) {
        self.refresh();
        self.read_error = None;
        self.feedback = None;
    }

    pub(super) fn read_result(
        &mut self,
        slot: u8,
        result: Result<StoredProfileSettings, String>,
        current: &mut Option<StoredProfileSettings>,
    ) {
        match result {
            Ok(settings) => {
                if let Some(draft) = self.drafts.get_mut(&slot) {
                    if draft.expected != settings
                        && let Some(rebased) =
                            settings.rebase_settings_draft(&draft.expected, &draft.proposed)
                    {
                        draft.expected = settings.clone();
                        draft.proposed = rebased;
                    }
                    if settings.editable_draft().as_ref() == Some(&draft.proposed) {
                        self.drafts.remove(&slot);
                    }
                }
                if let Some(draft) = self.names.get_mut(&slot) {
                    if draft.name.trim() == settings.profile.name {
                        self.names.remove(&slot);
                    } else if draft.expected.profile == settings.profile {
                        draft.expected = settings.clone();
                    }
                }
                *current = Some(settings);
                self.read_error = None;
            }
            Err(error) => {
                self.read_error = Some((slot, error));
            }
        }
    }

    pub(super) fn save_result(
        &mut self,
        slot: u8,
        result: Result<StoredProfileSettings, String>,
        current: &mut Option<StoredProfileSettings>,
    ) {
        let feedback = match result {
            Ok(settings) => {
                self.read_result(slot, Ok(settings), current);
                self.drafts.remove(&slot);
                Ok(())
            }
            Err(error) => {
                self.refresh();
                Err(error)
            }
        };
        self.feedback = Some((slot, ProfileSave::Settings, feedback));
    }

    pub(super) fn rename_result(
        &mut self,
        slot: u8,
        result: Result<StoredProfileSettings, String>,
        current: &mut Option<StoredProfileSettings>,
    ) {
        let feedback = match result {
            Ok(settings) => {
                if let Some(draft) = self.drafts.get_mut(&slot)
                    && draft.expected.same_settings_as(&settings)
                {
                    draft.expected = settings.clone();
                }
                self.read_result(slot, Ok(settings), current);
                self.names.remove(&slot);
                Ok(())
            }
            Err(error) => {
                self.refresh();
                Err(error)
            }
        };
        self.feedback = Some((slot, ProfileSave::Name, feedback));
    }
}

impl App {
    pub(super) fn keyboard_profile_activation_available(&self) -> bool {
        self.can_read_memory()
            && self.keyboard_profile_activation.is_none()
            && self.keyboard_active_slot.is_some()
            && self
                .lighting
                .is_some_and(|lighting| lighting.mode == LightingMode::Hardware)
    }

    pub(super) fn activate_keyboard_profile(&mut self, target: u8) {
        let Some((keyboard, expected)) = self.paired.clone().zip(self.keyboard_active_slot) else {
            return;
        };
        if target != expected
            && (1..=5).contains(&target)
            && self.keyboard_profile_activation_available()
            && self.command(Command::SelectKeyboardProfile {
                keyboard,
                expected,
                target,
            })
        {
            self.keyboard_profile_activation = Some(target);
            self.read_pending = true;
        }
    }

    pub(super) fn keyboard_profile_list(&mut self, ui: &mut egui::Ui) -> bool {
        if self.paired.is_none() {
            return false;
        }
        let lang = self.language;
        let rows: Vec<_> = (1..=5)
            .map(|slot| OnboardSlotRow {
                slot,
                name: slot_label(lang, &self.slots, slot),
                active: self.keyboard_active_slot == Some(slot),
                editing: self.keyboard_review_slot() == Some(slot),
                draft: Page::for_device(HomeDevice::Keyboard)
                    .iter()
                    .any(|&page| self.has_keyboard_profile_draft(page, slot)),
            })
            .collect();
        let action = onboard_slot_list(
            ui,
            lang,
            &rows,
            self.keyboard_edit_slot.is_none(),
            self.keyboard_profile_activation_available(),
            self.keyboard_profile_activation,
        );
        ui.add_space(12.0);
        match action {
            Some(OnboardSlotAction::Edit(slot)) => {
                self.select_edit_profile(Some(slot));
                ui.ctx().request_repaint();
                true
            }
            Some(OnboardSlotAction::FollowActive) => {
                self.select_edit_profile(None);
                ui.ctx().request_repaint();
                false
            }
            Some(OnboardSlotAction::Activate(slot)) => {
                self.activate_keyboard_profile(slot);
                false
            }
            None => false,
        }
    }

    pub(super) fn profile_settings_footer(&mut self, ui: &mut egui::Ui) {
        let Some(slot) = self.keyboard_review_slot() else {
            return;
        };
        let confirmed_slot = self.edit_profile_slot() == Some(slot);
        let current = self
            .stored_profile_settings
            .as_ref()
            .filter(|data| data.profile.slot == slot && confirmed_slot && self.control_present());
        let editor = &self.profile_settings_editor;
        let saved = editor
            .feedback
            .as_ref()
            .is_some_and(|(saved_slot, kind, result)| {
                *saved_slot == slot && *kind == ProfileSave::Settings && result.is_ok()
            });
        if !editor.drafts.contains_key(&slot) && !saved {
            return;
        }
        let editable = confirmed_slot
            && self.can_read_memory()
            && self
                .lighting
                .is_some_and(|status| status.mode == LightingMode::Hardware)
            && editor
                .read_error
                .as_ref()
                .is_none_or(|(failed_slot, _)| *failed_slot != slot);
        let action = egui::Panel::bottom("keyboard-profile-settings-actions")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                self.profile_settings_editor.settings_actions(
                    ui,
                    self.language,
                    slot,
                    current,
                    editable,
                )
            })
            .inner;
        if let Some(command) = action
            && self.command(command)
        {
            self.memory_pending = true;
            self.profile_settings_editor.feedback = None;
        }
    }

    pub(super) fn onboard_slot_settings(&mut self, ui: &mut egui::Ui, reveal: bool) {
        let lang = self.language;
        let Some(slot) = self.keyboard_review_slot() else {
            if self.control_present() {
                ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            } else {
                ui.label(self.status());
            }
            return;
        };
        let heading = ui.heading(slot_label(lang, &self.slots, slot));
        if reveal || self.take_settings_anchor(SettingsAnchor::ProfileSlotSettings) {
            heading.scroll_to_me(Some(egui::Align::TOP));
        }
        if !self.control_present() || self.edit_profile_slot() != Some(slot) {
            if self.control_present() {
                ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            } else {
                ui.label(self.status());
            }
            if let Some(last_saved) = self.profile_settings_editor.draft_baseline(slot).cloned() {
                ui.weak(lang.text(
                    "You can review the draft while SPM waits for the current profile.",
                    "Puedes revisar el borrador mientras SPM espera la lectura actual del perfil.",
                ));
                self.profile_settings_editor.show(
                    ui,
                    lang,
                    slot,
                    Some(&last_saved),
                    false,
                    &mut self.settings_anchor,
                );
            }
            return;
        }
        let hardware_mode = self
            .lighting
            .is_some_and(|status| status.mode == LightingMode::Hardware);
        let can_save = hardware_mode && self.can_read_memory();
        if self.lighting.is_some() && !hardware_mode {
            ui.weak(lang.text(
                "Switch to hardware mode to save profile settings.",
                "Activa el modo hardware para guardar los ajustes del perfil.",
            ));
        }
        let request = self.profile_settings_editor.show(
            ui,
            lang,
            slot,
            self.stored_profile_settings.as_ref(),
            can_save,
            &mut self.settings_anchor,
        );
        if let Some(command) = request {
            if self.command(command) {
                self.memory_pending = true;
                self.profile_settings_editor.feedback = None;
            }
        } else {
            self.poll_profile_settings(ui, slot);
        }
    }

    fn poll_profile_settings(&mut self, ui: &egui::Ui, slot: u8) {
        if !self.can_read_memory() {
            return;
        }
        let now = Instant::now();
        let periodic = self
            .profile_settings_editor
            .last_request
            .filter(|(previous, _)| *previous == slot);
        if let Some((_, due)) = periodic
            && now < due
        {
            ui.ctx().request_repaint_after(due - now);
            return;
        }
        if crate::background_reads::allowed(ui.ctx(), periodic.is_some())
            && self.command(Command::ReadProfileSettings(slot))
        {
            self.memory_pending = true;
            self.profile_settings_editor.last_request = Some((slot, now + DEVICE_REFRESH_INTERVAL));
            ui.ctx().request_repaint_after(DEVICE_REFRESH_INTERVAL);
        }
    }
}

impl ProfileSettingsEditor {
    fn draft_baseline(&self, slot: u8) -> Option<&StoredProfileSettings> {
        self.drafts
            .get(&slot)
            .map(|draft| &draft.expected)
            .or_else(|| self.names.get(&slot).map(|draft| &draft.expected))
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        current: Option<&StoredProfileSettings>,
        editable: bool,
        anchor: &mut Option<SettingsAnchor>,
    ) -> Option<Command> {
        ui.add_space(10.0);
        if let Some((_, kind, result)) = self
            .feedback
            .as_ref()
            .filter(|(result_slot, _, _)| *result_slot == slot)
        {
            if let Err(error) = result {
                ui.colored_label(ui.visuals().error_fg_color, error);
            } else if *kind == ProfileSave::Name {
                ui.label(lang.text(
                    "Profile name saved and verified on the keyboard.",
                    "Nombre del perfil guardado y verificado en el teclado.",
                ));
            }
        }
        let read_error = self
            .read_error
            .as_ref()
            .filter(|(result_slot, _)| *result_slot == slot);
        if let Some((_, error)) = read_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(current) = current.filter(|settings| settings.profile.slot == slot) else {
            if read_error.is_none() {
                ui.weak(lang.text(
                    "Reading saved profile settings…",
                    "Leyendo los ajustes guardados…",
                ));
            }
            return None;
        };
        let editable = editable && read_error.is_none();
        if let Some(rename) = profile_name(ui, lang, current, &mut self.names, editable, anchor) {
            return Some(rename);
        }
        ui.add_space(12.0);
        let Some(original) = current.editable_draft() else {
            show_settings(ui, lang, Layout::IsoEs, current);
            return None;
        };
        let previous = self.drafts.get(&slot);
        let stale = previous.is_some_and(|draft| draft.expected != *current);
        let before = previous.map_or(&original, |draft| &draft.proposed);
        let mut proposed = before.clone();
        profile_fields(
            ui,
            lang,
            &mut proposed,
            &original,
            editable && !stale,
            anchor,
        );
        if proposed != *before && !stale {
            if proposed == original {
                self.drafts.remove(&slot);
            } else {
                self.drafts.insert(
                    slot,
                    ProfileSettingsDraft {
                        expected: current.clone(),
                        proposed,
                    },
                );
            }
            self.feedback = None;
            ui.ctx().request_repaint();
        }
        None
    }

    fn settings_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        current: Option<&StoredProfileSettings>,
        editable: bool,
    ) -> Option<Command> {
        let profile = current.or_else(|| self.draft_baseline(slot));
        let label = slot_label(
            lang,
            profile.map_or(&[], |data| std::slice::from_ref(&data.profile)),
            slot,
        );
        let Some(draft) = self.drafts.get(&slot) else {
            ui.horizontal_wrapped(|ui| {
                ui.strong(label);
                ui.label(lang.text(
                    "Settings saved and verified.",
                    "Ajustes guardados y verificados.",
                ));
            });
            return None;
        };
        let stale = current.is_some_and(|current| draft.expected != *current);
        let mut groups = Vec::new();
        if let Some(original) = draft.expected.editable_draft() {
            if draft.proposed.dial_modes != original.dial_modes
                || draft.proposed.dial_mode_index != original.dial_mode_index
            {
                groups.push(lang.text("Control dial", "Dial de control"));
            }
            if draft.proposed.indicators != original.indicators {
                groups.push(lang.text("Indicator colors", "Colores de los indicadores"));
            }
            if draft.proposed.shortcut_mask != original.shortcut_mask {
                groups.push(lang.text("Win Lock shortcuts", "Atajos del bloqueo Win"));
            }
        }
        let (save, discard) = settings_footer_controls(
            ui,
            lang,
            slot,
            &label,
            &groups,
            editable && current.is_some() && !stale,
        );
        if discard {
            self.drafts.remove(&slot);
            self.feedback = None;
            self.conflict_review = None;
            ui.ctx().request_repaint();
            return None;
        }
        if let Some(current) = current.filter(|_| stale) {
            if let Some(proposed) = profile_conflict_review(
                ui,
                lang,
                draft,
                current,
                &mut self.conflict_review,
                editable,
            ) {
                if current.editable_draft().as_ref() == Some(&proposed) {
                    self.drafts.remove(&slot);
                } else {
                    self.drafts.insert(
                        slot,
                        ProfileSettingsDraft {
                            expected: current.clone(),
                            proposed,
                        },
                    );
                }
                self.feedback = None;
                ui.ctx().request_repaint();
                return None;
            }
        } else {
            self.conflict_review = None;
        }
        save.then(|| Command::SaveProfileSettings {
            expected: draft.expected.clone(),
            proposed: draft.proposed.clone(),
        })
    }
}

fn profile_conflict_review(
    ui: &mut egui::Ui,
    lang: Language,
    pending: &ProfileSettingsDraft,
    current: &StoredProfileSettings,
    review: &mut Option<ProfileConflictReview>,
    editable: bool,
) -> Option<StoredProfileSettingsDraft> {
    let Some(merge) = current.review_settings_draft(&pending.expected, &pending.proposed, &[])
    else {
        *review = None;
        ui.weak(lang.text(
            "The saved profile changed. Discard this draft to edit the current settings.",
            "El perfil guardado cambió. Descarta el borrador para editar los ajustes actuales.",
        ));
        return None;
    };
    if ui
        .button(lang.text("Review changes…", "Revisar cambios…"))
        .clicked()
    {
        *review = Some(ProfileConflictReview {
            latest: current.clone(),
            choices: Vec::new(),
        });
    }
    let state = review.as_mut()?;
    if state.latest != *current {
        state.latest = current.clone();
        state.choices.clear();
    }
    state.choices.resize(merge.conflicts.len(), None);
    let original = pending.expected.editable_draft()?;
    let latest = current.editable_draft()?;
    let dialog = egui::Modal::new(egui::Id::unique("keyboard-profile-conflicts")).show(
        ui.ctx(),
        |ui| {
            ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(280.0, 500.0));
            ui.heading(lang.text("Review profile changes", "Revisar cambios del perfil"));
            ui.label(slot_label(lang, std::slice::from_ref(&current.profile), current.profile.slot));
            ui.weak(lang.text(
                "Choose a value for each setting changed in both places.",
                "Elige un valor para cada ajuste que cambió en ambos sitios.",
            ));
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() - 220.0).clamp(110.0, 360.0))
                .show(ui, |ui| {
                    for (index, &field) in merge.conflicts.iter().enumerate() {
                        let conflict = describe_profile_conflict(lang, field, [&original, &latest, &pending.proposed]);
                        ui.push_id(index, |ui| {
                            conflict_row(
                                ui,
                                lang,
                                conflict,
                                &mut state.choices[index],
                                lang.text("Use keyboard value", "Usar valor del teclado"),
                            );
                        });
                    }
                });
            let mut resolved = None;
            if editable && state.choices.iter().all(Option::is_some) {
                let keep: Vec<_> = merge
                    .conflicts
                    .iter()
                    .zip(&state.choices)
                    .filter_map(|(&field, &choice)| (choice == Some(Choice::Draft)).then_some(field))
                    .collect();
                resolved = current
                    .review_settings_draft(&pending.expected, &pending.proposed, &keep)
                    .map(|review| review.draft);
                if resolved.is_none() {
                    ui.weak(lang.text(
                        "A selected draft value is unavailable in the current profile.",
                        "Un valor del borrador seleccionado no está disponible en el perfil actual.",
                    ));
                }
            }
            ui.horizontal_wrapped(|ui| {
                let back = ui.button(lang.text("Back to editing", "Volver a editar")).clicked();
                let update = ui
                    .add_enabled(
                        resolved.is_some(),
                        egui::Button::new(lang.text("Update draft", "Actualizar borrador"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                (back, update.then_some(resolved).flatten())
            })
            .inner
        },
    );
    let close = dialog.should_close();
    let (back, resolved) = dialog.inner;
    if back || close || resolved.is_some() {
        *review = None;
    }
    resolved
}

fn describe_profile_conflict(
    lang: Language,
    field: StoredSettingsConflict,
    snapshots: [&StoredProfileSettingsDraft; 3],
) -> Conflict {
    let hex = |[r, g, b]: [u8; 3]| format!("#{r:02X}{g:02X}{b:02X}");
    let (setting, [original, saved, draft]) = match field {
        StoredSettingsConflict::Dial => (
            lang.text("Control dial", "Dial de control"),
            snapshots.map(|draft| {
                draft
                    .dial_modes
                    .iter()
                    .enumerate()
                    .map(|(index, mode)| {
                        let name = dial_label(lang, mode.code);
                        let color = hex([mode.rgba[0], mode.rgba[1], mode.rgba[2]]);
                        let saved = if draft.dial_mode_index == Some(index as u32) {
                            lang.text(" · selected", " · seleccionado")
                        } else {
                            ""
                        };
                        format!("{}. {name} · {color}{saved}", index + 1)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
        ),
        StoredSettingsConflict::Indicator(indicator) => (
            indicator_label(lang, indicator),
            snapshots.map(|draft| {
                draft
                    .indicators
                    .iter()
                    .find(|entry| entry.indicator == indicator)
                    .map_or_else(
                        || lang.text("Unavailable", "No disponible").to_owned(),
                        |entry| hex(entry.rgb),
                    )
            }),
        ),
    };
    Conflict {
        setting: setting.into(),
        original,
        saved,
        draft,
        can_keep: true,
    }
}

fn settings_footer_controls(
    ui: &mut egui::Ui,
    lang: Language,
    slot: u8,
    label: &str,
    groups: &[&str],
    editable: bool,
) -> (bool, bool) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(label);
        if !groups.is_empty() {
            ui.weak(groups.join(" · "));
        }
        let save = ui
            .add_enabled(
                editable,
                egui::Button::new(format!(
                    "{} {slot}",
                    lang.text("Save settings to slot", "Guardar ajustes en ranura"),
                ))
                .fill(ui.visuals().selection.bg_fill),
            )
            .clicked();
        let discard = ui
            .button(lang.text("Discard settings", "Descartar ajustes"))
            .clicked();
        (save, discard)
    })
    .inner
}

fn profile_name(
    ui: &mut egui::Ui,
    lang: Language,
    current: &StoredProfileSettings,
    names: &mut BTreeMap<u8, ProfileNameDraft>,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) -> Option<Command> {
    let slot = current.profile.slot;
    let stored_name = &current.profile.name;
    settings_card(ui, |ui| {
        let label = ui.strong(lang.text("Profile name", "Nombre del perfil"));
        SettingsAnchor::ProfileName.scroll_to(anchor, label.clone());
        let Some(limit) = current.profile_name_limit() else {
            ui.label(stored_name);
            return None;
        };
        let pending = names.get(&slot);
        let stale = pending.is_some_and(|draft| draft.expected.profile != current.profile);
        let mut name = pending.map_or_else(|| stored_name.clone(), |draft| draft.name.clone());
        let changed = ui
            .add_enabled(
                editable && !stale,
                egui::TextEdit::singleline(&mut name)
                    .id_salt(("keyboard-profile-name", slot))
                    .desired_width(310.0),
            )
            .labelled_by(label.id)
            .changed();
        if changed {
            if name == *stored_name {
                names.remove(&slot);
            } else {
                names.insert(
                    slot,
                    ProfileNameDraft {
                        expected: current.clone(),
                        name,
                    },
                );
            }
        }
        let draft = names.get(&slot)?;
        let name = draft.name.trim();
        ui.weak(format!(
            "{} · {stored_name}",
            lang.text("Saved name", "Nombre guardado"),
        ));
        if stale {
            ui.weak(lang.text(
                "The name changed on the keyboard.",
                "El nombre cambió en el teclado.",
            ));
            let same_slot = draft.expected.profile.descriptor_resource
                == current.profile.descriptor_resource
                && draft.expected.profile.primary_actuation_resource
                    == current.profile.primary_actuation_resource;
            if same_slot
                && ui
                    .add_enabled(
                        editable,
                        egui::Button::new(
                            lang.text("Keep proposed name", "Conservar nombre propuesto"),
                        ),
                    )
                    .clicked()
            {
                if let Some(draft) = names.get_mut(&slot) {
                    draft.expected = current.clone();
                }
                ui.ctx().request_repaint();
                return None;
            }
        }
        let valid = current.valid_profile_name(name);
        if !valid {
            let detail = match lang {
                Language::English => format!("Enter a name of up to {limit} UTF-8 bytes."),
                Language::Spanish => {
                    format!("Introduce un nombre de hasta {limit} bytes en UTF-8.")
                }
            };
            ui.colored_label(ui.visuals().error_fg_color, detail);
        }
        let (save, discard) = ui
            .horizontal_wrapped(|ui| {
                let save = ui
                    .add_enabled(
                        editable && !stale && valid && name != stored_name,
                        egui::Button::new(lang.text("Save name", "Guardar nombre"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                let discard = ui.button(lang.text("Discard", "Descartar")).clicked();
                (save, discard)
            })
            .inner;
        if discard {
            names.remove(&slot);
            return None;
        }
        save.then(|| Command::RenameProfile {
            expected: draft.expected.clone(),
            name: name.to_owned(),
        })
    })
}

fn profile_fields(
    ui: &mut egui::Ui,
    lang: Language,
    draft: &mut StoredProfileSettingsDraft,
    saved: &StoredProfileSettingsDraft,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) {
    if !draft.dial_modes.is_empty() {
        dial_controls(ui, lang, draft, saved, editable, anchor);
        ui.add_space(12.0);
    }
    let can_edit_properties = editable && draft.can_edit_properties();
    if !draft.indicators.is_empty() {
        settings_card(ui, |ui| {
            SettingsAnchor::ProfileIndicators.scroll_to(
                anchor,
                ui.heading(lang.text("Indicator colors", "Colores de los indicadores")),
            );
            egui::Grid::new("onboard-edit-indicators")
                .spacing([18.0, 7.0])
                .show(ui, |ui| {
                    for entry in &mut draft.indicators {
                        let label = ui.label(indicator_label(lang, entry.indicator));
                        ui.add_enabled_ui(can_edit_properties, |ui| {
                            crate::color_control::srgb(ui, lang, label.id, &mut entry.rgb);
                        });
                        ui.end_row();
                    }
                });
        });
        ui.add_space(12.0);
    }
    if let Some(mask) = &mut draft.shortcut_mask {
        settings_card(ui, |ui| {
            SettingsAnchor::ProfileWinLock.scroll_to(
                anchor,
                ui.heading(lang.text("Win Lock shortcuts", "Atajos del bloqueo Win")),
            );
            ui.weak(lang.text(
                "These shortcuts are blocked when Win Lock is active.",
                "Estos atajos se bloquean al activar el bloqueo Win.",
            ));
            for (bit, title) in shortcut_labels(lang) {
                let mut selected = *mask & bit != 0;
                if ui
                    .add_enabled(
                        can_edit_properties,
                        egui::Checkbox::new(&mut selected, title),
                    )
                    .changed()
                {
                    *mask = if selected { *mask | bit } else { *mask & !bit };
                }
            }
        });
    }
}

pub(super) fn shortcut_labels(lang: Language) -> [(u32, &'static str); 4] {
    [
        (1, lang.text("Windows key", "Tecla Win")),
        (2, "Alt + Tab"),
        (4, "Alt + F4"),
        (8, lang.text("Shift + Tab", "Mayús + Tab")),
    ]
}

fn dial_controls(
    ui: &mut egui::Ui,
    lang: Language,
    draft: &mut StoredProfileSettingsDraft,
    saved: &StoredProfileSettingsDraft,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) {
    let can_reorder = draft.can_reorder_dial_modes();
    let can_change_modes = draft.can_change_dial_modes();
    let can_edit_dial = editable && draft.can_edit_dial_colors();
    let can_select_mode = editable && draft.can_edit_properties();
    settings_card(ui, |ui| {
        SettingsAnchor::ProfileDial.scroll_to(
            anchor,
            ui.heading(lang.text("Control dial", "Dial de control")),
        );
        ui.weak(lang.text(
            "Press Fn + F12 to cycle through these modes in order.",
            "Pulsa Fn + F12 para recorrer estos modos en orden.",
        ));
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        let mut add = None;
        let available: Vec<_> = draft.available_dial_modes().collect();
        ui.horizontal_wrapped(|ui| {
            if let Some(index) = &mut draft.dial_mode_index {
                let label = ui.label(lang.text("Mode to save", "Modo que guardar"));
                let name = draft
                    .dial_modes
                    .get(*index as usize)
                    .map_or_else(|| format!("{index}"), |mode| dial_label(lang, mode.code));
                ui.add_enabled_ui(can_select_mode, |ui| {
                    egui::ComboBox::from_id_salt("saved-dial-index")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for (position, mode) in draft.dial_modes.iter().enumerate() {
                                ui.selectable_value(
                                    index,
                                    position as u32,
                                    dial_label(lang, mode.code),
                                );
                            }
                        })
                        .response
                        .labelled_by(label.id)
                });
            }
            if let Some(current) = selected_dial_mode(saved) {
                ui.weak(format!(
                    "{} · {}",
                    lang.text("Saved in slot", "Guardado en la ranura"),
                    dial_label(lang, current.code),
                ));
            }
            if can_change_modes {
                let has_modes = !available.is_empty();
                ui.add_enabled_ui(editable && has_modes, |ui| {
                    let menu = ui
                        .menu_button(lang.text("Add mode", "Añadir modo"), |ui| {
                            for code in available {
                                if ui.button(dial_label(lang, code)).clicked() {
                                    add = Some(code);
                                    ui.close();
                                }
                            }
                        })
                        .response;
                    if !has_modes {
                        menu.on_disabled_hover_text(lang.text(
                            "All supported modes are already enabled.",
                            "Ya están activos todos los modos compatibles.",
                        ));
                    }
                });
            }
            if editable
                && (draft.dial_modes != saved.dial_modes
                    || draft.dial_mode_index != saved.dial_mode_index)
                && ui
                    .button(lang.text("Discard dial changes", "Descartar cambios del dial"))
                    .clicked()
            {
                draft.dial_modes.clone_from(&saved.dial_modes);
                draft.dial_mode_index = saved.dial_mode_index;
            }
        });
        if let Some(code) = add
            && draft.add_dial_mode(code)
            && let Some(saved) = saved.dial_modes.iter().find(|mode| mode.code == code)
            && let Some(added) = draft.dial_modes.last_mut()
        {
            added.rgba = saved.rgba;
        }
        if let Some(selected) = selected_dial_mode(draft) {
            ui.horizontal_wrapped(|ui| show_dial_actions(ui, lang, selected, &keys));
        }
        let mut swap = None;
        let mut remove = None;
        let count = draft.dial_modes.len();
        egui::Grid::new("onboard-dial-modes")
            .num_columns(4)
            .spacing([14.0, 7.0])
            .striped(true)
            .show(ui, |ui| {
                ui.weak(lang.text("Mode", "Modo"));
                ui.weak(lang.text("F12 color", "Color de F12"));
                if can_reorder {
                    ui.weak(lang.text("Order", "Orden"));
                } else {
                    ui.label("");
                }
                ui.label("");
                ui.end_row();
                for (index, mode) in draft.dial_modes.iter_mut().enumerate() {
                    let name = dial_label(lang, mode.code);
                    let label = ui.strong(format!("{} · {name}", index + 1));
                    let mut rgb = [mode.rgba[0], mode.rgba[1], mode.rgba[2]];
                    if ui
                        .add_enabled_ui(can_edit_dial, |ui| {
                            crate::color_control::srgb(ui, lang, label.id, &mut rgb)
                        })
                        .inner
                    {
                        mode.rgba[..3].copy_from_slice(&rgb);
                    }
                    if can_reorder {
                        ui.horizontal(|ui| {
                            let up = lang.text("Up", "Subir");
                            if ui
                                .add_enabled(editable && index > 0, egui::Button::new(up))
                                .accessible_name(format!("{up} · {name}"))
                                .clicked()
                            {
                                swap = Some((index, index - 1));
                            }
                            let down = lang.text("Down", "Bajar");
                            if ui
                                .add_enabled(editable && index + 1 < count, egui::Button::new(down))
                                .accessible_name(format!("{down} · {name}"))
                                .clicked()
                            {
                                swap = Some((index, index + 1));
                            }
                        });
                    } else {
                        ui.label("");
                    }
                    ui.horizontal(|ui| {
                        let actions = lang.text("Actions", "Acciones");
                        ui.menu_button(actions, |ui| {
                            ui.strong(&name);
                            show_dial_actions(ui, lang, mode, &keys);
                        })
                        .response
                        .accessible_name(format!("{actions} · {name}"));
                        if can_change_modes {
                            let remove_label = lang.text("Remove", "Quitar");
                            let button = ui
                                .add_enabled(editable && count > 1, egui::Button::new(remove_label))
                                .accessible_name(format!("{remove_label} · {name}"));
                            if button.clicked() {
                                remove = Some(index);
                            }
                            if count == 1 {
                                button.on_disabled_hover_text(lang.text(
                                    "Keep at least one mode enabled.",
                                    "Deja al menos un modo activo.",
                                ));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        if let Some((one, two)) = swap {
            swap_dial_modes(draft, one, two);
        }
        if let Some(index) = remove {
            draft.remove_dial_mode(index);
        }
    });
}

fn selected_dial_mode(draft: &StoredProfileSettingsDraft) -> Option<&DialMode> {
    usize::try_from(draft.dial_mode_index?)
        .ok()
        .and_then(|index| draft.dial_modes.get(index))
}

fn swap_dial_modes(draft: &mut StoredProfileSettingsDraft, one: usize, two: usize) {
    draft.dial_modes.swap(one, two);
    if let Some(index) = &mut draft.dial_mode_index {
        if *index as usize == one {
            *index = two as u32;
        } else if *index as usize == two {
            *index = one as u32;
        }
    }
}

fn indicator_label(lang: Language, indicator: Indicator) -> &'static str {
    match indicator {
        Indicator::Profile => lang.text("Profile", "Perfil"),
        Indicator::WinLock => lang.text("Windows lock", "Bloqueo de Windows"),
        Indicator::CapsLock => lang.text("Caps Lock", "Bloq Mayús"),
        Indicator::ScrollLock => lang.text("Scroll Lock", "Bloq Despl"),
        Indicator::FnShortcut => lang.text("Fn shortcuts", "Atajos Fn"),
        Indicator::FlashTap => "FlashTap",
        Indicator::RapidTrigger => "Rapid Trigger",
    }
}

fn show_settings(
    ui: &mut egui::Ui,
    lang: Language,
    layout: Layout,
    settings: &StoredProfileSettings,
) {
    ui.add_space(12.0);
    ui.strong(format!(
        "{} {} · {}",
        lang.text("Slot", "Ranura"),
        settings.profile.slot,
        settings.profile.name
    ));
    let mut readings = Vec::new();
    if let Some(mask) = settings.shortcut_mask {
        readings.push(match mask {
            0 => Reading::localized(
                "Protected shortcuts",
                "Atajos protegidos",
                "None",
                "Ninguno",
            ),
            1 => Reading::localized(
                "Protected shortcuts",
                "Atajos protegidos",
                "Windows key",
                "Tecla Win",
            ),
            _ => Reading::new(
                "Shortcut mask",
                "Máscara de atajos",
                format!("0x{mask:02X}"),
            ),
        });
    }
    if let Some(status) = settings.flash_tap {
        readings.extend(flash_tap_readings(status, layout, lang));
    }
    if !readings.is_empty() {
        ui.add_space(6.0);
        reading_grid(ui, "onboard-performance-settings", lang, &readings);
    }
    if settings.indicators.is_empty() && settings.dial_modes.is_empty() && readings.is_empty() {
        ui.weak(lang.text(
            "This slot has no supported settings.",
            "La ranura no contiene ajustes compatibles.",
        ));
        return;
    }
    if !settings.indicators.is_empty() {
        ui.add_space(4.0);
        ui.label(lang.text("Indicator colors", "Colores de los indicadores"));
        egui::Grid::new("onboard-indicators")
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                for entry in &settings.indicators {
                    ui.weak(indicator_label(lang, entry.indicator));
                    color(ui, entry.rgb);
                    ui.end_row();
                }
            });
    }
    if !settings.dial_modes.is_empty() {
        ui.add_space(8.0);
        ui.label(lang.text("Enabled dial modes", "Modos habilitados del dial"));
        let keys = keyboard::named_keys(Layout::IsoEs, lang);
        for (index, mode) in settings.dial_modes.iter().enumerate() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong(dial_label(lang, mode.code));
                let [r, g, b, _] = mode.rgba;
                color(ui, [r, g, b]);
                if settings.stored_dial_mode_index == Some(index as u32) {
                    ui.weak(lang.text("Stored selection", "Selección guardada"));
                }
            });
            ui.indent(("onboard-dial-actions", index), |ui| {
                show_dial_actions(ui, lang, mode, &keys);
            });
        }
    }
}

fn show_dial_actions(ui: &mut egui::Ui, lang: Language, mode: &DialMode, keys: &[(u16, &str)]) {
    let turns = [
        lang.text("Clockwise", "Horario"),
        lang.text("Counterclockwise", "Antihorario"),
        lang.text("Press", "Pulsar"),
    ];
    if mode.actions.is_empty() {
        let actions = match mode.code {
            1 => [
                lang.text("Brighter", "Subir el brillo"),
                lang.text("Dimmer", "Bajar el brillo"),
                lang.text("Toggle lighting", "Encender o apagar la luz"),
            ],
            4 => [
                lang.text("Scroll down", "Desplazar abajo"),
                lang.text("Scroll up", "Desplazar arriba"),
                lang.text("Page end", "Fin de página"),
            ],
            5 => [
                lang.text("Scroll right", "Desplazar a la derecha"),
                lang.text("Scroll left", "Desplazar a la izquierda"),
                lang.text("Page end", "Fin de página"),
            ],
            7 | 12 => [
                lang.text("Zoom in", "Acercar"),
                lang.text("Zoom out", "Alejar"),
                lang.text("Reset zoom", "Restablecer zoom"),
            ],
            13 => [
                lang.text("Volume up", "Subir volumen"),
                lang.text("Volume down", "Bajar volumen"),
                lang.text("Toggle mute", "Activar o quitar el silencio"),
            ],
            _ => return,
        };
        for (trigger, action) in turns.into_iter().zip(actions) {
            ui.label(format!("{trigger} · {action}"));
        }
    } else {
        for action in &mode.actions {
            let trigger = match action.trigger {
                0 => turns[0].to_owned(),
                1 => turns[1].to_owned(),
                2 => lang.text("Release", "Soltar el dial").into(),
                code => format!("{} 0x{code:02X}", lang.text("Event", "Evento")),
            };
            if let Some(assignment) = &action.assignment {
                let text = action_label(lang, assignment, keys);
                ui.label(format!("{trigger} · {text}"));
            }
        }
    }
}

fn color(ui: &mut egui::Ui, [r, g, b]: [u8; 3]) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 3.0, egui::Color32::from_rgb(r, g, b));
        ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
    });
}

fn dial_label(lang: Language, code: u8) -> String {
    match code {
        0 => lang.text("Custom actions", "Acciones personalizadas"),
        1 => lang.text("Brightness", "Brillo"),
        3 | 9 | 10 => lang.text("Track navigation", "Navegación por pista"),
        4 => lang.text("Vertical scrolling", "Desplazamiento vertical"),
        5 => lang.text("Horizontal scrolling", "Desplazamiento horizontal"),
        6 | 11 => lang.text("Switch applications", "Cambiar de aplicación"),
        7 | 12 => "Zoom",
        8 => lang.text("Track selector", "Selector de pista"),
        13 => lang.text("Volume", "Volumen"),
        14 => lang.text("Macro recording", "Grabación de macros"),
        16 => lang.text("Actuation distance", "Distancia de actuación"),
        17 => lang.text("Screen brightness", "Brillo de pantalla"),
        _ => return format!("{} {code}", lang.text("Mode", "Modo")),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboard_slots_keep_editing_and_activation_separate() {
        let context = egui::Context::default();
        let rows = [
            OnboardSlotRow {
                slot: 1,
                name: "Ranura 1 · Trabajo".into(),
                active: true,
                editing: false,
                draft: false,
            },
            OnboardSlotRow {
                slot: 5,
                name: "Ranura 5 · Juego".into(),
                active: false,
                editing: true,
                draft: true,
            },
        ];
        let render = |pos: Option<egui::Pos2>, can_activate, activating| {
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
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 475.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    action = onboard_slot_list(
                        ui,
                        Language::Spanish,
                        &rows,
                        false,
                        can_activate,
                        activating,
                    )
                },
            );
            output.textures_delta.clear();
            (output, action)
        };
        let locate = |output: &egui::FullOutput, label| {
            output
                .shapes
                .iter()
                .rev()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
        };
        let (initial, action) = render(None, true, None);
        assert!(action.is_none());
        assert!(locate(&initial, "Activo").is_some());
        assert!(locate(&initial, "En edición").is_some());
        assert!(locate(&initial, "Borrador").is_some());
        let activate = locate(&initial, "Activar perfil guardado").unwrap();
        let edit = locate(&initial, "Editar ajustes").unwrap();
        let follow = locate(&initial, "Seguir el perfil activo").unwrap();
        assert_eq!(
            render(Some(edit), true, None).1,
            Some(OnboardSlotAction::Edit(5))
        );
        assert_eq!(
            render(Some(follow), true, None).1,
            Some(OnboardSlotAction::FollowActive)
        );
        assert_eq!(
            render(Some(activate), true, None).1,
            Some(OnboardSlotAction::Activate(5))
        );
        let (busy, _) = render(None, false, Some(5));
        assert!(locate(&busy, "Activando…").is_some());
        assert!(locate(&busy, "Activar perfil guardado").is_none());
        render(None, false, None);
        assert!(render(Some(activate), false, None).1.is_none());
    }

    #[test]
    fn profile_footer_keeps_slot_and_discard_visible_when_saving_is_unavailable() {
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            assert!((360.0..440.0).contains(&pos.y));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        for lang in Language::ALL {
            let ctx = egui::Context::default();
            let render = |events, editable| {
                let mut action = (false, false);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(540.0, 440.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::Panel::bottom("profile-footer-test")
                            .resizable(false)
                            .show(ui, |ui| {
                                action = settings_footer_controls(
                                    ui,
                                    lang,
                                    3,
                                    lang.text("Slot 3 · Work", "Ranura 3 · Trabajo"),
                                    &[
                                        lang.text("Control dial", "Dial de control"),
                                        lang.text("Win Lock shortcuts", "Atajos del bloqueo Win"),
                                    ],
                                    editable,
                                );
                            });
                    },
                );
                output.textures_delta.clear();
                (output, action)
            };
            render(Vec::new(), false);
            let (disabled, action) = render(Vec::new(), false);
            assert_eq!(action, (false, false));
            let save = lang.text("Save settings to slot 3", "Guardar ajustes en ranura 3");
            let discard = lang.text("Discard settings", "Descartar ajustes");
            let labels: Vec<_> = disabled
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            assert!(labels.contains(&lang.text("Slot 3 · Work", "Ranura 3 · Trabajo")));
            assert!(labels.contains(&lang.text(
                "Control dial · Win Lock shortcuts",
                "Dial de control · Atajos del bloqueo Win"
            )));
            let (_, action) = render(click(&disabled, save), false);
            assert_eq!(action, (false, false));
            let (disabled, _) = render(Vec::new(), false);
            let (_, action) = render(click(&disabled, discard), false);
            assert_eq!(action, (false, true));
            let (enabled, _) = render(Vec::new(), true);
            let (_, action) = render(click(&enabled, save), true);
            assert_eq!(action, (true, false));
        }
    }
}

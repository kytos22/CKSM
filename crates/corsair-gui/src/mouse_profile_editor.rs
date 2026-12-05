use crate::{
    home::mouse_profile_label,
    language::Language,
    performance_ui::settings_card,
    peripheral_editor::{dpi_choices, dpi_presets, dpi_with_current, lift_off_label},
    peripherals::{
        ButtonLayer, MacroChord, MouseEdit, MouseLiftOff, MouseOnboardSettings, MouseOnboardValues,
        MouseProfiles, MouseSensorValue, MouseSettings, position_label,
    },
    settings_search::SettingsAnchor,
};
use eframe::egui;
use std::collections::BTreeMap;

mod button_editor;
mod merge_review;
use button_editor::ButtonEditor;
use merge_review::MergeReview;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MouseSection {
    #[default]
    Sensitivity,
    Polling,
    Tracking,
    Power,
    Buttons,
}

impl MouseSection {
    pub(super) const PERFORMANCE: [Self; 4] = [
        Self::Sensitivity,
        Self::Polling,
        Self::Tracking,
        Self::Power,
    ];

    pub(super) fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Sensitivity => lang.text("Sensitivity", "Sensibilidad"),
            Self::Polling => lang.text("Polling rate", "Frecuencia de sondeo"),
            Self::Tracking => lang.text("Tracking and scroll wheel", "Trayectoria y rueda"),
            Self::Power => lang.text("Power and sleep", "Energía y reposo"),
            Self::Buttons => lang.text("Button assignments", "Asignaciones de botones"),
        }
    }

    pub(super) fn available(self, settings: &MouseSettings) -> bool {
        if let Some(profile) = &settings.onboard_profile {
            let values = &profile.values;
            match self {
                Self::Sensitivity | Self::Polling => true,
                Self::Tracking => {
                    values.angle_snapping.is_some() || values.bunny_hopping_ms.is_some()
                }
                Self::Power => values.power_save_s.is_some() || values.power_off_s.is_some(),
                Self::Buttons => values.buttons.is_some(),
            }
        } else {
            match self {
                Self::Sensitivity => settings.sensor.is_some(),
                Self::Polling => settings.report_rate.is_some(),
                Self::Tracking => {
                    settings.angle_snapping.is_some() || settings.bunny_hopping.is_some()
                }
                Self::Power | Self::Buttons => false,
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ProfileDrafts {
    by_sector: BTreeMap<u16, ProfileDraft>,
    review_slot: Option<u16>,
    merge_review: Option<MergeReview>,
    button_editor: ButtonEditor,
}

struct ProfileDraft {
    expected: MouseOnboardSettings,
    values: MouseOnboardValues,
}

impl ProfileDraft {
    fn changed(&self, section: MouseSection) -> bool {
        let before = &self.expected.values;
        let after = &self.values;
        match section {
            MouseSection::Sensitivity => {
                before.stages != after.stages
                    || before.default_stage != after.default_stage
                    || before.shift_stage != after.shift_stage
            }
            MouseSection::Polling => {
                before.wireless_hz != after.wireless_hz || before.wired_hz != after.wired_hz
            }
            MouseSection::Tracking => {
                before.angle_snapping != after.angle_snapping
                    || before.bunny_hopping_ms != after.bunny_hopping_ms
            }
            MouseSection::Power => {
                before.power_save_s != after.power_save_s || before.power_off_s != after.power_off_s
            }
            MouseSection::Buttons => before.buttons != after.buttons,
        }
    }
}

impl ProfileDrafts {
    pub(super) fn pending_count(&self) -> usize {
        self.by_sector.len()
    }

    pub(super) fn has_draft(&self, sector: u16) -> bool {
        self.by_sector.contains_key(&sector)
    }

    pub(super) fn pending(&self, profile: &MouseOnboardSettings) -> bool {
        self.by_sector
            .get(&profile.sector)
            .is_some_and(|draft| draft.values != profile.values)
    }

    pub(super) fn section_has_draft(
        &self,
        profile: &MouseOnboardSettings,
        section: MouseSection,
    ) -> bool {
        self.by_sector
            .get(&profile.sector)
            .is_some_and(|draft| draft.values != profile.values && draft.changed(section))
    }

    pub(super) fn slots_with_drafts(&self, buttons: bool) -> Vec<u16> {
        self.by_sector
            .iter()
            .filter_map(|(&slot, draft)| {
                let pending = if buttons {
                    draft.changed(MouseSection::Buttons)
                } else {
                    draft.expected.values.name != draft.values.name
                        || MouseSection::PERFORMANCE
                            .into_iter()
                            .any(|section| draft.changed(section))
                };
                pending.then_some(slot)
            })
            .collect()
    }

    pub(super) fn has_name_draft(&self, slot: u16) -> bool {
        self.by_sector
            .get(&slot)
            .is_some_and(|draft| draft.expected.values.name != draft.values.name)
    }

    pub(super) fn performance_drafts(&self, slot: u16) -> impl Iterator<Item = MouseSection> {
        MouseSection::PERFORMANCE
            .into_iter()
            .filter(move |&section| {
                self.by_sector
                    .get(&slot)
                    .is_some_and(|draft| draft.changed(section))
            })
    }

    pub(super) fn reconcile(&mut self, profile: &MouseOnboardSettings) {
        if self
            .by_sector
            .get(&profile.sector)
            .is_some_and(|draft| draft.values == profile.values)
        {
            self.write_confirmed(profile.sector);
        }
    }

    pub(super) fn write_confirmed(&mut self, slot: u16) {
        self.by_sector.remove(&slot);
        if self.review_slot == Some(slot) {
            self.review_slot = None;
            self.merge_review = None;
        }
    }

    pub(super) fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseOnboardSettings,
        editable: bool,
        saving: bool,
    ) -> Option<MouseEdit> {
        self.review_actions(ui, lang, profile, editable, true, saving)
    }

    pub(super) fn unavailable_actions(&mut self, ui: &mut egui::Ui, lang: Language, sector: u16) {
        let Some(profile) = self
            .by_sector
            .get(&sector)
            .map(|draft| draft.expected.clone())
        else {
            return;
        };
        ui.weak(lang.text(
            "Read the profile on the mouse to save. You can review or discard this draft now.",
            "Lee el perfil del ratón para guardar. Puedes revisar o descartar este borrador ahora.",
        ));
        self.review_actions(ui, lang, &profile, false, false, false);
    }

    fn review_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseOnboardSettings,
        editable: bool,
        fresh_reading: bool,
        saving: bool,
    ) -> Option<MouseEdit> {
        let draft = self.by_sector.get(&profile.sector)?;
        let stale = !draft.expected.same_revision(profile);
        let name_valid = draft.values.name == profile.values.name
            || draft
                .values
                .name
                .as_deref()
                .is_some_and(MouseOnboardValues::valid_name);
        let can_click = preserves_left_click(&profile.values, &draft.values);
        let validation = (!stale && name_valid && can_click)
            .then(|| profile.validate_draft(&draft.values).err())
            .flatten();
        let can_save = fresh_reading
            && editable
            && !saving
            && !stale
            && name_valid
            && can_click
            && validation.is_none();
        if self.review_slot != Some(profile.sector) {
            self.review_slot = None;
            self.merge_review = None;
        }
        let (save, discard) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(profile_title(profile, lang));
                if saving {
                    ui.spinner();
                    ui.weak(lang.text("Applying settings…", "Aplicando ajustes…"));
                } else if stale {
                    ui.weak(lang.text("Profile changed on mouse", "El perfil cambió en el ratón"));
                }
                let save = ui
                    .add_enabled(
                        can_save,
                        egui::Button::new(lang.text("Save to mouse", "Guardar en el ratón"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if ui
                    .button(lang.text("Review changes…", "Revisar cambios…"))
                    .clicked()
                {
                    self.review_slot = Some(profile.sector);
                }
                let discard = ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(lang.text("Discard", "Descartar")),
                    )
                    .clicked();
                if !stale && !name_valid {
                    ui.weak(lang.text(
                        "Review the profile name in Performance.",
                        "Revisa el nombre del perfil en Rendimiento.",
                    ));
                }
                if !stale && !can_click {
                    ui.weak(lang.text(
                        "Assign a primary left click in Buttons.",
                        "Asigna un clic izquierdo en la capa principal de Botones.",
                    ));
                }
                if let Some(error) = &validation {
                    ui.weak(lang.text(
                        "A draft value is unavailable in this profile.",
                        "Un valor del borrador no está disponible en este perfil.",
                    ))
                    .on_hover_text(error);
                }
                (save, discard)
            })
            .inner;
        if discard {
            self.by_sector.remove(&profile.sector);
            self.review_slot = None;
            self.merge_review = None;
            ui.ctx().request_repaint();
            return None;
        }
        let mut save = save;
        let mut updated_draft = None;
        if self.review_slot == Some(profile.sector) {
            let review = egui::Modal::new(egui::Id::unique(("mouse-profile-review", profile.sector)))
                .show(ui.ctx(), |ui| {
                    ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(280.0, 480.0));
                    ui.heading(lang.text("Review profile changes", "Revisar cambios del perfil"));
                    ui.label(profile_title(profile, lang));
                    if stale && draft.expected.same_profile(profile) {
                        let (updated, back) = self.merge_review
                            .get_or_insert_with(|| MergeReview::new(profile))
                            .show(ui, lang, profile, &draft.expected.values, &draft.values, editable && !saving);
                        updated_draft = updated;
                        return (false, back || updated_draft.is_some());
                    }
                    let problem = if stale {
                        Some(lang.text(
                            "The profile changed on the mouse. Discard the draft to edit the latest version.",
                            "El perfil cambió en el ratón. Descarta el borrador para editar la versión actual.",
                        ))
                    } else if !name_valid {
                        Some(lang.text(
                            "Review the profile name in Performance.",
                            "Revisa el nombre del perfil en Rendimiento.",
                        ))
                    } else if !can_click {
                        Some(lang.text(
                            "Assign a primary left click in Buttons.",
                            "Asigna un clic izquierdo en la capa principal de Botones.",
                        ))
                    } else if validation.is_some() {
                        Some(lang.text(
                            "Review the draft values before saving this profile.",
                            "Revisa los valores del borrador antes de guardar el perfil.",
                        ))
                    } else {
                        None
                    };
                    if let Some(problem) = problem {
                        ui.colored_label(ui.visuals().warn_fg_color, problem);
                    }
                    ui.add_space(8.0);
                    let reserved_height = if problem.is_some() { 220.0 } else { 168.0 };
                    let list_height = (ui.ctx().content_rect().height() - reserved_height).max(100.0);
                    egui::ScrollArea::vertical()
                        .max_height(list_height)
                        .show(ui, |ui| {
                            let baseline = if stale { &draft.expected.values } else { &profile.values };
                            let baseline_label = if stale || !fresh_reading {
                                lang.text("Original value", "Valor original")
                            } else {
                                lang.text("Saved", "Guardado")
                            };
                            for change in profile_changes(baseline, &draft.values, lang) {
                                ui.strong(change.setting);
                                ui.columns(2, |columns| {
                                    columns[0].weak(baseline_label);
                                    columns[0].label(change.saved);
                                    columns[1].weak(lang.text("Draft", "Borrador"));
                                    columns[1].strong(change.draft);
                                });
                                ui.separator();
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let back = ui.button(lang.text("Back to editing", "Volver a editar")).clicked();
                        let save = ui
                            .add_enabled(
                                can_save,
                                egui::Button::new(format!(
                                    "{} {}",
                                    lang.text("Save to slot", "Guardar en ranura"),
                                    profile.sector
                                ))
                                .fill(ui.visuals().selection.bg_fill),
                            )
                            .clicked();
                        (save, back)
                    })
                    .inner
                });
            let (confirmed, back) = review.inner;
            save |= confirmed;
            if save || back || review.should_close() {
                self.review_slot = None;
                self.merge_review = None;
            }
        }
        if let Some(values) = updated_draft {
            if values == profile.values {
                self.by_sector.remove(&profile.sector);
            } else {
                self.by_sector.insert(
                    profile.sector,
                    ProfileDraft {
                        expected: profile.clone(),
                        values,
                    },
                );
            }
            ui.ctx().request_repaint();
            return None;
        }
        save.then(|| MouseEdit::Onboard {
            expected: Box::new(profile.clone()),
            target: draft.values.clone(),
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseOnboardSettings,
        editable: bool,
        section: MouseSection,
        anchor: &mut Option<SettingsAnchor>,
    ) {
        let sector = profile.sector;
        self.reconcile(profile);
        let pending = self.by_sector.get(&sector);
        let stale = pending.is_some_and(|draft| !draft.expected.same_revision(profile));
        let before = pending.map_or(&profile.values, |draft| &draft.values);
        let mut values = before.clone();
        settings_card(ui, |ui| {
            ui.heading(profile_title(profile, lang));
            if section != MouseSection::Buttons
                && let Some(name) = &mut values.name
            {
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label(lang.text("Profile name", "Nombre del perfil"));
                    SettingsAnchor::MouseProfileName.scroll_to(anchor, label.clone());
                    ui.add_enabled(
                        editable && !stale,
                        egui::TextEdit::singleline(name)
                            .desired_width(238.0)
                            .hint_text(lang.text("Unnamed", "Sin nombre")),
                    )
                    .labelled_by(label.id);
                });
                if profile.values.name.as_ref() != Some(name)
                    && !MouseOnboardValues::valid_name(name)
                {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        lang.text(
                            "Use up to 23 characters. Some symbols count as two.",
                            "Usa hasta 23 caracteres. Algunos símbolos cuentan como dos.",
                        ),
                    );
                }
            }
            if stale {
                ui.label(lang.text(
                    "This profile changed on the mouse. Open Review changes to compare the values.",
                    "El perfil cambió en el ratón. Abre Revisar cambios para comparar los valores.",
                ));
            }
        });
        ui.add_space(12.0);
        let editable = editable && !stale;
        ui.add_enabled_ui(
            editable || section == MouseSection::Buttons,
            |ui| match section {
                MouseSection::Sensitivity => stages_card(ui, lang, profile, &mut values, anchor),
                MouseSection::Polling => polling_card(ui, lang, profile, &mut values),
                MouseSection::Tracking => advanced_card(ui, lang, &mut values),
                MouseSection::Power => power_card(ui, lang, &mut values),
                MouseSection::Buttons => {
                    self.button_editor
                        .show(ui, lang, profile, &mut values, editable)
                }
            },
        );
        let changed = &values != before;
        if values == profile.values {
            self.by_sector.remove(&sector);
        } else if changed {
            self.by_sector.insert(
                sector,
                ProfileDraft {
                    expected: profile.clone(),
                    values,
                },
            );
        }
        if changed {
            ui.ctx().request_repaint();
        }
    }
}

struct ProfileChange {
    setting: String,
    saved: String,
    draft: String,
}

fn profile_changes(
    saved: &MouseOnboardValues,
    draft: &MouseOnboardValues,
    lang: Language,
) -> Vec<ProfileChange> {
    let mut changes = Vec::new();
    let mut record = |setting, saved, draft| {
        if saved != draft {
            changes.push(ProfileChange {
                setting,
                saved,
                draft,
            });
        }
    };
    let name = |value: &MouseOnboardValues| {
        value
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(lang.text("Unnamed", "Sin nombre"))
            .to_owned()
    };
    record(
        lang.text("Profile name", "Nombre del perfil").into(),
        name(saved),
        name(draft),
    );

    for (index, (&old, &new)) in saved.stages.iter().zip(&draft.stages).enumerate() {
        record(
            stage_name(lang, index as u8),
            describe_stage(lang, old),
            describe_stage(lang, new),
        );
    }
    record(
        lang.text("Default DPI stage", "Nivel de DPI inicial")
            .into(),
        stage_name(lang, saved.default_stage),
        stage_name(lang, draft.default_stage),
    );
    record(
        lang.text("DPI Shift stage", "Nivel alternativo de DPI Shift")
            .into(),
        stage_name(lang, saved.shift_stage),
        stage_name(lang, draft.shift_stage),
    );
    for (label, old, new) in [
        ("LIGHTSPEED", saved.wireless_hz, draft.wireless_hz),
        (
            lang.text("USB cable", "Cable USB"),
            saved.wired_hz,
            draft.wired_hz,
        ),
    ] {
        record(label.into(), format!("{old} Hz"), format!("{new} Hz"));
    }
    let status = |value: Option<bool>| match value {
        Some(true) => lang.text("On", "Activado"),
        Some(false) => lang.text("Off", "Desactivado"),
        None => lang.text("Unavailable", "No disponible"),
    };
    record(
        lang.text("Angle snapping", "Rectificación de trayectoria")
            .into(),
        status(saved.angle_snapping).into(),
        status(draft.angle_snapping).into(),
    );
    let bunny_hopping = |delay| match delay {
        Some(0) => status(Some(false)).into(),
        Some(delay) => format!("{delay} ms"),
        None => status(None).into(),
    };
    record(
        "Bunny Hopping".into(),
        bunny_hopping(saved.bunny_hopping_ms),
        bunny_hopping(draft.bunny_hopping_ms),
    );
    let seconds = |value: Option<u16>| {
        value.map_or_else(|| status(None).into(), |value| format!("{value} s"))
    };
    for (label, old, new) in [
        (
            lang.text("Power saving after", "Ahorro de energía tras"),
            saved.power_save_s,
            draft.power_save_s,
        ),
        (
            lang.text("Power off after", "Apagado tras"),
            saved.power_off_s,
            draft.power_off_s,
        ),
    ] {
        record(label.into(), seconds(old), seconds(new));
    }
    if let Some((before, after)) = saved.buttons.as_ref().zip(draft.buttons.as_ref()) {
        let layers = [
            (
                ButtonLayer::Primary,
                lang.text("Primary layer", "Capa principal"),
            ),
            (ButtonLayer::GShift, "G-Shift"),
        ];
        for (layer, label) in layers {
            for (index, (&old, &new)) in before
                .bindings(layer)
                .iter()
                .zip(after.bindings(layer))
                .enumerate()
            {
                let steps = after.draft_macro(layer, index);
                if (old != new || steps.is_some())
                    && let Some(button) = position_label(index, lang)
                {
                    record(
                        format!("{button} · {label}"),
                        old.label(lang),
                        steps.map_or_else(|| new.label(lang), |steps| describe_macro(steps, lang)),
                    );
                }
            }
        }
    }
    changes
}

fn describe_macro(steps: &[MacroChord], lang: Language) -> String {
    let mut rows = vec![lang.text("Macro draft", "Borrador de macro").to_owned()];
    rows.extend(steps.iter().map(|step| {
        let label = step.label(lang);
        if step.delay_ms == 0 {
            label
        } else {
            format!("{} ms · {label}", step.delay_ms)
        }
    }));
    rows.join("\n")
}

fn describe_stage(lang: Language, stage: Option<MouseSensorValue>) -> String {
    let Some(stage) = stage else {
        return lang.text("Empty stage", "Nivel vacío").into();
    };
    let mut value = format!("X {} DPI", stage.x);
    if let Some(y) = stage.y {
        value.push_str(&format!(" · Y {y} DPI"));
    }
    if let Some(level) = stage.lift_off {
        value.push_str(&format!(
            " · {} {}",
            lang.text("Lift-off", "Despegue"),
            lift_off_label(level, lang)
        ));
    }
    value
}

fn profile_title(profile: &MouseOnboardSettings, lang: Language) -> String {
    let slot = format!(
        "{} {}",
        lang.text("Onboard profile", "Perfil integrado"),
        profile.sector
    );
    match profile
        .values
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
    {
        Some(name) => format!("{slot} · {name}"),
        None => slot,
    }
}

fn preserves_left_click(stored: &MouseOnboardValues, draft: &MouseOnboardValues) -> bool {
    stored
        .buttons
        .as_ref()
        .zip(draft.buttons.as_ref())
        .is_none_or(|(stored, draft)| stored.preserves_primary_left_click(draft))
}

fn stages_card(
    ui: &mut egui::Ui,
    lang: Language,
    profile: &MouseOnboardSettings,
    values: &mut MouseOnboardValues,
    anchor: &mut Option<SettingsAnchor>,
) {
    settings_card(ui, |ui| {
        SettingsAnchor::MouseDpiStages.scroll_to(
            anchor,
            ui.heading(lang.text("DPI stages", "Niveles de DPI")),
        );
        ui.weak(lang.text(
            "The default is used when the profile loads. DPI Shift uses the alternate stage.",
            "El nivel inicial se usa al cargar el perfil. DPI Shift usa el nivel alternativo.",
        ));
        let x = dpi_choices(&profile.x_ranges);
        let y = dpi_choices(&profile.y_ranges);
        let presets: Vec<_> = dpi_presets(&x, Some(&y)).collect();
        let count = values
            .stages
            .iter()
            .take_while(|stage| stage.is_some())
            .count();
        let regular_layout = values.stages.iter().skip(count).all(Option::is_none);
        let current_stages = values.stages;
        let mut change = None;
        egui::Grid::new("onboard-dpi-stages")
            .num_columns(7)
            .spacing([12.0, 7.0])
            .striped(true)
            .show(ui, |ui| {
                ui.strong(lang.text("Stage", "Nivel"));
                let x_label = ui.strong("DPI X");
                let y_label = ui.strong("DPI Y");
                let lift_off_label_id = ui.strong(lang.text("Lift-off", "Despegue")).id;
                let default_label = ui.strong(lang.text("Default", "Inicial"));
                let shift_label = ui.strong(lang.text("DPI Shift", "Alternativo"));
                ui.label("");
                ui.end_row();
                for (index, stage) in values.stages.iter_mut().enumerate() {
                    if let Some(stage) = stage {
                        let label = ui.strong((index + 1).to_string());
                        dpi_field(ui, &mut stage.x, &x)
                            .labelled_by(x_label.id)
                            .labelled_by(label.id);
                        if let Some(axis) = &mut stage.y {
                            dpi_field(ui, axis, &y)
                                .labelled_by(y_label.id)
                                .labelled_by(label.id);
                        } else {
                            ui.weak("—");
                        }
                        if let Some(level) = &mut stage.lift_off {
                            egui::ComboBox::from_id_salt(("lod", index))
                                .selected_text(lift_off_label(*level, lang))
                                .show_ui(ui, |ui| {
                                    for level_option in [
                                        MouseLiftOff::Low,
                                        MouseLiftOff::Medium,
                                        MouseLiftOff::High,
                                    ] {
                                        ui.selectable_value(
                                            level,
                                            level_option,
                                            lift_off_label(level_option, lang),
                                        );
                                    }
                                })
                                .response
                                .labelled_by(lift_off_label_id)
                                .labelled_by(label.id);
                        } else {
                            ui.weak("—");
                        }
                        ui.radio_value(&mut values.default_stage, index as u8, "")
                            .labelled_by(default_label.id)
                            .labelled_by(label.id);
                        ui.radio_value(&mut values.shift_stage, index as u8, "")
                            .labelled_by(shift_label.id)
                            .labelled_by(label.id);
                        ui.menu_button(lang.text("Manage", "Gestionar"), |ui| {
                            if stage.y.is_some() && !presets.is_empty() {
                                ui.strong(
                                    lang.text("Set DPI on both axes", "Ajustar DPI en ambos ejes"),
                                );
                                for &dpi in &presets {
                                    let selected = stage.x == dpi && stage.y == Some(dpi);
                                    if ui
                                        .selectable_label(selected, format!("{dpi} DPI"))
                                        .clicked()
                                    {
                                        stage.x = dpi;
                                        stage.y = Some(dpi);
                                        ui.close();
                                    }
                                }
                                ui.separator();
                            }
                            for (enabled, action, edit) in [
                                (
                                    index > 0,
                                    lang.text("Move up", "Subir"),
                                    StageChange::Move(index, index.saturating_sub(1)),
                                ),
                                (
                                    index + 1 < count,
                                    lang.text("Move down", "Bajar"),
                                    StageChange::Move(index, index + 1),
                                ),
                                (
                                    true,
                                    lang.text("Remove stage", "Quitar nivel"),
                                    StageChange::Remove(index),
                                ),
                            ] {
                                let enabled = enabled && regular_layout && count > 1;
                                let valid = enabled
                                    && edit.can_apply(
                                        current_stages,
                                        &profile.values.stages,
                                        count,
                                        &x,
                                        &y,
                                    );
                                let button = ui.add_enabled(valid, egui::Button::new(action));
                                if button.clicked() {
                                    change = Some(edit);
                                    ui.close();
                                }
                                if enabled && !valid {
                                    button.on_disabled_hover_text(lang.text(
                                        "Set supported DPI values on the affected stages first.",
                                        "Ajusta primero los valores DPI de los niveles afectados.",
                                    ));
                                }
                            }
                        })
                        .response
                        .labelled_by(label.id);
                        ui.end_row();
                    }
                }
            });
        if let Some(change) = change {
            change.apply(values, count);
            return;
        }
        let new_stage = values.stages[..count]
            .last()
            .copied()
            .flatten()
            .and_then(|stage| {
                Some(MouseSensorValue {
                    x: closest_dpi(&x, stage.x)?,
                    y: Some(closest_dpi(&y, stage.y.unwrap_or(stage.x))?),
                    lift_off: stage.lift_off,
                })
            });
        if ui
            .add_enabled(
                regular_layout && count < values.stages.len() && new_stage.is_some(),
                egui::Button::new(lang.text("Add stage", "Añadir nivel")),
            )
            .clicked()
        {
            values.stages[count] = new_stage;
        }
    });
}

fn closest_dpi(choices: &[u16], value: u16) -> Option<u16> {
    choices
        .iter()
        .copied()
        .min_by_key(|point| point.abs_diff(value))
}

#[derive(Clone, Copy)]
enum StageChange {
    Move(usize, usize),
    Remove(usize),
}

impl StageChange {
    fn apply_to_stages(self, stages: &mut [Option<MouseSensorValue>; 5], count: usize) {
        match self {
            Self::Move(source, target) => stages.swap(source, target),
            Self::Remove(index) => {
                stages.copy_within(index + 1..count, index);
                stages[count - 1] = None;
            }
        }
    }

    fn can_apply(
        self,
        mut stages: [Option<MouseSensorValue>; 5],
        saved: &[Option<MouseSensorValue>; 5],
        count: usize,
        x: &[u16],
        y: &[u16],
    ) -> bool {
        self.apply_to_stages(&mut stages, count);
        stages.into_iter().zip(saved).all(|(stage, old)| {
            stage == *old
                || stage.is_none_or(|stage| {
                    stage.lift_off.is_some()
                        && (old.is_some_and(|old| old.x == stage.x)
                            || x.binary_search(&stage.x).is_ok())
                        && stage.y.is_some_and(|value| {
                            old.and_then(|old| old.y) == Some(value)
                                || y.binary_search(&value).is_ok()
                        })
                })
        })
    }

    fn apply(self, values: &mut MouseOnboardValues, count: usize) {
        self.apply_to_stages(&mut values.stages, count);
        for choice in [&mut values.default_stage, &mut values.shift_stage] {
            let stage = usize::from(*choice);
            *choice = match self {
                Self::Move(source, target) if stage == source => target,
                Self::Move(source, target) if stage == target => source,
                Self::Remove(index) if stage > index => stage - 1,
                Self::Remove(index) if stage == index => index.min(count - 2),
                _ => stage,
            } as u8;
        }
    }
}

fn dpi_field(ui: &mut egui::Ui, value: &mut u16, choices: &[u16]) -> egui::Response {
    let (allowed, mut index) = dpi_with_current(choices, *value);
    let response = ui.add_enabled(
        !choices.is_empty(),
        egui::DragValue::new(&mut index)
            .range(0..=allowed.len() - 1)
            .update_while_editing(false)
            .custom_formatter(|i, _| allowed[i as usize].to_string())
            .custom_parser(|text| {
                allowed
                    .binary_search(&text.trim().parse::<u16>().ok()?)
                    .ok()
                    .map(|i| i as f64)
            }),
    );
    if response.changed() {
        *value = allowed[index];
    }
    response
}

pub(super) fn active_dpi(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    profile: &MouseOnboardSettings,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) -> Option<MouseEdit> {
    let active_slot = settings
        .profile_recovery
        .as_ref()
        .map(|reading| reading.active_sector());
    let editing_inactive = active_slot.is_some_and(|slot| slot != profile.sector);
    let active = settings.active_dpi_stage.filter(|_| !editing_inactive);
    let mut target = None;
    settings_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            SettingsAnchor::MouseActiveDpi.scroll_to(
                anchor,
                ui.strong(lang.text("Sensitivity in use", "Sensibilidad en uso")),
            );
            if let Some(slot) = active_slot {
                ui.weak(match (MouseProfiles::is_user_slot(slot), lang) {
                    (true, Language::English) => format!("Active slot {slot}"),
                    (true, Language::Spanish) => format!("Ranura activa {slot}"),
                    (false, _) => mouse_profile_label(lang, slot, None),
                });
            }
            if let Some(index) = active {
                ui.label(stage_name(lang, index));
            }
            if let Some(sensor) = &settings.sensor {
                ui.label(dpi_label(sensor.value));
            }
            if let Some(rate) = &settings.report_rate {
                ui.weak(format!("{} Hz", rate.hz));
            }
            if let Some(active) = active {
                ui.add_enabled_ui(editable, |ui| {
                    ui.menu_button(lang.text("Use saved stage", "Usar nivel guardado"), |ui| {
                        for (index, stage) in profile.values.stages.iter().enumerate() {
                            if let Some(stage) = stage {
                                let index = index as u8;
                                let label =
                                    format!("{} · {}", stage_name(lang, index), dpi_label(*stage));
                                if ui.selectable_label(index == active, label).clicked() {
                                    if index != active {
                                        target = Some((active, index));
                                    }
                                    ui.close();
                                }
                            }
                        }
                    })
                    .response
                    .on_hover_text(lang.text(
                        "Switches the DPI immediately using a stage already saved to this profile.",
                        "Cambia el DPI al momento con un nivel ya guardado en este perfil.",
                    ));
                });
            }
        });
        if editing_inactive {
            ui.weak(if active_slot.is_some_and(MouseProfiles::is_user_slot) {
                lang.text(
                    "Follow the active profile to switch between its saved stages.",
                    "Sigue el perfil activo para cambiar entre sus niveles guardados.",
                )
            } else {
                lang.text(
                    "Switching DPI stages here requires an active user profile.",
                    "Para cambiar aquí de nivel de DPI hace falta un perfil de usuario activo.",
                )
            });
        } else if active.is_none() {
            ui.weak(lang.text(
                "The mouse did not confirm the stage in use.",
                "El ratón no confirmó el nivel en uso.",
            ));
        }
    });
    target.map(|(expected_stage, target_stage)| MouseEdit::DpiStage {
        expected: Box::new(profile.clone()),
        expected_stage,
        target_stage,
    })
}

fn stage_name(lang: Language, index: u8) -> String {
    format!("{} {}", lang.text("Stage", "Nivel"), u16::from(index) + 1)
}

fn dpi_label(value: MouseSensorValue) -> String {
    match value.y {
        Some(y) if y != value.x => format!("{} × {y} DPI", value.x),
        _ => format!("{} DPI", value.x),
    }
}

fn polling_card(
    ui: &mut egui::Ui,
    lang: Language,
    profile: &MouseOnboardSettings,
    values: &mut MouseOnboardValues,
) {
    settings_card(ui, |ui| {
        ui.heading(lang.text("Polling rate", "Frecuencia de sondeo"));
        egui::Grid::new("onboard-polling").show(ui, |ui| {
            for (label, value, supported) in [
                (
                    "LIGHTSPEED",
                    &mut values.wireless_hz,
                    profile.wireless_rates.as_slice(),
                ),
                (
                    lang.text("USB cable", "Cable USB"),
                    &mut values.wired_hz,
                    profile.wired_rates.as_slice(),
                ),
            ] {
                let label = ui.label(label);
                ui.add_enabled_ui(!supported.is_empty(), |ui| {
                    egui::ComboBox::from_id_salt(label.id)
                        .selected_text(format!("{value} Hz"))
                        .show_ui(ui, |ui| {
                            for &option in supported {
                                ui.selectable_value(value, option, format!("{option} Hz"));
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                ui.end_row();
            }
        });
    });
}

fn power_card(ui: &mut egui::Ui, lang: Language, values: &mut MouseOnboardValues) {
    settings_card(ui, |ui| {
        ui.heading(lang.text("Power and sleep", "Energía y reposo"));
        ui.weak(lang.text(
            "Timers measure how long the mouse has been idle.",
            "Los tiempos se cuentan desde el último uso del ratón.",
        ));
        egui::Grid::new("onboard-power").show(ui, |ui| {
            for (label, seconds) in [
                (
                    lang.text("Power saving after", "Ahorro de energía tras"),
                    &mut values.power_save_s,
                ),
                (
                    lang.text("Power off after", "Apagado tras"),
                    &mut values.power_off_s,
                ),
            ] {
                let Some(seconds) = seconds else {
                    continue;
                };
                let label = ui.label(label);
                ui.add(
                    egui::DragValue::new(seconds)
                        .range(1..=0xfffe)
                        .clamp_existing_to_range(false)
                        .suffix(" s"),
                )
                .labelled_by(label.id);
                ui.end_row();
            }
        });
    });
}

fn advanced_card(ui: &mut egui::Ui, lang: Language, values: &mut MouseOnboardValues) {
    settings_card(ui, |ui| {
        ui.heading(MouseSection::Tracking.label(lang));
        if let Some(value) = &mut values.angle_snapping {
            ui.checkbox(
                value,
                lang.text("Angle snapping", "Rectificación de trayectoria"),
            );
        }
        if let Some(value) = &mut values.bunny_hopping_ms {
            ui.horizontal_wrapped(|ui| {
                let mut enabled = *value != 0;
                let toggle = ui.checkbox(&mut enabled, "Bunny Hopping");
                if toggle.changed() {
                    *value = if enabled { 100 } else { 0 };
                }
                if enabled {
                    ui.add(
                        egui::Slider::new(value, 100..=1000)
                            .step_by(10.0)
                            .suffix(" ms"),
                    )
                    .labelled_by(toggle.id);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_lists_each_changed_section_and_its_name_separately() {
        let expected = crate::peripherals::onboard_test_profile();
        let slot = expected.sector;
        let mut values = expected.values.clone();
        values.name = Some("Quiet work".into());
        values.wired_hz = 500;
        values.power_save_s = Some(30);
        let drafts = ProfileDrafts {
            by_sector: BTreeMap::from([(slot, ProfileDraft { expected, values })]),
            ..Default::default()
        };
        assert!(drafts.has_name_draft(slot));
        assert!(
            drafts
                .performance_drafts(slot)
                .eq([MouseSection::Polling, MouseSection::Power])
        );
        assert!(drafts.performance_drafts(slot + 1).next().is_none());
    }

    #[test]
    fn a_quick_dpi_value_edits_only_the_chosen_onboard_stage() {
        let profile = crate::peripherals::onboard_test_profile();
        let mut values = profile.values.clone();
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut render = |pos: Option<egui::Pos2>| {
            let events = pos.map_or_else(Vec::new, |pos| {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| stages_card(ui, Language::Spanish, &profile, &mut values, &mut None),
            );
            output.textures_delta.clear();
            (output, values.clone())
        };
        let locate = |output: &egui::FullOutput, label| {
            output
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
        let (initial, _) = render(None);
        render(Some(locate(&initial, "Gestionar")));
        let (menu, unchanged) = render(None);
        assert_eq!(unchanged, profile.values);
        let (_, updated) = render(Some(locate(&menu, "1600 DPI")));
        let mut expected = profile.values.clone();
        let stage = expected.stages[0].as_mut().unwrap();
        stage.x = 1600;
        stage.y = Some(1600);
        assert_eq!(updated, expected);
        assert!(profile.validate_draft(&updated).is_ok());
    }

    #[test]
    fn resolving_a_changed_profile_updates_the_local_draft_before_a_separate_save() {
        let original = crate::peripherals::onboard_test_profile();
        let mut latest_values = original.values.clone();
        latest_values.wired_hz = 500;
        latest_values.power_save_s = Some(60);
        let latest = original.with_simulated_values(latest_values);
        let mut draft = original.values.clone();
        draft.power_save_s = Some(30);
        let mut drafts = ProfileDrafts {
            by_sector: BTreeMap::from([(
                original.sector,
                ProfileDraft {
                    expected: original.clone(),
                    values: draft,
                },
            )]),
            review_slot: Some(original.sector),
            ..Default::default()
        };
        let context = egui::Context::default();
        let render = |drafts: &mut ProfileDrafts, events, saving| {
            let mut edit = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 550.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| edit = drafts.actions(ui, Language::Spanish, &latest, true, saving),
            );
            output.textures_delta.clear();
            (output.shapes, edit)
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
        render(&mut drafts, vec![], false);
        let (initial, _) = render(&mut drafts, vec![], false);
        assert!(
            render(&mut drafts, click(&initial, "Actualizar borrador"), false)
                .1
                .is_none()
        );
        assert!(
            drafts.by_sector[&latest.sector]
                .expected
                .same_revision(&original)
        );
        let (unresolved, _) = render(&mut drafts, vec![], false);
        assert!(
            render(
                &mut drafts,
                click(&unresolved, "Conservar el borrador"),
                false
            )
            .1
            .is_none()
        );
        let (ready, _) = render(&mut drafts, vec![], false);
        assert!(
            render(&mut drafts, click(&ready, "Actualizar borrador"), false)
                .1
                .is_none()
        );
        let updated = &drafts.by_sector[&latest.sector];
        assert!(updated.expected.same_revision(&latest));
        assert_eq!(updated.values.power_save_s, Some(30));
        assert_eq!(updated.values.wired_hz, 500);

        let (closed, _) = render(&mut drafts, vec![], false);
        let save = render(&mut drafts, click(&closed, "Guardar en el ratón"), false).1;
        assert!(
            matches!(save, Some(MouseEdit::Onboard { expected, target }) if
            expected.same_revision(&latest) && target.power_save_s == Some(30) && target.wired_hz == 500)
        );

        let (applying, _) = render(&mut drafts, vec![], true);
        assert!(
            render(&mut drafts, click(&applying, "Descartar"), true)
                .1
                .is_none()
        );
        assert!(drafts.has_draft(latest.sector));

        let (idle, _) = render(&mut drafts, vec![], false);
        render(&mut drafts, click(&idle, "Descartar"), false);
        assert!(!drafts.has_draft(latest.sector));
    }

    #[test]
    fn moving_and_removing_stages_keeps_roles_on_the_same_values_where_possible() {
        let stage = |dpi| {
            Some(MouseSensorValue {
                x: dpi,
                y: Some(dpi),
                lift_off: Some(MouseLiftOff::Medium),
            })
        };
        let mut values = MouseOnboardValues {
            name: None,
            stages: [stage(800), stage(1200), stage(1600), stage(2400), None],
            default_stage: 1,
            shift_stage: 3,
            wireless_hz: 1000,
            wired_hz: 1000,
            angle_snapping: None,
            bunny_hopping_ms: None,
            power_save_s: None,
            power_off_s: None,
            buttons: None,
        };
        StageChange::Move(1, 2).apply(&mut values, 4);
        assert_eq!(
            values.stages,
            [stage(800), stage(1600), stage(1200), stage(2400), None]
        );
        assert_eq!((values.default_stage, values.shift_stage), (2, 3));
        StageChange::Remove(1).apply(&mut values, 4);
        assert_eq!(
            values.stages,
            [stage(800), stage(1200), stage(2400), None, None]
        );
        assert_eq!((values.default_stage, values.shift_stage), (1, 2));
        StageChange::Remove(2).apply(&mut values, 3);
        assert_eq!((values.default_stage, values.shift_stage), (1, 1));
    }

    #[test]
    fn reordering_does_not_move_unsupported_values_into_another_stage() {
        let stage = |dpi| {
            Some(MouseSensorValue {
                x: dpi,
                y: Some(dpi),
                lift_off: Some(MouseLiftOff::Low),
            })
        };
        let stages = [stage(811), stage(1200), stage(1600), None, None];
        let allowed = [800, 1200, 1600];
        assert!(!StageChange::Move(0, 1).can_apply(stages, &stages, 3, &allowed, &allowed));
        assert!(StageChange::Move(1, 2).can_apply(stages, &stages, 3, &allowed, &allowed));
        assert!(StageChange::Remove(0).can_apply(stages, &stages, 3, &allowed, &allowed));
    }
}

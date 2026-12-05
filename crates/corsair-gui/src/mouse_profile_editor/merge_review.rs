use super::{describe_macro, describe_stage, profile_changes, stage_name};
use crate::{
    draft_review::{Choice, Conflict, Merge, conflict_row},
    language::Language,
    peripherals::{ButtonLayer, MouseOnboardSettings, MouseOnboardValues, position_label},
};
use eframe::egui;

fn merge_profile(
    lang: Language,
    original: &MouseOnboardValues,
    saved: &MouseOnboardValues,
    draft: &MouseOnboardValues,
    choices: &[Option<Choice>],
) -> (MouseOnboardValues, Vec<Conflict>) {
    let mut merge = Merge::new(choices);
    let mut target = saved.clone();
    let unavailable = lang.text("Unavailable", "No disponible");
    let name = |value: &Option<String>| {
        value.as_deref().map_or_else(
            || unavailable.to_owned(),
            |name| {
                if name.is_empty() {
                    lang.text("Unnamed", "Sin nombre").into()
                } else {
                    name.into()
                }
            },
        )
    };
    target.name = merge.value(
        lang.text("Profile name", "Nombre del perfil"),
        (&original.name, &saved.name, &draft.name),
        name,
        saved.name.is_some(),
    );
    let original_dpi = (
        original.stages,
        original.default_stage,
        original.shift_stage,
    );
    let saved_dpi = (saved.stages, saved.default_stage, saved.shift_stage);
    let draft_dpi = (draft.stages, draft.default_stage, draft.shift_stage);
    (target.stages, target.default_stage, target.shift_stage) = merge.value(
        lang.text("DPI stages and roles", "Niveles de DPI y sus funciones"),
        (&original_dpi, &saved_dpi, &draft_dpi),
        |(stages, default, shift)| {
            let mut rows: Vec<_> = stages
                .iter()
                .enumerate()
                .filter_map(|(index, stage)| {
                    stage.map(|stage| {
                        format!(
                            "{} · {}",
                            stage_name(lang, index as u8),
                            describe_stage(lang, Some(stage)),
                        )
                    })
                })
                .collect();
            rows.push(format!(
                "{} · {}",
                lang.text("Default", "Inicial"),
                stage_name(lang, *default)
            ));
            rows.push(format!("DPI Shift · {}", stage_name(lang, *shift)));
            rows.join("\n")
        },
        true,
    );
    for (label, original, saved, draft, target) in [
        (
            "LIGHTSPEED",
            original.wireless_hz,
            saved.wireless_hz,
            draft.wireless_hz,
            &mut target.wireless_hz,
        ),
        (
            lang.text("USB cable", "Cable USB"),
            original.wired_hz,
            saved.wired_hz,
            draft.wired_hz,
            &mut target.wired_hz,
        ),
    ] {
        *target = merge.value(
            label,
            (&original, &saved, &draft),
            |hz| format!("{hz} Hz"),
            true,
        );
    }
    let on_off = |value: &Option<bool>| match value {
        Some(true) => lang.text("On", "Activado").into(),
        Some(false) => lang.text("Off", "Desactivado").into(),
        None => unavailable.into(),
    };
    target.angle_snapping = merge.value(
        lang.text("Angle snapping", "Rectificación de trayectoria"),
        (
            &original.angle_snapping,
            &saved.angle_snapping,
            &draft.angle_snapping,
        ),
        on_off,
        saved.angle_snapping.is_some(),
    );
    target.bunny_hopping_ms = merge.value(
        "Bunny Hopping",
        (
            &original.bunny_hopping_ms,
            &saved.bunny_hopping_ms,
            &draft.bunny_hopping_ms,
        ),
        |value| match value {
            Some(0) => on_off(&Some(false)),
            Some(ms) => format!("{ms} ms"),
            None => unavailable.into(),
        },
        saved.bunny_hopping_ms.is_some(),
    );
    for (label, original, saved, draft, target) in [
        (
            lang.text("Power saving after", "Ahorro de energía tras"),
            original.power_save_s,
            saved.power_save_s,
            draft.power_save_s,
            &mut target.power_save_s,
        ),
        (
            lang.text("Power off after", "Apagado tras"),
            original.power_off_s,
            saved.power_off_s,
            draft.power_off_s,
            &mut target.power_off_s,
        ),
    ] {
        *target = merge.value(
            label,
            (&original, &saved, &draft),
            |value| value.map_or_else(|| unavailable.into(), |seconds| format!("{seconds} s")),
            saved.is_some(),
        );
    }

    let layers = [ButtonLayer::Primary, ButtonLayer::GShift];
    if let (Some(original), Some(saved), Some(draft), Some(target)) = (
        &original.buttons,
        &saved.buttons,
        &draft.buttons,
        &mut target.buttons,
    ) && layers.into_iter().all(|layer| {
        original.bindings(layer).len() == saved.bindings(layer).len()
            && draft.bindings(layer).len() == saved.bindings(layer).len()
    }) {
        for layer in layers {
            let layer_name = match layer {
                ButtonLayer::Primary => lang.text("Primary layer", "Capa principal"),
                ButtonLayer::GShift => "G-Shift",
            };
            for (index, ((original_binding, saved_binding), draft_binding)) in original
                .bindings(layer)
                .iter()
                .zip(saved.bindings(layer))
                .zip(draft.bindings(layer))
                .enumerate()
            {
                let button = position_label(index, lang).unwrap_or(lang.text("Button", "Botón"));
                let original_row = (*original_binding, original.draft_macro(layer, index));
                let saved_row = (*saved_binding, saved.draft_macro(layer, index));
                let draft_row = (*draft_binding, draft.draft_macro(layer, index));
                let selected = merge.value(
                    format!("{button} · {layer_name}"),
                    (&original_row, &saved_row, &draft_row),
                    |(binding, steps)| {
                        steps.map_or_else(
                            || binding.label(lang),
                            |steps| describe_macro(steps, lang),
                        )
                    },
                    draft_binding.action().is_some() || draft_row.1.is_some(),
                );
                if selected != saved_row {
                    target.restore(layer, index, draft);
                }
            }
        }
    } else {
        merge.value(
            lang.text("Button layout changed", "Cambió la disposición de botones"),
            (&original.buttons, &saved.buttons, &draft.buttons),
            |buttons| {
                buttons.as_ref().map_or_else(
                    || unavailable.into(),
                    |buttons| {
                        format!(
                            "{} {} · {} G-Shift",
                            buttons.bindings(ButtonLayer::Primary).len(),
                            lang.text("primary", "principales"),
                            buttons.bindings(ButtonLayer::GShift).len(),
                        )
                    },
                )
            },
            false,
        );
    }
    (target, merge.into_conflicts())
}

pub(super) struct MergeReview {
    current: MouseOnboardSettings,
    choices: Vec<Option<Choice>>,
}

impl MergeReview {
    pub(super) fn new(current: &MouseOnboardSettings) -> Self {
        Self {
            current: current.clone(),
            choices: Vec::new(),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseOnboardSettings,
        original: &MouseOnboardValues,
        draft: &MouseOnboardValues,
        editable: bool,
    ) -> (Option<MouseOnboardValues>, bool) {
        if self.current != *profile {
            *self = Self::new(profile);
        }
        let (target, conflicts) =
            merge_profile(lang, original, &profile.values, draft, &self.choices);
        self.choices.resize(conflicts.len(), None);
        let ready = self.choices.iter().all(Option::is_some);
        if conflicts.is_empty() {
            ui.label(lang.text(
                "The saved profile changed. You can keep your edits and start from the current values.",
                "El perfil guardado cambió. Puedes conservar tus cambios y partir de los valores actuales.",
            ));
        } else {
            ui.label(lang.text(
                "Choose a value for each setting changed in both places.",
                "Elige un valor para cada ajuste que cambió en ambos sitios.",
            ));
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .id_salt("mouse-profile-merge")
            .max_height((ui.ctx().content_rect().height() - 230.0).clamp(110.0, 360.0))
            .show(ui, |ui| {
                for (index, conflict) in conflicts.into_iter().enumerate() {
                    ui.push_id(index, |ui| {
                        conflict_row(
                            ui,
                            lang,
                            conflict,
                            &mut self.choices[index],
                            lang.text("Use saved", "Usar el guardado"),
                        )
                    });
                }
                if ready {
                    for change in profile_changes(&profile.values, &target, lang) {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(change.setting);
                            ui.label(lang.format_change(change.saved, change.draft));
                        });
                    }
                }
            });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let back = ui
                .button(lang.text("Back to editing", "Volver a editar"))
                .clicked();
            let update = ui
                .add_enabled(
                    editable && ready,
                    egui::Button::new(lang.text("Update draft", "Actualizar borrador"))
                        .fill(ui.visuals().selection.bg_fill),
                )
                .clicked();
            (update.then_some(target), back)
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peripherals::{ButtonAction, ButtonAssignments, onboard_test_profile};

    #[test]
    fn independent_button_and_rate_edits_preserve_current_opaque_records() {
        let mut original = onboard_test_profile().values;
        let mut bytes = [0xff; 253];
        bytes[0x30..0x3c].copy_from_slice(&[0x80, 1, 0, 1, 0, 1, 1, 0, 0x80, 1, 0, 4]);
        original.buttons = ButtonAssignments::decode(&bytes, 3, false);
        let mut saved = original.clone();
        saved.wired_hz = 500;
        bytes[0x34..0x38].copy_from_slice(&[0, 1, 9, 0]);
        saved.buttons = ButtonAssignments::decode(&bytes, 3, false);
        let mut draft = original.clone();
        draft.wireless_hz = 1000;
        draft
            .buttons
            .as_mut()
            .unwrap()
            .set(ButtonLayer::Primary, 2, ButtonAction::Back)
            .unwrap();
        let (values, conflicts) = merge_profile(Language::English, &original, &saved, &draft, &[]);
        assert!(conflicts.is_empty());
        assert_eq!((values.wireless_hz, values.wired_hz), (1000, 500));
        let actions = values.buttons.unwrap();
        assert_eq!(actions.bindings(ButtonLayer::Primary)[1].raw, [0, 1, 9, 0]);
        assert_eq!(
            actions.bindings(ButtonLayer::Primary)[2].action(),
            Some(ButtonAction::Back)
        );
    }

    #[test]
    fn overlapping_dpi_changes_keep_stage_roles_together_and_unavailable_options_use_saved() {
        let original = onboard_test_profile().values;
        let mut saved = original.clone();
        saved.default_stage = 1;
        saved.angle_snapping = None;
        let mut draft = original.clone();
        draft.stages.swap(0, 1);
        draft.shift_stage = 0;
        draft.angle_snapping = Some(true);
        let (target, conflicts) = merge_profile(
            Language::Spanish,
            &original,
            &saved,
            &draft,
            &[Some(Choice::Draft), Some(Choice::Draft)],
        );
        assert_eq!(conflicts.len(), 2);
        assert!(conflicts[0].can_keep);
        assert!(!conflicts[1].can_keep);
        assert_eq!(target.stages, draft.stages);
        assert_eq!(
            (target.default_stage, target.shift_stage),
            (draft.default_stage, draft.shift_stage)
        );
        assert_eq!(target.angle_snapping, None);
    }
}

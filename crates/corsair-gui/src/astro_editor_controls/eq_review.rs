use crate::{
    astro_eq_presets::EqTarget,
    draft_review::{Choice, Conflict, Merge, conflict_row},
    language::Language,
    peripheral_editor::Draft,
    peripherals::AstroEqBand,
};
use eframe::egui;

type Curve = [AstroEqBand; 10];

pub(super) fn show_draft_review(
    ctx: &egui::Context,
    lang: Language,
    target: EqTarget,
    saved: &Curve,
    reference_label: &str,
    draft: &mut Curve,
    editable: bool,
) -> bool {
    let modal = egui::Modal::new(egui::Id::unique(("eq-draft-review", target))).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
        ui.heading(match target {
            EqTarget::Headphones => lang.text("Headphone EQ changes", "Cambios en auriculares"),
            EqTarget::Microphone => lang.text("Microphone EQ changes", "Cambios en micrófono"),
        });
        egui::ScrollArea::vertical()
            .max_height((ctx.content_rect().height() - 150.0).clamp(120.0, 430.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, (&current, proposed)) in saved.iter().zip(draft.iter_mut()).enumerate()
                {
                    if current == *proposed {
                        continue;
                    }
                    let restore = ui
                        .horizontal_wrapped(|ui| {
                            let label = ui.strong(band_name(lang, index));
                            ui.add_enabled(
                                editable,
                                egui::Button::new(lang.text("Restore band", "Restaurar banda")),
                            )
                            .labelled_by(label.id)
                            .clicked()
                        })
                        .inner;
                    ui.columns(2, |columns| {
                        columns[0].weak(reference_label);
                        columns[0].label(describe_band(lang, &current));
                        columns[1].weak(lang.text("Draft", "Borrador"));
                        columns[1].label(describe_band(lang, proposed));
                    });
                    ui.separator();
                    if restore {
                        *proposed = current;
                    }
                }
            });
        ui.button(lang.text("Back to editing", "Volver a editar"))
            .clicked()
    });
    !modal.inner && !modal.should_close() && draft != saved
}

pub(super) struct CurveReview {
    saved: Curve,
    choices: Vec<Option<Choice>>,
}

impl CurveReview {
    pub(super) fn new(saved: Curve) -> Self {
        Self {
            saved,
            choices: Vec::new(),
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        lang: Language,
        target: EqTarget,
        saved: Curve,
        pending: Draft<Curve>,
        editable: bool,
    ) -> (Option<Curve>, bool) {
        if self.saved != saved {
            *self = Self::new(saved);
        }
        let (curve, conflicts) = merge_curve(lang, &saved, &pending, &self.choices);
        self.choices.resize(conflicts.len(), None);
        let resolved = self.choices.iter().all(Option::is_some);
        let modal = egui::Modal::new(egui::Id::unique(("eq-curve-conflicts", target))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
            ui.heading(match target {
                EqTarget::Headphones => lang.text("Review headphone EQ", "Revisar el ecualizador de auriculares"),
                EqTarget::Microphone => lang.text("Review microphone EQ", "Revisar el ecualizador del micrófono"),
            });
            ui.label(if conflicts.is_empty() {
                lang.text(
                    "The active curve changed. You can keep your edits and start from the current bands.",
                    "La curva activa cambió. Puedes conservar tus cambios y partir de las bandas actuales.",
                )
            } else {
                lang.text(
                    "Choose which version to use for each band changed in both places.",
                    "Elige qué versión usar para cada banda que cambió en ambos sitios.",
                )
            });
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 225.0).clamp(110.0, 360.0))
                .show(ui, |ui| {
                    for (index, conflict) in conflicts.into_iter().enumerate() {
                        ui.push_id(index, |ui| conflict_row(ui, lang, conflict, &mut self.choices[index], lang.text("Use device value", "Usar valor del dispositivo")));
                    }
                    if resolved && curve == saved {
                        ui.weak(lang.text("No remaining changes", "No quedan cambios pendientes"));
                    } else if resolved {
                        for (index, (current, proposed)) in saved.iter().zip(&curve).enumerate() {
                            if current != proposed {
                                ui.horizontal_wrapped(|ui| {
                                    ui.strong(band_name(lang, index));
                                    ui.label(lang.format_change(describe_band(lang, current), describe_band(lang, proposed)));
                                });
                            }
                        }
                    }
                });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let back = ui.button(lang.text("Back to editing", "Volver a editar")).clicked();
                let update = ui
                    .add_enabled(
                        editable && resolved,
                        egui::Button::new(lang.text("Update draft", "Actualizar borrador"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                (update.then_some(curve), back)
            }).inner
        });
        (modal.inner.0, modal.inner.1 || modal.should_close())
    }
}

fn merge_curve(
    lang: Language,
    saved: &Curve,
    pending: &Draft<Curve>,
    choices: &[Option<Choice>],
) -> (Curve, Vec<Conflict>) {
    let mut merge = Merge::new(choices);
    // Keep frequency, gain and Q together so a gain is never applied to a different band by accident.
    let merged = std::array::from_fn(|index| {
        let draft = &pending.value[index];
        let current = &saved[index];
        merge.value(
            band_name(lang, index),
            (&pending.expected[index], current, draft),
            |band| describe_band(lang, band),
            draft.can_replace(*current),
        )
    });
    (merged, merge.into_conflicts())
}

fn band_name(lang: Language, index: usize) -> String {
    format!("{} {}", lang.text("Band", "Banda"), index + 1)
}

pub(super) fn describe_band(lang: Language, band: &AstroEqBand) -> String {
    let description = format!(
        "{} Hz · {:.2} dB · Q {:.2}",
        band.frequency,
        f32::from(band.gain_steps) / 20.0,
        f32::from(band.q_steps) / 32.0,
    );
    match lang {
        Language::English => description,
        Language::Spanish => description.replace('.', ","),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_separate_bands_and_requires_a_choice_for_any_overlapping_band() {
        let original = [AstroEqBand {
            frequency: 1000,
            gain_steps: 0,
            q_steps: 32,
        }; 10];
        let mut saved = original;
        saved[0].frequency = 800;
        saved[2].gain_steps = -20;
        let mut draft = original;
        draft[0].gain_steps = 30;
        draft[1].gain_steps = 40;
        let pending = Draft {
            expected: original,
            value: draft,
        };
        let (kept, conflicts) =
            merge_curve(Language::Spanish, &saved, &pending, &[Some(Choice::Draft)]);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].setting, "Banda 1");
        assert!(conflicts[0].draft.contains("1,50 dB"));
        assert_eq!(kept[0], draft[0]);
        assert_eq!(kept[1], draft[1]);
        assert_eq!(kept[2], saved[2]);
        let (kept, _) = merge_curve(Language::English, &saved, &pending, &[Some(Choice::Saved)]);
        assert_eq!(kept[0], saved[0]);
        assert_eq!(kept[1], draft[1]);
    }

    #[test]
    fn a_band_with_an_unavailable_q_cannot_be_carried_over_to_the_new_curve() {
        let original = [AstroEqBand {
            frequency: 1000,
            gain_steps: 0,
            q_steps: 256,
        }; 10];
        let mut saved = original;
        saved[0].q_steps = 32;
        let mut draft = original;
        draft[0].gain_steps = 20;
        let pending = Draft {
            expected: original,
            value: draft,
        };
        let (curve, conflicts) =
            merge_curve(Language::English, &saved, &pending, &[Some(Choice::Draft)]);
        assert_eq!(conflicts.len(), 1);
        assert!(!conflicts[0].can_keep);
        assert_eq!(curve, saved);
    }
}

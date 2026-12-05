use crate::{
    animated_lighting_editor::{
        animation_fields, animation_palette_sample, animation_summary, palette_sample,
    },
    language::Language,
    performance_ui::settings_card,
    profile_lighting::{effect_name, save_actions, show as saved_layers},
    worker::Command,
};
use corsair_devices::{LightingPreset, StoredLighting};
use eframe::egui;

#[derive(Default)]
pub(super) struct LightingPresetEditor {
    snapshot: Option<StoredLighting>,
    preset: Option<LightingPreset>,
    fixed_colors: Option<Vec<[u8; 3]>>,
    confirming: bool,
}

impl LightingPresetEditor {
    pub(super) fn is_drafting(&self) -> bool {
        self.preset.is_some()
    }

    pub(super) fn has_stale_draft(&self, lighting: &StoredLighting) -> bool {
        self.is_drafting() && self.snapshot.as_ref() != Some(lighting)
    }

    pub(super) fn cancel_confirmation(&mut self) {
        self.confirming = false;
    }

    pub(super) fn edit(&mut self, ui: &mut egui::Ui, lang: Language, lighting: &StoredLighting) {
        if self.snapshot.as_ref() != Some(lighting) {
            *self = Self {
                snapshot: Some(lighting.clone()),
                ..Self::default()
            };
        }

        let selected = self.preset.as_ref().map(LightingPreset::effect);
        let mut effect_choice = selected;
        ui.horizontal_wrapped(|ui| {
            let label = ui.strong(lang.text("Change effect", "Cambiar efecto"));
            ui.add_enabled_ui(!self.confirming, |ui| {
                egui::ComboBox::from_id_salt("lighting-preset-effect")
                    .selected_text(effect_choice.map_or_else(
                        || lang.text("Choose an effect", "Elige un efecto"),
                        |effect| effect_name(lang, effect),
                    ))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut effect_choice,
                            None,
                            lang.text("Choose an effect", "Elige un efecto"),
                        );
                        for effect in LightingPreset::EFFECTS {
                            ui.selectable_value(
                                &mut effect_choice,
                                Some(effect),
                                effect_name(lang, effect),
                            );
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        });
        if effect_choice != selected {
            self.preset = effect_choice.and_then(LightingPreset::for_effect);
            self.fixed_colors = None;
            ui.ctx().request_repaint();
        }
        let Some(preset) = self.preset.as_mut() else {
            return;
        };
        settings_card(ui, |ui| {
            ui.push_id("lighting-preset-fields", |ui| {
                ui.add_enabled_ui(!self.confirming, |ui| match preset {
                    LightingPreset::Static { rgb } => {
                        ui.horizontal(|ui| {
                            let label = ui.label(lang.text("Color", "Color"));
                            crate::color_control::srgb(ui, lang, label.id, rgb);
                        });
                    }
                    LightingPreset::Animated { effect, controls } => {
                        animation_fields(ui, lang, *effect, controls, &mut self.fixed_colors);
                    }
                });
            });
            match preset {
                LightingPreset::Static { rgb } => {
                    palette_sample(ui, lang, std::slice::from_ref(rgb));
                }
                LightingPreset::Animated { controls, .. } => {
                    animation_palette_sample(ui, lang, controls);
                }
            }
        });
    }

    pub(super) fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        save_block: Option<&str>,
        saving: bool,
        other_drafts: bool,
    ) -> Option<Command> {
        let expected = self.snapshot.as_ref()?;
        let preset = self.preset.as_ref()?;
        if self.confirming {
            let slot = expected.profile.slot;
            let ctx = ui.ctx();
            let viewport = ctx.content_rect();
            let review =
                egui::Modal::new(ui.scope_id().with("lighting-preset-review")).show(ctx, |ui| {
                    ui.set_width((viewport.width() - 48.0).clamp(280.0, 660.0));
                    ui.heading(lang.text(
                        "Review lighting replacement",
                        "Revisar sustitución de iluminación",
                    ));
                    ui.strong(crate::profile_settings::slot_label(
                        lang,
                        std::slice::from_ref(&expected.profile),
                        slot,
                    ));
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        lang.text(
                            "Replacing lighting changes every layer in this slot.",
                            "La sustitución cambia todas las capas de esta ranura.",
                        ),
                    );
                    if other_drafts {
                        ui.weak(lang.text(
                            "Replacing these layers also discards their pending edits.",
                            "Al sustituir estas capas también se descartan sus cambios pendientes.",
                        ));
                    }
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .max_height((viewport.height() - 185.0).clamp(105.0, 380.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.columns(2, |columns| {
                                columns[0]
                                    .heading(lang.text("Saved lighting", "Iluminación guardada"));
                                saved_layers(&mut columns[0], lang, expected);
                                columns[1].heading(lang.text("Replacement", "Sustitución"));
                                columns[1].strong(effect_name(lang, preset.effect()));
                                match preset {
                                    LightingPreset::Static { rgb } => {
                                        columns[1]
                                            .monospace(crate::color_control::format_hex(*rgb));
                                        palette_sample(
                                            &mut columns[1],
                                            lang,
                                            std::slice::from_ref(rgb),
                                        );
                                    }
                                    LightingPreset::Animated { controls, .. } => {
                                        animation_summary(&mut columns[1], lang, controls);
                                    }
                                }
                            });
                        });
                    ui.separator();
                    save_actions(
                        ui,
                        lang.text("Replace lighting", "Sustituir iluminación"),
                        lang.text("Back to editing", "Volver a la edición"),
                        save_block,
                        saving,
                    )
                });
            let (save, cancel) = review.inner;
            if save || cancel || (!saving && review.should_close()) {
                self.confirming = false;
                ui.ctx().request_repaint();
            }
            return save.then(|| Command::ReplaceLightingPreset {
                expected: expected.clone(),
                preset: preset.clone(),
            });
        }
        let (review, discard) = save_actions(
            ui,
            lang.text("Review replacement…", "Revisar sustitución…"),
            lang.text("Discard", "Descartar"),
            None,
            saving,
        );
        if let Some(reason) = save_block {
            ui.weak(reason);
        }
        if review || discard {
            self.confirming = review;
            if discard {
                self.preset = None;
                self.fixed_colors = None;
            }
            ui.ctx().request_repaint();
        }
        None
    }
}

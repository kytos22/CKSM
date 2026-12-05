use crate::{
    color_control,
    language::Language,
    profile_lighting::{direction_name, effect_name, save_actions},
    worker::Command,
};
use corsair_devices::{AnimatedLightingControls, LightingEffect, StoredLighting};
use eframe::egui;

#[derive(Default)]
pub(super) struct AnimatedLightingEditor {
    selected_layer: usize,
    drafts: Vec<Option<AnimationDraft>>,
    fixed_color_cache: Vec<Option<Vec<[u8; 3]>>>,
    cache_lighting: Option<StoredLighting>,
    review_open: bool,
}

struct AnimationDraft {
    expected: StoredLighting,
    proposed: AnimatedLightingControls,
}

impl AnimatedLightingEditor {
    pub(super) fn has_draft(&self) -> bool {
        self.drafts.iter().any(Option::is_some)
    }

    pub(super) fn has_stale_draft(&self, lighting: &StoredLighting) -> bool {
        self.drafts
            .iter()
            .flatten()
            .any(|draft| draft.expected != *lighting)
    }

    pub(super) fn close_review(&mut self) {
        self.review_open = false;
    }

    pub(super) fn review_button(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<&StoredLighting>,
        saving: bool,
    ) -> bool {
        if !self.has_draft() {
            self.close_review();
            return false;
        }
        if ui
            .button(lang.text("Review animations…", "Revisar animaciones…"))
            .clicked()
        {
            self.review_open = true;
        }
        if !self.review_open {
            return false;
        }
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let review =
            egui::Modal::new(ui.scope_id().with("lighting-animation-review")).show(ctx, |ui| {
                ui.set_width((viewport.width() - 48.0).clamp(280.0, 620.0));
                ui.heading(lang.text("Review animation changes", "Revisar cambios de animación"));
                if let Some(draft) = self.drafts.iter().flatten().next() {
                    let profile = &draft.expected.profile;
                    ui.strong(crate::profile_settings::slot_label(
                        lang,
                        std::slice::from_ref(profile),
                        profile.slot,
                    ));
                }
                let original = current.is_none_or(|current| self.has_stale_draft(current));
                ui.weak(if original {
                    lang.text(
                        "Compared with the original reading.",
                        "Comparado con la lectura original.",
                    )
                } else {
                    lang.text(
                        "Each layer is saved separately.",
                        "Cada capa se guarda por separado.",
                    )
                });
                egui::ScrollArea::vertical()
                    .max_height((viewport.height() - 155.0).clamp(110.0, 390.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, pending) in self.drafts.iter_mut().enumerate() {
                            let Some(draft) = pending.as_ref() else {
                                continue;
                            };
                            let Some(before) = draft.expected.editable_animation(index) else {
                                continue;
                            };
                            let discard = ui
                                .push_id(index, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.strong(layer_label(lang, &draft.expected, index));
                                        if ui
                                            .button(lang.text("Select layer", "Seleccionar capa"))
                                            .clicked()
                                        {
                                            self.selected_layer = index;
                                            self.review_open = false;
                                        }
                                        ui.add_enabled(
                                            !saving,
                                            egui::Button::new(lang.text(
                                                "Discard layer draft",
                                                "Descartar borrador de capa",
                                            )),
                                        )
                                        .clicked()
                                    })
                                    .inner
                                })
                                .inner;
                            ui.columns(2, |columns| {
                                columns[0].weak(if original {
                                    lang.text("Original value", "Valor original")
                                } else {
                                    lang.text("Saved", "Guardada")
                                });
                                animation_summary(&mut columns[0], lang, &before);
                                columns[1].weak(lang.text("Draft", "Borrador"));
                                animation_summary(&mut columns[1], lang, &draft.proposed);
                            });
                            ui.separator();
                            if discard {
                                self.fixed_color_cache[index] = before.colors;
                                *pending = None;
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                ui.button(lang.text("Back to editing", "Volver a la edición"))
                    .clicked()
            });
        if review.inner || review.should_close() || !self.has_draft() {
            self.close_review();
            ui.ctx().request_repaint();
        }
        true
    }

    pub(super) fn saved(&mut self, before: &StoredLighting, after: &StoredLighting) {
        for (index, pending) in self.drafts.iter_mut().enumerate() {
            let Some(draft) = pending.as_mut().filter(|draft| draft.expected == *before) else {
                continue;
            };
            if after.editable_animation(index).as_ref() == Some(&draft.proposed) {
                *pending = None;
            } else {
                draft.expected = after.clone();
            }
        }
        self.cache_lighting = Some(after.clone());
        self.fixed_color_cache
            .resize_with(after.layers.len(), || None);
        for (index, cache) in self.fixed_color_cache.iter_mut().enumerate() {
            if let Some(colors) = after
                .editable_animation(index)
                .and_then(|controls| controls.colors)
            {
                *cache = Some(colors);
            }
        }
    }

    pub(super) fn edit(&mut self, ui: &mut egui::Ui, lang: Language, lighting: &StoredLighting) {
        let editable_layers: Vec<_> = lighting
            .layers
            .iter()
            .enumerate()
            .filter_map(|(index, _)| lighting.editable_animation(index).map(|_| index))
            .collect();
        if editable_layers.is_empty() {
            return;
        }
        if self.cache_lighting.as_ref() != Some(lighting) {
            self.fixed_color_cache.clear();
            self.cache_lighting = Some(lighting.clone());
        }
        if self.selected_layer >= lighting.layers.len()
            || lighting.editable_animation(self.selected_layer).is_none()
        {
            self.selected_layer = editable_layers[0];
        }
        self.drafts.resize_with(lighting.layers.len(), || None);
        self.fixed_color_cache
            .resize_with(lighting.layers.len(), || None);

        let previous_layer = self.selected_layer;
        if editable_layers.len() > 1 {
            let label = ui.label(lang.text("Effect layer", "Capa de efecto"));
            let layer_label = |index| {
                let label = layer_label(lang, lighting, index);
                if self.drafts[index].is_some() {
                    format!("{} · {label}", lang.text("Draft", "Borrador"))
                } else {
                    label
                }
            };
            egui::ComboBox::from_id_salt("k70-animated-layer")
                .selected_text(layer_label(self.selected_layer))
                .show_ui(ui, |ui| {
                    for &index in &editable_layers {
                        ui.selectable_value(&mut self.selected_layer, index, layer_label(index));
                    }
                })
                .response
                .labelled_by(label.id);
        } else {
            ui.strong(effect_name(
                lang,
                lighting.layers[self.selected_layer].effect,
            ));
        }

        let index = self.selected_layer;
        if previous_layer != index {
            ui.ctx().request_repaint();
        }
        let Some(current) = lighting.editable_animation(index) else {
            return;
        };
        if self.drafts[index]
            .as_ref()
            .is_some_and(|draft| draft.proposed == current)
        {
            self.drafts[index] = None;
            ui.ctx().request_repaint();
        }
        let before = self.drafts[index]
            .as_ref()
            .map_or_else(|| current.clone(), |draft| draft.proposed.clone());
        let mut proposed = before.clone();
        if self.drafts[index].is_none()
            && let Some(colors) = current.colors.as_ref()
        {
            self.fixed_color_cache[index] = Some(colors.clone());
        }
        animation_fields(
            ui,
            lang,
            lighting.layers[index].effect,
            &mut proposed,
            &mut self.fixed_color_cache[index],
        );
        animation_palette_sample(ui, lang, &proposed);
        if proposed != before {
            self.drafts[index] = (proposed != current).then_some(AnimationDraft {
                expected: lighting.clone(),
                proposed,
            });
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        save_block: Option<&str>,
        saving: bool,
    ) -> Option<Command> {
        let index = self.selected_layer;
        let Some(draft) = self.drafts.get(index).and_then(Option::as_ref) else {
            let pending = self.drafts.iter().position(Option::is_some)?;
            if ui
                .button(lang.text("Show layer with changes", "Ver capa con cambios"))
                .clicked()
            {
                self.selected_layer = pending;
                ui.ctx().request_repaint();
            }
            return None;
        };
        ui.weak(layer_label(lang, &draft.expected, index));
        let (save, discard) = save_actions(
            ui,
            lang.text("Save layer", "Guardar capa"),
            lang.text("Discard", "Descartar"),
            save_block,
            saving,
        );
        if discard {
            self.fixed_color_cache[index] = draft
                .expected
                .editable_animation(index)
                .and_then(|current| current.colors);
            self.drafts[index] = None;
            ui.ctx().request_repaint();
            return None;
        }
        save.then(|| Command::SaveAnimatedLighting {
            expected: draft.expected.clone(),
            index,
            proposed: draft.proposed.clone(),
        })
    }
}

pub(super) fn animation_fields(
    ui: &mut egui::Ui,
    lang: Language,
    effect: LightingEffect,
    controls: &mut AnimatedLightingControls,
    fixed_colors: &mut Option<Vec<[u8; 3]>>,
) {
    let two_color = effect.has_two_color_modes();
    let previous = controls.random_colors;
    speed_control(ui, lang, &mut controls.speed);
    if let Some(direction) = &mut controls.direction {
        direction_control(ui, lang, direction, effect.animation_directions());
    }
    random_control(ui, lang, &mut controls.random_colors, two_color);
    if two_color {
        update_two_color_palette(previous, controls, fixed_colors);
        if controls.random_colors == Some(true) && fixed_colors.is_some() {
            ui.weak(lang.text(
                "Switch back to Fixed colors to see the last palette in this editor.",
                "Vuelve a Colores fijos para ver la última paleta de este editor.",
            ));
        }
    }
    palette_control(ui, lang, &mut controls.colors, controls.random_colors);
}

pub(super) fn animation_palette_sample(
    ui: &mut egui::Ui,
    lang: Language,
    controls: &AnimatedLightingControls,
) {
    if controls.random_colors != Some(true)
        && let Some(colors) = &controls.colors
    {
        palette_sample(ui, lang, colors);
    }
}

pub(super) fn animation_summary(
    ui: &mut egui::Ui,
    lang: Language,
    controls: &AnimatedLightingControls,
) {
    let speed = speed_label(lang, controls.speed);
    ui.label(format!("{} · {speed}", lang.text("Speed", "Velocidad")));
    if let Some(direction) = controls.direction {
        ui.label(
            direction_name(lang, direction)
                .unwrap_or_else(|| lang.text("Unknown direction", "Dirección desconocida")),
        );
    }
    if let Some(random) = controls.random_colors {
        ui.label(if random {
            lang.text("Random colors", "Colores aleatorios")
        } else {
            lang.text("Fixed colors", "Colores fijos")
        });
    }
    if controls.random_colors != Some(true)
        && let Some(colors) = &controls.colors
    {
        ui.horizontal_wrapped(|ui| {
            for &color in colors {
                ui.monospace(color_control::format_hex(color));
            }
        });
        palette_sample(ui, lang, colors);
    }
}

pub(super) fn palette_sample(ui: &mut egui::Ui, lang: Language, colors: &[[u8; 3]]) {
    if colors.is_empty() {
        return;
    }
    let label = ui.label(lang.text("Color sample", "Muestra de color"));
    let width = ui.available_width().clamp(20.0, 360.0);
    let (area, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::hover());
    let step = area.width() / colors.len() as f32;
    for (index, &[r, g, b]) in colors.iter().enumerate() {
        let left = area.left() + index as f32 * step;
        let rect = egui::Rect::from_min_size(
            egui::pos2(left, area.top()),
            egui::vec2(step - 3.0_f32.min(step / 4.0), area.height()),
        );
        ui.painter()
            .rect_filled(rect, 4.0, egui::Color32::from_rgb(r, g, b));
    }
    let hex = colors
        .iter()
        .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
        .collect::<Vec<_>>();
    response
        .labelled_by(label.id)
        .on_hover_text(hex.join(" · "));
}

fn layer_label(lang: Language, lighting: &StoredLighting, index: usize) -> String {
    let layer = &lighting.layers[index];
    format!(
        "{} {} · {}",
        lang.text("Layer", "Capa"),
        index + 1,
        effect_name(lang, layer.effect),
    )
}

fn speed_control(ui: &mut egui::Ui, lang: Language, speed: &mut u8) {
    ui.horizontal_wrapped(|ui| {
        ui.label(lang.text("Speed", "Velocidad"));
        for code in [3, 4, 5] {
            ui.selectable_value(speed, code, speed_label(lang, code));
        }
    });
}

fn speed_label(lang: Language, code: u8) -> &'static str {
    match code {
        3 => lang.text("Slow", "Lenta"),
        4 => lang.text("Medium", "Media"),
        5 => lang.text("Fast", "Rápida"),
        _ => lang.text("Unknown", "Desconocida"),
    }
}

fn direction_control(ui: &mut egui::Ui, lang: Language, direction: &mut u8, choices: &[u8]) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(lang.text("Direction", "Dirección"));
        egui::ComboBox::from_id_salt("k70-animation-direction")
            .selected_text(
                direction_name(lang, *direction)
                    .unwrap_or_else(|| lang.text("Unknown direction", "Dirección desconocida")),
            )
            .show_ui(ui, |ui| {
                for &choice in choices {
                    if let Some(name) = direction_name(lang, choice) {
                        ui.selectable_value(direction, choice, name);
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
}

fn random_control(ui: &mut egui::Ui, lang: Language, random: &mut Option<bool>, two_color: bool) {
    if let Some(random) = random {
        if two_color {
            ui.horizontal_wrapped(|ui| {
                ui.label(lang.text("Palette mode", "Modo de paleta"));
                ui.selectable_value(
                    random,
                    true,
                    lang.text("Random colors", "Colores aleatorios"),
                );
                ui.selectable_value(random, false, lang.text("Fixed colors", "Colores fijos"));
            });
        } else {
            ui.checkbox(random, lang.text("Random colors", "Colores aleatorios"));
        }
    }
}

fn update_two_color_palette(
    previous: Option<bool>,
    proposed: &mut AnimatedLightingControls,
    cached: &mut Option<Vec<[u8; 3]>>,
) {
    match (previous, proposed.random_colors) {
        (Some(false), Some(true)) => *cached = proposed.colors.take(),
        (Some(true), Some(false)) => {
            proposed.colors = Some(
                cached
                    .clone()
                    .unwrap_or_else(|| vec![[0, 128, 255], [255, 64, 160]]),
            );
        }
        _ => {}
    }
}

fn palette_control(
    ui: &mut egui::Ui,
    lang: Language,
    colors: &mut Option<Vec<[u8; 3]>>,
    random: Option<bool>,
) {
    let Some(colors) = colors else { return };
    ui.horizontal_wrapped(|ui| {
        ui.label(lang.text("Palette", "Paleta"));
        for (index, color) in colors.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                let label = ui.label(format!("{} {}", lang.text("Color", "Color"), index + 1));
                ui.add_enabled_ui(random != Some(true), |ui| {
                    color_control::srgb(ui, lang, label.id, color);
                });
            });
        }
        if random == Some(true) {
            ui.weak(lang.text(
                "Palette is retained and shown when random colors are turned off.",
                "La paleta se conserva y se muestra al desactivar los colores aleatorios.",
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use corsair_devices::LightingPreset;

    #[test]
    fn new_two_color_effects_render_both_samples_and_hide_direction() {
        let colors = vec![[18, 105, 212], [212, 41, 142]];
        for effect in [LightingEffect::ColorShift, LightingEffect::ColorPulse] {
            let Some(LightingPreset::Animated { mut controls, .. }) =
                LightingPreset::for_effect(effect)
            else {
                panic!("Missing preset for {effect:?}");
            };
            controls.random_colors = Some(false);
            controls.colors = Some(colors.clone());
            for lang in [Language::English, Language::Spanish] {
                let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                    animation_fields(ui, lang, effect, &mut controls, &mut None);
                    animation_palette_sample(ui, lang, &controls);
                });
                output.textures_delta.clear();
                for &[r, g, b] in &colors {
                    assert!(output.shapes.iter().any(|clip| {
                        matches!(&clip.shape, egui::Shape::Rect(rect)
                            if rect.rect.width() > 100.0 && rect.fill == egui::Color32::from_rgb(r, g, b))
                    }));
                }
                assert!(!output.shapes.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text)
                        if text.galley.text() == lang.text("Direction", "Dirección"))
                }));
            }
        }
    }

    #[test]
    fn two_color_mode_keeps_the_edited_palette_until_discard_or_save() {
        let mut proposed = AnimatedLightingControls {
            speed: 4,
            direction: Some(4),
            random_colors: Some(true),
            colors: None,
        };
        let mut cached = None;
        update_two_color_palette(Some(true), &mut proposed, &mut cached);
        assert!(proposed.colors.is_none());
        assert!(cached.is_none());

        proposed.random_colors = Some(false);
        update_two_color_palette(Some(true), &mut proposed, &mut cached);
        assert_eq!(proposed.colors.as_ref().map(Vec::len), Some(2));
        let chosen = vec![[0x12, 0x69, 0xd4], [0xd4, 0x29, 0x8e]];
        proposed.colors = Some(chosen.clone());
        proposed.random_colors = Some(true);
        update_two_color_palette(Some(false), &mut proposed, &mut cached);
        assert!(proposed.colors.is_none());

        proposed.random_colors = Some(false);
        update_two_color_palette(Some(true), &mut proposed, &mut cached);
        assert_eq!(proposed.colors, Some(chosen));
        assert_eq!((proposed.speed, proposed.direction), (4, Some(4)));
    }
}

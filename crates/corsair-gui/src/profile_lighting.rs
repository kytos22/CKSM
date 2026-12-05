use crate::{
    animated_lighting_editor::AnimatedLightingEditor,
    color_control, keyboard,
    language::Language,
    lighting_preset_editor::LightingPresetEditor,
    worker::{Command, LightingSave},
};
use corsair_devices::{LightingEffect, StaticLightingLayer, StoredLighting, iso_lighting_key_id};
use corsair_profiles::{Layout, RgbPreview};
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

mod color_groups;

const MAX_STATIC_LAYERS: usize = 20;

#[derive(Default)]
pub(super) struct LightingEditors {
    static_lighting: OnboardLightingEditor,
    base_color: Option<BaseColorDraft>,
    animated: AnimatedLightingEditor,
    preset: LightingPresetEditor,
    key_color_requested: bool,
}

impl LightingEditors {
    pub(super) fn select_keys(&mut self, selection: BTreeSet<u16>) {
        self.static_lighting.selection = selection;
        self.key_color_requested = true;
    }

    pub(super) fn has_draft(&self) -> bool {
        self.static_lighting.draft.is_some()
            || self.base_color.is_some()
            || self.animated.has_draft()
            || self.preset.is_drafting()
    }

    pub(super) fn leave_slot(&mut self) {
        self.preset.cancel_confirmation();
        self.key_color_requested = false;
        self.static_lighting.review_open = false;
        self.animated.close_review();
    }

    pub(super) fn saved(
        &mut self,
        before: &StoredLighting,
        after: &StoredLighting,
        change: &LightingSave,
    ) {
        if matches!(change, LightingSave::Replace | LightingSave::Restore) {
            self.animated = AnimatedLightingEditor::default();
        } else {
            self.animated.saved(before, after);
        }
        self.static_lighting.draft = None;
        self.static_lighting.review_open = false;
        self.base_color = None;
        self.preset = LightingPresetEditor::default();
    }

    pub(super) fn edit(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        lighting: &StoredLighting,
        accent: egui::Color32,
    ) {
        if self.has_stale_draft(lighting) {
            show(ui, lang, lighting);
            return;
        }

        self.preset.edit(ui, lang, lighting);
        if self.key_color_requested {
            if self.preset.is_drafting() {
                ui.weak(lang.text(
                    "Finish or discard the effect draft before painting individual keys.",
                    "Termina o descarta el borrador del efecto antes de pintar teclas individuales.",
                ));
            } else if lighting.paintable_static_base().is_none() {
                ui.weak(lang.text(
                    "Per-key painting requires a compatible static effect in this slot.",
                    "Para pintar por tecla, la ranura necesita un efecto estático compatible.",
                ));
            } else {
                self.key_color_requested = false;
            }
        }
        if self.preset.is_drafting() {
            egui::CollapsingHeader::new(
                lang.text("Current saved lighting", "Iluminación guardada actual"),
            )
            .id_salt("saved-lighting-while-changing-effect")
            .show(ui, |ui| show(ui, lang, lighting));
        } else if lighting.editable_static_layers().is_some() {
            self.static_lighting.edit(ui, lang, lighting, accent);
        } else if let Some(color) = lighting.editable_color() {
            let previous = self
                .base_color
                .as_ref()
                .map_or_else(|| color.color(), |draft| draft.rgb);
            let mut rgb = previous;
            base_color_control(ui, lang, color.color(), &mut rgb);
            if rgb != previous {
                self.base_color = (rgb != color.color()).then(|| BaseColorDraft {
                    expected: lighting.clone(),
                    rgb,
                });
                ui.ctx().request_repaint();
            }
        } else if (0..lighting.layers.len())
            .any(|index| lighting.editable_animation(index).is_some())
        {
            self.animated.edit(ui, lang, lighting);
            egui::CollapsingHeader::new(lang.text("Saved layers", "Capas guardadas"))
                .id_salt("saved-onboard-lighting-layers")
                .show(ui, |ui| show(ui, lang, lighting));
        } else {
            show(ui, lang, lighting);
        }
    }

    fn has_stale_draft(&self, lighting: &StoredLighting) -> bool {
        self.static_lighting
            .draft
            .as_ref()
            .is_some_and(|draft| draft.expected != *lighting)
            || self
                .base_color
                .as_ref()
                .is_some_and(|draft| draft.expected != *lighting)
            || self.animated.has_stale_draft(lighting)
            || self.preset.has_stale_draft(lighting)
    }

    pub(super) fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<&StoredLighting>,
        save_block: Option<&str>,
        saving: bool,
    ) -> Option<Command> {
        if !self.preset.is_drafting() {
            self.static_lighting.review_button(ui, lang, current);
            if self.animated.review_button(ui, lang, current, saving) {
                return None;
            }
        }
        if current.is_some_and(|lighting| self.has_stale_draft(lighting)) {
            ui.colored_label(ui.visuals().warn_fg_color, lang.text(
                "Saved lighting changed. Discard the slot draft to edit the latest values.",
                "La iluminación guardada cambió. Descarta el borrador de la ranura para editar los valores actuales.",
            ));
            if ui
                .add_enabled(
                    !saving,
                    egui::Button::new(
                        lang.text("Discard slot draft", "Descartar borrador de la ranura"),
                    ),
                )
                .clicked()
            {
                *self = Self::default();
                ui.ctx().request_repaint();
            }
            return None;
        }
        if self.preset.is_drafting() {
            let other_drafts = self.static_lighting.draft.is_some()
                || self.base_color.is_some()
                || self.animated.has_draft();
            self.preset
                .actions(ui, lang, save_block, saving, other_drafts)
        } else if self.static_lighting.draft.is_some() {
            self.static_lighting.actions(ui, lang, save_block, saving)
        } else if let Some(draft) = &self.base_color {
            let (save, discard) = save_actions(
                ui,
                lang.text("Save lighting", "Guardar iluminación"),
                lang.text("Discard", "Descartar"),
                save_block,
                saving,
            );
            if discard {
                self.base_color = None;
                ui.ctx().request_repaint();
                None
            } else {
                save.then(|| Command::SaveOnboardColor {
                    expected: draft.expected.clone(),
                    rgb: draft.rgb,
                })
            }
        } else {
            self.animated.actions(ui, lang, save_block, saving)
        }
    }
}

struct BaseColorDraft {
    expected: StoredLighting,
    rgb: [u8; 3],
}

fn base_color_control(ui: &mut egui::Ui, lang: Language, saved: [u8; 3], rgb: &mut [u8; 3]) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(lang.text("Base color", "Color general"));
        color_control::srgb(ui, lang, label.id, rgb);
        let [red, green, blue] = saved;
        ui.weak(format!(
            "{} #{red:02X}{green:02X}{blue:02X}",
            lang.text("Saved color", "Color guardado")
        ));
    });
    ui.weak(lang.text(
        "This effect uses one color for the whole keyboard.",
        "Este efecto usa un solo color para todo el teclado.",
    ));
}

pub(super) fn save_actions(
    ui: &mut egui::Ui,
    primary: &str,
    secondary: &str,
    save_block: Option<&str>,
    saving: bool,
) -> (bool, bool) {
    ui.horizontal_wrapped(|ui| {
        let save = ui
            .add_enabled(
                save_block.is_none() && !saving,
                egui::Button::new(primary).fill(ui.visuals().selection.bg_fill),
            )
            .clicked();
        let discard = ui
            .add_enabled(!saving, egui::Button::new(secondary))
            .clicked();
        if let Some(reason) = save_block {
            ui.weak(reason);
        }
        (save, discard)
    })
    .inner
}

struct OnboardLightingEditor {
    layer: usize,
    selection: BTreeSet<u16>,
    draft: Option<LightingDraft>,
    brush: [u8; 3],
    multi_select: bool,
    preview_saved: bool,
    review_open: bool,
}

impl Default for OnboardLightingEditor {
    fn default() -> Self {
        Self {
            layer: 0,
            selection: BTreeSet::new(),
            draft: None,
            brush: [255; 3],
            multi_select: false,
            preview_saved: false,
            review_open: false,
        }
    }
}

struct LightingDraft {
    expected: StoredLighting,
    layers: Vec<StaticLightingLayer>,
}

impl OnboardLightingEditor {
    fn edit(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        lighting: &StoredLighting,
        accent: egui::Color32,
    ) {
        let Some(current) = lighting.editable_static_layers() else {
            return;
        };
        let mut layers = self
            .draft
            .as_ref()
            .map_or_else(|| current.to_vec(), |draft| draft.layers.clone());
        let can_paint = lighting.paintable_static_base().is_some();
        if can_paint {
            self.paint_keys(ui, lang, &mut layers, current, accent);
        } else {
            let before = layers.clone();
            self.edit_existing_layer(ui, lang, &mut layers);
            if layers != before {
                self.preview_saved = false;
            }
            self.show_keyboard_preview(ui, lang, &layers, current, None, accent);
            keyboard::clear_selection(ui, lang, &mut self.selection);
        }
        if layers == current {
            if self.draft.take().is_some() {
                self.review_open = false;
                ui.ctx().request_repaint();
            }
        } else if self
            .draft
            .as_ref()
            .is_none_or(|draft| draft.layers != layers)
        {
            self.draft = Some(LightingDraft {
                expected: lighting.clone(),
                layers,
            });
            ui.ctx().request_repaint();
        }
    }

    fn review_button(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<&StoredLighting>,
    ) {
        let Some(draft) = &self.draft else { return };
        if ui
            .button(lang.text("Review colors…", "Revisar colores…"))
            .clicked()
        {
            self.review_open = true;
            ui.ctx().request_repaint();
        }
        if !self.review_open {
            return;
        }
        let Some(original) = draft.expected.editable_static_layers() else {
            return;
        };
        let confirmed = current == Some(&draft.expected);
        let ctx = ui.ctx();
        let slot = draft.expected.profile.slot;
        let review =
            egui::Modal::new(egui::Id::unique(("static-lighting-review", slot))).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(270.0, 620.0));
                ui.heading(lang.text("Review lighting colors", "Revisar colores de iluminación"));
                ui.weak(format!("{} {slot}", lang.text("Slot", "Ranura")));
                ui.add_space(8.0);
                let changes = static_color_changes(lang, original, &draft.layers);
                if changes.is_empty() {
                    ui.label(lang.text(
                        "The draft leaves the visible colors unchanged.",
                        "El borrador conserva los colores visibles.",
                    ));
                }
                let saved_label = if confirmed {
                    lang.text("Saved", "Guardado")
                } else {
                    lang.text("Original reading", "Lectura original")
                };
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 150.0).clamp(110.0, 420.0))
                    .show(ui, |ui| {
                        for ((before, after), keys) in changes {
                            ui.label(keys.label(lang));
                            ui.columns(2, |columns| {
                                compared_color(&mut columns[0], lang, saved_label, before);
                                compared_color(
                                    &mut columns[1],
                                    lang,
                                    lang.text("Draft", "Borrador"),
                                    after,
                                );
                            });
                            ui.separator();
                        }
                    });
                ui.add_space(6.0);
                ui.button(lang.text("Back to editing", "Volver a la edición"))
                    .clicked()
            });
        if review.inner || review.should_close() {
            self.review_open = false;
            ui.ctx().request_repaint();
        }
    }

    fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        save_block: Option<&str>,
        saving: bool,
    ) -> Option<Command> {
        let draft = self.draft.as_ref()?;
        let save_block = if draft.layers.len() > MAX_STATIC_LAYERS {
            Some(lang.text(
                "Use at most 20 colors, including the base color.",
                "Usa hasta 20 colores, incluido el color general.",
            ))
        } else {
            save_block
        };
        let (save, discard) = save_actions(
            ui,
            lang.text("Save lighting", "Guardar iluminación"),
            lang.text("Discard", "Descartar"),
            save_block,
            saving,
        );
        if discard {
            self.draft = None;
            self.review_open = false;
            ui.ctx().request_repaint();
            return None;
        }
        save.then(|| {
            let expected = draft.expected.clone();
            let proposed = draft.layers.clone();
            if expected.paintable_static_base().is_some()
                && (expected
                    .editable_static_layers()
                    .is_some_and(|current| current.len() > 1)
                    || proposed.len() > 1)
            {
                Command::CreateStaticLighting { expected, proposed }
            } else {
                Command::SaveStaticLighting { expected, proposed }
            }
        })
    }

    fn show_keyboard_preview(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        layers: &[StaticLightingLayer],
        saved: &[StaticLightingLayer],
        paintable: Option<&BTreeSet<u16>>,
        accent: egui::Color32,
    ) {
        ui.horizontal_wrapped(|ui| {
            if layers == saved {
                self.preview_saved = false;
                ui.weak(lang.text("Saved lighting", "Iluminación guardada"));
            } else {
                ui.label(lang.text("Preview", "Vista previa"));
                ui.selectable_value(
                    &mut self.preview_saved,
                    false,
                    lang.text("Draft", "Borrador"),
                );
                ui.selectable_value(
                    &mut self.preview_saved,
                    true,
                    lang.text("Saved", "Guardada"),
                );
                ui.weak(lang.text(
                    "Save lighting to write the draft to the keyboard.",
                    "Pulsa Guardar iluminación para enviar el borrador al teclado.",
                ));
            }
        });
        let visible = if self.preview_saved { saved } else { layers };
        self.show_keyboard(ui, lang, visible, paintable, accent);
    }

    fn show_keyboard(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        layers: &[StaticLightingLayer],
        paintable: Option<&BTreeSet<u16>>,
        accent: egui::Color32,
    ) {
        let preview = preview_static_layers(layers, lang);
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .inner_margin(10)
            .corner_radius(9)
            .show(ui, |ui| {
                keyboard::show(
                    ui,
                    Layout::IsoEs,
                    &mut self.selection,
                    keyboard::View::Rgb {
                        preview: &preview,
                        paintable,
                        multi_select: paintable.is_some() && self.multi_select,
                    },
                    accent,
                    lang,
                );
            });
    }

    fn paint_keys(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        layers: &mut Vec<StaticLightingLayer>,
        current: &[StaticLightingLayer],
        accent: egui::Color32,
    ) {
        let base = layers.last_mut().unwrap();
        let old_base_color = base.rgb;
        ui.horizontal_wrapped(|ui| {
            let base_label = ui.label(lang.text("Base color", "Color general"));
            color_control::srgb(ui, lang, base_label.id, &mut base.rgb);
            ui.separator();
            let brush_label = ui.label(lang.text("Paint color", "Color para pintar"));
            color_control::srgb(ui, lang, brush_label.id, &mut self.brush);
            ui.separator();
            ui.checkbox(&mut self.multi_select, lang.text("Multi-select", "Selección múltiple"))
                .on_hover_text(lang.text(
                    "Click to add or remove a key from the selection. Ctrl and Shift also work.",
                    "Haz clic para añadir o quitar teclas de la selección. También puedes usar Ctrl o Mayús.",
                ));
        });
        let base_color = base.rgb;
        let base_changed = old_base_color != base_color;
        let paintable: BTreeSet<_> = keyboard::rgb_preview_keys(Layout::IsoEs, lang)
            .into_iter()
            .filter(|&usage| {
                iso_lighting_key_id(usage).is_some_and(|id| base.key_ids.contains(&id))
            })
            .collect();
        self.selection.retain(|usage| paintable.contains(usage));
        let visible = if self.preview_saved && layers != current {
            current
        } else {
            layers.as_slice()
        };
        color_groups::tools(
            ui,
            lang,
            visible,
            &paintable,
            &mut self.selection,
            &mut self.brush,
        );
        let mut paint = None;
        let selected = ui
            .horizontal_wrapped(|ui| {
                keyboard::selection_menu(
                    ui,
                    lang,
                    &mut self.selection,
                    &paintable,
                    lang.text(
                        "All paintable keys",
                        "Todas las teclas que se pueden pintar",
                    ),
                );
                let selected =
                    selected_lighting_keys(&self.selection).filter(|ids| !ids.is_empty());
                let label = lang.text("Paint in draft", "Pintar en borrador");
                let label = if self.selection.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label} ({})", self.selection.len())
                };
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new(label))
                    .clicked()
                {
                    paint = Some(self.brush);
                }
                if ui
                    .add_enabled(
                        selected.is_some(),
                        egui::Button::new(lang.text("Use base color", "Usar color general")),
                    )
                    .clicked()
                {
                    paint = Some(base_color);
                }
                keyboard::clear_selection(ui, lang, &mut self.selection);
                selected
            })
            .inner;
        if base_changed || paint.is_some() {
            self.preview_saved = false;
            assign_overlay_colors(
                layers,
                current,
                selected.as_deref().unwrap_or(&[]),
                paint,
                base_changed,
            );
        }
        let previous_count = self.selection.len();
        self.show_keyboard_preview(ui, lang, layers, current, Some(&paintable), accent);
        if self.selection.len() != previous_count {
            ui.ctx().request_repaint();
        }
        ui.weak(match lang {
            Language::English => {
                format!("{} of {MAX_STATIC_LAYERS} color layers used", layers.len())
            }
            Language::Spanish => format!(
                "{} de {MAX_STATIC_LAYERS} capas de color en uso",
                layers.len()
            ),
        });
        if layers.len() > MAX_STATIC_LAYERS {
            ui.colored_label(ui.visuals().warn_fg_color, lang.text(
                "Choose a color group and repaint it with an existing color to free a layer before saving.",
                "Selecciona un grupo de color y píntalo con un color existente para liberar una capa antes de guardar.",
            ));
        }
    }

    fn edit_existing_layer(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        layers: &mut [StaticLightingLayer],
    ) {
        if self.layer >= layers.len() {
            self.layer = 0;
        }
        let mut next = self.layer;
        ui.horizontal_wrapped(|ui| {
            for (index, layer) in layers.iter().enumerate() {
                let [r, g, b] = layer.rgb;
                let text = if layer.key_ids.len() == 87 {
                    lang.text("Base color", "Color general").to_owned()
                } else {
                    format!("{} {}", lang.text("Layer", "Capa"), index + 1)
                };
                if ui
                    .selectable_label(
                        index == self.layer,
                        format!("{text} · #{r:02X}{g:02X}{b:02X}"),
                    )
                    .clicked()
                {
                    next = index;
                }
            }
        });
        if next != self.layer {
            self.layer = next;
            self.selection.clear();
        }
        let Some(layer) = layers.get_mut(self.layer) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let color = ui.label(lang.text("Layer color", "Color de la capa"));
            color_control::srgb(ui, lang, color.id, &mut layer.rgb);
            let keys = layer.key_ids.len();
            if keys != 87 {
                if ui
                    .button(lang.text("Select layer keys", "Seleccionar teclas de la capa"))
                    .clicked()
                {
                    self.selection = keyboard::rgb_preview_keys(Layout::IsoEs, lang)
                        .into_iter()
                        .filter(|&usage| {
                            iso_lighting_key_id(usage).is_some_and(|id| layer.key_ids.contains(&id))
                        })
                        .collect();
                    ui.ctx().request_repaint();
                }
                let selection = selected_lighting_keys(&self.selection);
                let matching_count = selection.as_ref().is_some_and(|ids| ids.len() == keys);
                if ui
                    .add_enabled(
                        matching_count,
                        egui::Button::new(lang.text(
                            "Move layer to selected keys",
                            "Mover capa a las teclas seleccionadas",
                        )),
                    )
                    .clicked()
                    && let Some(selection) = selection
                    && !selection.iter().all(|key| layer.key_ids.contains(key))
                {
                    layer.key_ids = selection;
                }
                ui.weak(match lang {
                    Language::English => format!("Select {keys} keys to move this color."),
                    Language::Spanish => format!("Selecciona {keys} teclas para mover este color."),
                });
            }
        });
    }
}

fn assign_overlay_colors(
    layers: &mut Vec<StaticLightingLayer>,
    current: &[StaticLightingLayer],
    selected: &[u8],
    paint: Option<[u8; 3]>,
    base_changed: bool,
) {
    let Some(base) = layers.pop() else { return };
    let mut by_key = static_key_colors(layers);
    let mut changed = base_changed;
    if let Some(color) = paint {
        for &id in selected {
            changed |= if color == base.rgb {
                by_key.remove(&id).is_some()
            } else {
                by_key.insert(id, color) != Some(color)
            };
        }
    }
    if !changed {
        layers.push(base);
        return;
    }
    let mut by_color = BTreeMap::<_, Vec<_>>::new();
    for (id, color) in by_key {
        by_color.entry(color).or_default().push(id);
    }
    layers.clear();
    layers.extend(by_color.into_iter().map(|(rgb, key_ids)| {
        current[..current.len() - 1]
            .iter()
            .find(|layer| {
                layer.rgb == rgb
                    && layer.key_ids.len() == key_ids.len()
                    && layer.key_ids.iter().all(|id| key_ids.contains(id))
            })
            .cloned()
            .unwrap_or(StaticLightingLayer {
                resource: 0,
                rgb,
                key_ids,
            })
    }));
    layers.sort_by_key(|layer| {
        current
            .iter()
            .position(|old| old.resource == layer.resource)
            .unwrap_or(current.len())
    });
    layers.push(base);
}

fn static_key_colors(layers: &[StaticLightingLayer]) -> BTreeMap<u8, [u8; 3]> {
    layers
        .iter()
        .rev()
        .flat_map(|layer| layer.key_ids.iter().map(|&id| (id, layer.rgb)))
        .collect()
}

type ColorTransition = (Option<[u8; 3]>, Option<[u8; 3]>);

#[derive(Default)]
struct AffectedLights {
    names: Vec<&'static str>,
    unmapped: usize,
}

impl AffectedLights {
    fn label(&self, lang: Language) -> String {
        let mut names = self.names.join(", ");
        if self.unmapped > 0 {
            if !names.is_empty() {
                names.push_str(" · ");
            }
            names.push_str(&format!(
                "{} ({})",
                lang.text("Other lights", "Otras luces"),
                self.unmapped,
            ));
        }
        names
    }
}

fn static_color_changes(
    lang: Language,
    original: &[StaticLightingLayer],
    draft: &[StaticLightingLayer],
) -> BTreeMap<ColorTransition, AffectedLights> {
    let original = static_key_colors(original);
    let draft = static_key_colors(draft);
    let mut remaining: BTreeSet<_> = original.keys().chain(draft.keys()).copied().collect();
    let mut changes = BTreeMap::<_, AffectedLights>::new();
    let changed_color = |id| {
        let transition = (original.get(&id).copied(), draft.get(&id).copied());
        (transition.0 != transition.1).then_some(transition)
    };
    for (usage, name) in keyboard::named_keys(Layout::IsoEs, lang) {
        if let Some(id) = iso_lighting_key_id(usage)
            && remaining.remove(&id)
            && let Some(transition) = changed_color(id)
        {
            changes.entry(transition).or_default().names.push(name);
        }
    }
    for transition in remaining.into_iter().filter_map(changed_color) {
        changes.entry(transition).or_default().unmapped += 1;
    }
    changes
}

fn compared_color(ui: &mut egui::Ui, lang: Language, label: &str, color: Option<[u8; 3]>) {
    ui.horizontal_wrapped(|ui| {
        ui.weak(label);
        if let Some([r, g, b]) = color {
            let (swatch, _) = ui.allocate_exact_size(egui::Vec2::splat(12.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(swatch, 2, egui::Color32::from_rgb(r, g, b));
            ui.monospace(crate::color_control::format_hex([r, g, b]));
        } else {
            ui.label(lang.text("No static color", "Sin color estático"));
        }
    });
}

fn selected_lighting_keys(selection: &BTreeSet<u16>) -> Option<Vec<u8>> {
    selection
        .iter()
        .map(|&usage| iso_lighting_key_id(usage))
        .collect()
}

fn preview_static_layers(layers: &[StaticLightingLayer], lang: Language) -> RgbPreview {
    let keys = keyboard::named_keys(Layout::IsoEs, lang);
    let mut preview = RgbPreview {
        brightness: 100,
        ..Default::default()
    };
    for layer in layers.iter().rev() {
        if layer.key_ids.len() == 87 {
            preview.color = layer.rgb;
            preview.overrides.clear();
        } else {
            preview
                .overrides
                .extend(keys.iter().filter_map(|&(usage, _)| {
                    let id = iso_lighting_key_id(usage)?;
                    layer.key_ids.contains(&id).then_some((usage, layer.rgb))
                }));
        }
    }
    preview
}

pub(super) fn show(ui: &mut egui::Ui, lang: Language, lighting: &StoredLighting) {
    ui.add_space(6.0);
    if lighting.layers.is_empty() {
        ui.weak(lang.text(
            "No saved effects in this slot.",
            "Esta ranura no tiene efectos guardados.",
        ));
        return;
    }
    let keys = keyboard::named_keys(Layout::IsoEs, lang);
    for (index, layer) in lighting.layers.iter().enumerate() {
        ui.horizontal_wrapped(|ui| {
            if lighting.layers.len() > 1 {
                ui.weak(format!("{} {}", lang.text("Layer", "Capa"), index + 1));
            }
            if layer.effect == LightingEffect::Unknown {
                ui.label(format!(
                    "{} 0x{:04X}",
                    lang.text("Unknown effect", "Efecto desconocido"),
                    layer.effect_code
                ));
            } else {
                ui.strong(effect_name(lang, layer.effect));
            }
            if let Some(parameters) = &layer.parameters {
                if let Some(speed) = match parameters.speed {
                    3 => Some(lang.text("Slow", "Lenta")),
                    4 => Some(lang.text("Medium", "Media")),
                    5 => Some(lang.text("Fast", "Rápida")),
                    _ => None,
                } {
                    ui.label(format!("{} {speed}", lang.text("Speed", "Velocidad")));
                }
                if let Some(direction) = direction_name(lang, parameters.direction) {
                    ui.label(direction);
                }
                if parameters.flags & 2 != 0 {
                    ui.label(lang.text("Random colors", "Colores aleatorios"));
                }
                for &[r, g, b, _] in &parameters.colors {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, 3.0, egui::Color32::from_rgb(r, g, b));
                    ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
                }
                let count = parameters.key_ids.len();
                if count > 0 {
                    ui.weak(format!(
                        "{count} {}",
                        match count {
                            1 => lang.text("lighting position", "posición de iluminación"),
                            _ => lang.text("lighting positions", "posiciones de iluminación"),
                        }
                    ));
                    if count <= 12 {
                        let names = parameters
                            .key_ids
                            .iter()
                            .filter_map(|&id| {
                                // The ISO static capture confirms the standard letter and digit usages.
                                if matches!(id, 0x04..=0x27) {
                                    keys.iter().find_map(|&(usage, label)| {
                                        (usage == u16::from(id)).then_some(label)
                                    })
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>();
                        if names.len() == count {
                            ui.label(names.join(", "));
                        }
                    }
                }
            }
        });
    }
}

pub(super) fn direction_name(lang: Language, code: u8) -> Option<&'static str> {
    Some(match code {
        1 => lang.text("Top to bottom", "De arriba abajo"),
        2 => lang.text("Bottom to top", "De abajo arriba"),
        4 => lang.text("Left to right", "De izquierda a derecha"),
        5 => lang.text("Right to left", "De derecha a izquierda"),
        6 => lang.text("Clockwise", "Sentido horario"),
        7 => lang.text("Counterclockwise", "Sentido antihorario"),
        8 => lang.text("Toward the center", "Hacia el centro"),
        9 => lang.text("From the center", "Desde el centro"),
        _ => return None,
    })
}

pub(super) fn effect_name(lang: Language, effect: LightingEffect) -> &'static str {
    match effect {
        LightingEffect::SpiralRainbow => lang.text("Spiral Rainbow", "Arcoíris en espiral"),
        LightingEffect::ColorWave => lang.text("Color Wave", "Ola de color"),
        LightingEffect::Visor => "Visor",
        LightingEffect::Rain => lang.text("Rain", "Lluvia"),
        LightingEffect::TypeRipple => lang.text("Typing Ripple", "Onda al escribir"),
        LightingEffect::TypeGradient => lang.text("Per-key Typing", "Efecto por pulsación"),
        LightingEffect::RainbowWave => lang.text("Rainbow Wave", "Ola arcoíris"),
        LightingEffect::ColorShift => lang.text("Color Shift", "Cambio de color"),
        LightingEffect::ColorPulse => lang.text("Color Pulse", "Pulso de color"),
        LightingEffect::Static => lang.text("Static Color", "Color estático"),
        LightingEffect::Solid => lang.text("Solid Color", "Color uniforme"),
        LightingEffect::Gradient => lang.text("Gradient", "Degradado"),
        LightingEffect::Ripple => lang.text("Ripple", "Onda expansiva"),
        LightingEffect::Wave => lang.text("Wave", "Ola"),
        LightingEffect::Horizon => lang.text("Horizon", "Horizonte"),
        LightingEffect::Watercolor => lang.text("Watercolor", "Acuarela"),
        LightingEffect::Type => lang.text("Typing", "Escritura"),
        LightingEffect::RainbowLighting => lang.text("Rainbow", "Arcoíris"),
        LightingEffect::Unknown => lang.text("Unknown effect", "Efecto desconocido"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_color_picker_displays_the_saved_color_while_editing_the_draft() {
        let context = egui::Context::default();
        let saved = [212, 41, 142];
        let mut proposed = saved;
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    base_color_control(ui, Language::Spanish, saved, &mut proposed);
                },
            );
            output.textures_delta.clear();
            (output.shapes, proposed)
        };
        let text_position = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let (initial, rgb) = render(Vec::new());
        assert_eq!(rgb, saved);
        let pos = text_position(&initial, "#D4298E").unwrap();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![
            egui::Event::PointerMoved(pos),
            press(true),
            press(false),
        ]);
        let (draft, rgb) = render(vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Paste("#1269D4".into()),
        ]);
        assert_eq!(rgb, [18, 105, 212]);
        assert!(text_position(&draft, "Color guardado #D4298E").is_some());
    }

    #[test]
    fn save_actions_allow_discard_while_offline_and_lock_both_actions_during_write() {
        let ctx = egui::Context::default();
        let render = |block, saving, position: Option<egui::Pos2>| {
            let events = position.map_or_else(Vec::new, |pos| {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            });
            let mut action = (false, false);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| action = save_actions(ui, "Guardar iluminación", "Descartar", block, saving),
            );
            output.textures_delta.clear();
            (output, action)
        };
        let reconnect = Some("Reconecta el teclado para guardar.");
        let (offline, _) = render(reconnect, false, None);
        let locate = |label| {
            offline
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect(label)
        };
        let save = Some(locate("Guardar iluminación"));
        let discard = Some(locate("Descartar"));
        assert_eq!(render(reconnect, false, save).1, (false, false));
        assert_eq!(render(reconnect, false, discard).1, (false, true));
        assert_eq!(render(None, true, discard).1, (false, false));
        assert_eq!(render(None, true, save).1, (false, false));
        render(None, false, None);
        assert_eq!(render(None, false, save).1, (true, false));
    }

    #[test]
    fn painting_a_group_drafts_colors_for_its_mapped_keys_only() {
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut editor = OnboardLightingEditor {
            selection: BTreeSet::from([0x08]),
            ..Default::default()
        };
        let saved = vec![StaticLightingLayer {
            resource: 0x6d91,
            rgb: [18, 105, 212],
            key_ids: vec![0x04, 0x07, 0x08, 0x16, 0x1a],
        }];
        let mut layers = saved.clone();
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
                |ui| {
                    editor.paint_keys(
                        ui,
                        Language::English,
                        &mut layers,
                        &saved,
                        egui::Color32::BLUE,
                    )
                },
            );
            output.textures_delta.clear();
            (output, layers.clone())
        };
        let locate = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect(label)
        };
        let (initial, _) = render(None);
        render(Some(locate(&initial, "Select keys…")));
        let (menu, _) = render(None);
        let (ready, after_selection) = render(Some(locate(&menu, "WASD (4)")));
        assert_eq!(after_selection, saved);
        let (draft, after_painting) = render(Some(locate(&ready, "Paint in draft (4)")));
        assert_eq!(after_painting[0].rgb, [255; 3]);
        assert_eq!(after_painting[0].key_ids, [0x04, 0x07, 0x16, 0x1a]);
        assert_eq!(after_painting[1], saved[0]);
        locate(&draft, "Save lighting to write the draft to the keyboard.");
    }

    #[test]
    fn saved_preview_switches_the_displayed_key_color_without_clearing_selection() {
        let lang = Language::Spanish;
        let ctx = egui::Context::default();
        let mut editor = OnboardLightingEditor {
            selection: BTreeSet::from([0x08]),
            ..Default::default()
        };
        let saved = [StaticLightingLayer {
            resource: 0x6d91,
            rgb: [18, 105, 212],
            key_ids: vec![0x08],
        }];
        let mut draft = saved.clone();
        draft[0].rgb = [212, 41, 142];
        let paintable = editor.selection.clone();
        let mut render = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_keyboard_preview(
                        ui,
                        lang,
                        &draft,
                        &saved,
                        Some(&paintable),
                        egui::Color32::BLUE,
                    );
                },
            );
            output.textures_delta.clear();
            output
        };
        let uses_color = |output: &egui::FullOutput, [r, g, b]: [u8; 3]| {
            output.shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Rect(rect) if rect.fill == egui::Color32::from_rgb(r, g, b))
            })
        };
        let initial = render(Vec::new());
        assert!(uses_color(&initial, draft[0].rgb));
        let pos = initial
            .shapes
            .iter()
            .find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == "Guardada" => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("The preview has a saved-view selector");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let compared = render(vec![
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
        ]);
        assert!(uses_color(&compared, saved[0].rgb));
        assert!(!uses_color(&compared, draft[0].rgb));
        assert_eq!(editor.selection, paintable);
    }

    #[test]
    fn paints_selected_keys_together_and_repainting_preserves_the_base() {
        let blue = [18, 105, 212];
        let white = [255; 3];
        let magenta = [212, 41, 142];
        let original = StaticLightingLayer {
            resource: 0x6d91,
            rgb: blue,
            key_ids: vec![0x08, 0x21, 0x1a],
        };
        let mut layers = vec![original.clone()];
        let current = [original.clone()];
        let selected = selected_lighting_keys(&BTreeSet::from([0x08, 0x21])).unwrap();
        assert_eq!(selected, [0x08, 0x21]);
        assign_overlay_colors(&mut layers, &current, &selected, Some(white), false);
        assert_eq!(layers[0].key_ids, [0x08, 0x21]);
        assert_eq!(layers[0].rgb, white);
        assert_eq!(layers[1], original);
        assign_overlay_colors(&mut layers, &current, &[0x21], Some(magenta), false);
        assert!(
            layers
                .iter()
                .any(|layer| layer.key_ids == [0x08] && layer.rgb == white)
        );
        assert!(
            layers
                .iter()
                .any(|layer| layer.key_ids == [0x21] && layer.rgb == magenta)
        );
        assign_overlay_colors(&mut layers, &current, &selected, Some(blue), false);
        assert_eq!(layers, [original]);
    }

    #[test]
    fn repaint_reuses_unchanged_layers_and_restores_the_original_draft_when_reverted() {
        let blue = [18, 105, 212];
        let white = [255; 3];
        let magenta = [212, 41, 142];
        let current = vec![
            StaticLightingLayer {
                resource: 0x7ffb,
                rgb: white,
                key_ids: vec![0x21, 0x08],
            },
            StaticLightingLayer {
                resource: 0x7ffa,
                rgb: magenta,
                key_ids: vec![0x1a],
            },
            StaticLightingLayer {
                resource: 0x6d91,
                rgb: blue,
                key_ids: vec![0x08, 0x21, 0x1a],
            },
        ];
        let mut layers = current.clone();
        assign_overlay_colors(&mut layers, &current, &[0x08], Some(white), false);
        assert_eq!(layers, current);

        assign_overlay_colors(&mut layers, &current, &[0x08], Some(blue), false);
        assert_eq!(layers[0], current[1]);
        assert_eq!(layers[1].resource, 0);
        assert_eq!(layers[1].key_ids, [0x21]);
        assert_eq!(layers[2], current[2]);

        assign_overlay_colors(&mut layers, &current, &[0x08], Some(white), false);
        assert_eq!(layers, current);
    }
}
#[test]
fn static_color_review_groups_visible_changes_and_respects_overlays() {
    let magenta = [212, 41, 142];
    let blue = [18, 105, 212];
    let white = [255; 3];
    let saved = [
        StaticLightingLayer {
            resource: 2,
            rgb: blue,
            key_ids: vec![0x08],
        },
        StaticLightingLayer {
            resource: 1,
            rgb: magenta,
            key_ids: vec![0x04, 0x07, 0x08, 0xf0],
        },
    ];
    let draft = [
        saved[0].clone(),
        StaticLightingLayer {
            resource: 0,
            rgb: white,
            key_ids: vec![0x04, 0x07],
        },
        saved[1].clone(),
    ];
    let changes = static_color_changes(Language::English, &saved, &draft);
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[&(Some(magenta), Some(white))].label(Language::English),
        "A, D"
    );

    let mut next = draft;
    next[2].rgb = blue;
    let changes = static_color_changes(Language::Spanish, &saved, &next);
    assert_eq!(changes.len(), 2);
    assert_eq!(
        changes[&(Some(magenta), Some(blue))].label(Language::Spanish),
        "Otras luces (1)"
    );
}

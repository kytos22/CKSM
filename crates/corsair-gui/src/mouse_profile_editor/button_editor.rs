use super::preserves_left_click;
use crate::{
    keyboard,
    language::Language,
    performance_ui::settings_card,
    peripherals::{
        ButtonAction, ButtonLayer, MacroChord, MouseOnboardSettings, MouseOnboardValues,
        position_label,
    },
};
use corsair_profiles::Layout;
use eframe::egui;

pub(super) struct ButtonEditor {
    layer: ButtonLayer,
    button: usize,
    macro_editor: Option<MacroEditor>,
}

impl Default for ButtonEditor {
    fn default() -> Self {
        Self {
            layer: ButtonLayer::Primary,
            button: 0,
            macro_editor: None,
        }
    }
}

impl ButtonEditor {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseOnboardSettings,
        values: &mut MouseOnboardValues,
        editable: bool,
    ) {
        let can_click = preserves_left_click(&profile.values, values);
        let Some((stored, draft)) = profile.values.buttons.as_ref().zip(values.buttons.as_mut())
        else {
            return;
        };
        let g_shift = !draft.bindings(ButtonLayer::GShift).is_empty();
        if !g_shift {
            self.layer = ButtonLayer::Primary;
        }
        settings_card(ui, |ui| {
            ui.heading(lang.text("Button assignments", "Asignaciones de botones"));
            if g_shift {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.layer,
                        ButtonLayer::Primary,
                        lang.text("Primary layer", "Capa principal"),
                    );
                    ui.selectable_value(&mut self.layer, ButtonLayer::GShift, "G-Shift");
                });
            }
            let bindings = draft.bindings(self.layer);
            if bindings.is_empty() {
                return;
            }
            let count = bindings.len();
            self.button = self.button.min(count - 1);
            ui.add_space(6.0);
            let layer = self.layer;
            let rows: Vec<_> = bindings
                .iter()
                .enumerate()
                .filter_map(|(index, binding)| {
                    let name = position_label(index, lang)?;
                    let assignment = if draft.draft_macro(layer, index).is_some() {
                        lang.text("Macro draft", "Borrador de macro").to_owned()
                    } else if binding.is_macro() {
                        lang.text("Stored macro", "Macro guardada").to_owned()
                    } else {
                        binding.label(lang)
                    };
                    let label = format!("{name} · {assignment}");
                    let saved = stored
                        .bindings(layer)
                        .get(index)
                        .filter(|original| *original != binding)
                        .map(|original| {
                            format!(
                                "{} · {}",
                                lang.text("Saved", "Guardado"),
                                original.label(lang)
                            )
                        });
                    Some((index, label, saved))
                })
                .collect();
            let list = |ui: &mut egui::Ui, selected: &mut usize| {
                ui.weak(lang.text("Choose a physical button", "Elige un botón físico"));
                for (index, label, saved) in &rows {
                    let response = ui.selectable_value(selected, *index, label);
                    if let Some(saved) = saved {
                        response.on_hover_text(saved);
                    }
                }
            };
            let macro_editor = &mut self.macro_editor;
            let mut action_controls = |ui: &mut egui::Ui, index| {
                let Some(name) = position_label(index, lang) else {
                    return;
                };
                let Some((&binding, &original)) = draft
                    .bindings(layer)
                    .get(index)
                    .zip(stored.bindings(layer).get(index))
                else {
                    return;
                };
                ui.add_space(6.0);
                ui.separator();
                ui.push_id((layer as u8, index), |ui| {
                    ui.strong(name);
                    let macro_draft = draft.draft_macro(layer, index);
                    let mut chosen = binding.action().filter(|_| macro_draft.is_none());
                    ui.add_enabled_ui(editable, |ui| {
                        let label = ui.label(lang.text("Action", "Acción"));
                        let shortcut = match binding
                            .action()
                            .filter(|action| matches!(action, ButtonAction::Keyboard { .. }))
                            .or_else(|| original.action())
                        {
                            Some(action @ ButtonAction::Keyboard { .. }) => action,
                            _ => ButtonAction::Keyboard {
                                key: 0x04,
                                modifiers: 0,
                            },
                        };
                        egui::ComboBox::from_id_salt("mouse-button-action")
                            .width(220.0)
                            .height(230.0)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .selected_text(if macro_draft.is_some() {
                                lang.text("Macro draft", "Borrador de macro").to_owned()
                            } else if binding.is_macro() {
                                lang.text("Stored macro", "Macro guardada").to_owned()
                            } else {
                                binding.label(lang)
                            })
                            .show_ui(ui, |ui| {
                                let choices = ButtonAction::choices(
                                    layer,
                                    g_shift,
                                    profile.multiple_profiles,
                                );
                                let choices = [shortcut]
                                    .into_iter()
                                    .chain(choices)
                                    .map(|action| (Some(action), action.label(lang)));
                                search_choices(ui, lang, &mut chosen, choices);
                            })
                            .response
                            .labelled_by(label.id);
                        if let Some(ButtonAction::Keyboard { key, modifiers }) = &mut chosen {
                            let keys = shortcut_keys(lang);
                            shortcut_fields(ui, lang, label.id, key, modifiers, &keys);
                        }
                    });
                    if let Some(action) = chosen
                        .filter(|&action| macro_draft.is_some() || Some(action) != binding.action())
                        && let Err(error) = draft.set(layer, index, action)
                    {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    let macro_draft = draft.draft_macro(layer, index);
                    if profile.macro_storage
                        && ui
                            .add_enabled(
                                editable,
                                egui::Button::new(if macro_draft.is_some() {
                                    lang.text("Edit macro draft…", "Editar borrador de macro…")
                                } else {
                                    lang.text("Create macro…", "Crear macro…")
                                }),
                            )
                            .clicked()
                    {
                        *macro_editor = Some(MacroEditor {
                            sector: profile.sector,
                            layer,
                            button: index,
                            steps: macro_draft
                                .map_or_else(|| vec![MacroEditor::NEW_STEP], <[_]>::to_vec),
                            selected: 0,
                        });
                    }
                    if original != draft.bindings(layer)[index] || macro_draft.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!(
                                "{} · {}",
                                lang.text("Saved", "Guardado"),
                                original.label(lang)
                            ));
                            if ui
                                .add_enabled(
                                    editable,
                                    egui::Button::new(lang.text("Revert", "Revertir")).small(),
                                )
                                .clicked()
                            {
                                draft.restore(layer, index, stored);
                            }
                        });
                    }
                    if original.is_macro() {
                        ui.collapsing(
                            lang.text("Stored macro sequence", "Secuencia de la macro guardada"),
                            |ui| {
                                if let Some(steps) = profile.stored_macro(original) {
                                    egui::ScrollArea::vertical()
                                        .max_height(240.0)
                                        .show(ui, |ui| {
                                            for (index, step) in steps.iter().enumerate() {
                                                ui.label(format!(
                                                    "{}. {}",
                                                    index + 1,
                                                    step.label(lang)
                                                ));
                                            }
                                        });
                                } else {
                                    ui.weak(lang.text(
                                        "The stored sequence could not be decoded.",
                                        "No se pudo interpretar la secuencia guardada.",
                                    ));
                                    ui.monospace(original.label(lang));
                                }
                            },
                        );
                    }
                });
            };
            if ui.available_width() >= 495.0 {
                ui.horizontal_top(|ui| {
                    mouse_diagram(ui, lang, count, &mut self.button);
                    ui.vertical(|ui| {
                        list(ui, &mut self.button);
                        action_controls(ui, self.button);
                    });
                });
            } else {
                mouse_diagram(ui, lang, count, &mut self.button);
                list(ui, &mut self.button);
                action_controls(ui, self.button);
            }
            if !can_click {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    lang.text(
                        "Assign Left click to at least one button in the primary layer.",
                        "Asigna Clic izquierdo a un botón de la capa principal.",
                    ),
                );
            }
        });
        if self
            .macro_editor
            .as_ref()
            .is_some_and(|editor| editor.sector != profile.sector)
        {
            self.macro_editor = None;
        }
        if let Some(editor) = &mut self.macro_editor {
            let (stage, close) = editor.show(ui, lang, editable && profile.macro_storage);
            if stage
                && let Err(error) =
                    draft.set_macro(editor.layer, editor.button, editor.steps.clone())
            {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if close || stage {
                self.macro_editor = None;
                ui.ctx().request_repaint();
            }
        }
    }
}

struct MacroEditor {
    sector: u16,
    layer: ButtonLayer,
    button: usize,
    steps: Vec<MacroChord>,
    selected: usize,
}

impl MacroEditor {
    const NEW_STEP: MacroChord = MacroChord {
        key: 0x04,
        modifiers: 0,
        delay_ms: 0,
    };

    fn show(&mut self, ui: &mut egui::Ui, lang: Language, editable: bool) -> (bool, bool) {
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let area = egui::Modal::new(egui::Id::unique("logitech-macro-editor")).show(ctx, |ui| {
            ui.set_width((viewport.width() - 48.0).clamp(280.0, 575.0));
            ui.heading(lang.text("Onboard macro", "Macro integrada"));
            let layer = match self.layer {
                ButtonLayer::Primary => lang.text("Primary layer", "Capa principal"),
                ButtonLayer::GShift => "G-Shift",
            };
            ui.weak(match lang {
                Language::English => format!(
                    "Profile {} · {layer} · {}",
                    self.sector,
                    position_label(self.button, lang).unwrap_or_default()
                ),
                Language::Spanish => format!(
                    "Perfil {} · {layer} · {}",
                    self.sector,
                    position_label(self.button, lang).unwrap_or_default()
                ),
            });
            egui::ScrollArea::vertical()
                .max_height((viewport.height() * 0.26).clamp(70.0, 190.0))
                .show(ui, |ui| {
                    for (index, step) in self.steps.iter().enumerate() {
                        let label = if step.delay_ms == 0 {
                            format!("{}. {}", index + 1, step.label(lang))
                        } else {
                            format!("{}. {} ms · {}", index + 1, step.delay_ms, step.label(lang))
                        };
                        ui.selectable_value(&mut self.selected, index, label);
                    }
                });
            ui.separator();
            ui.add_enabled_ui(editable, |ui| {
                let id = ui.scope_id().with(("macro-step", self.selected));
                let step = &mut self.steps[self.selected];
                shortcut_fields(
                    ui,
                    lang,
                    id,
                    &mut step.key,
                    &mut step.modifiers,
                    &shortcut_keys(lang),
                );
                ui.horizontal_wrapped(|ui| {
                    let label =
                        ui.label(lang.text("Wait before this step", "Espera antes de este paso"));
                    ui.add(
                        egui::DragValue::new(&mut step.delay_ms)
                            .range(0..=65535)
                            .suffix(" ms"),
                    )
                    .labelled_by(label.id);
                });
                ui.horizontal_wrapped(|ui| {
                    let space = MacroChord::encoded_len(&self.steps) + 6 <= MacroChord::MAX_BYTES;
                    if ui
                        .add_enabled(
                            space,
                            egui::Button::new(lang.text("Add step", "Añadir paso")),
                        )
                        .clicked()
                    {
                        self.steps.push(Self::NEW_STEP);
                        self.selected = self.steps.len() - 1;
                    }
                    if ui
                        .add_enabled(
                            self.selected > 0,
                            egui::Button::new(lang.text("Move up", "Subir")),
                        )
                        .clicked()
                    {
                        self.steps.swap(self.selected, self.selected - 1);
                        self.selected -= 1;
                    }
                    if ui
                        .add_enabled(
                            self.selected + 1 < self.steps.len(),
                            egui::Button::new(lang.text("Move down", "Bajar")),
                        )
                        .clicked()
                    {
                        self.steps.swap(self.selected, self.selected + 1);
                        self.selected += 1;
                    }
                    if ui
                        .add_enabled(
                            self.steps.len() > 1,
                            egui::Button::new(lang.text("Remove step", "Quitar paso")),
                        )
                        .clicked()
                    {
                        self.steps.remove(self.selected);
                        self.selected = self.selected.min(self.steps.len() - 1);
                    }
                });
            });
            let fits = MacroChord::encoded_len(&self.steps) <= MacroChord::MAX_BYTES;
            if !fits {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    lang.text(
                        "This sequence is too long for onboard memory.",
                        "La secuencia es demasiado larga para la memoria integrada.",
                    ),
                );
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let stage = ui
                    .add_enabled(
                        editable && fits,
                        egui::Button::new(
                            lang.text("Add to profile draft", "Añadir al borrador del perfil"),
                        )
                        .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                let cancel = ui.button(lang.text("Cancel", "Cancelar")).clicked();
                (stage, cancel)
            })
            .inner
        });
        (area.inner.0, area.inner.1 || area.should_close())
    }
}

fn mouse_diagram(ui: &mut egui::Ui, lang: Language, count: usize, selected: &mut usize) {
    use egui::{Rect, Sense, StrokeKind, vec2};

    let (canvas, _) = ui.allocate_exact_size(vec2(165.0, 196.0), Sense::hover());
    let visuals = ui.visuals();
    let body = Rect::from_min_size(canvas.min + vec2(37.0, 4.0), vec2(116.0, 184.0));
    ui.painter().rect(
        body,
        52,
        visuals.extreme_bg_color,
        visuals.widgets.inactive.bg_stroke,
        StrokeKind::Inside,
    );
    let buttons = [
        (vec2(48.0, 27.0), vec2(34.0, 57.0)),
        (vec2(108.0, 27.0), vec2(34.0, 57.0)),
        (vec2(87.0, 42.0), vec2(16.0, 32.0)),
        (vec2(18.0, 105.0), vec2(23.0, 26.0)),
        (vec2(18.0, 69.0), vec2(23.0, 26.0)),
    ];
    for (index, (position, size)) in buttons.into_iter().take(count).enumerate() {
        let rect = Rect::from_min_size(canvas.min + position, size);
        let response = ui.interact(
            rect,
            ui.scope_id().with(("mouse-diagram", index)),
            Sense::click(),
        );
        if response.clicked() {
            *selected = index;
            ui.ctx().request_repaint();
        }
        let name = position_label(index, lang).expect("The diagram has five named positions");
        let active = *selected == index;
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name)
        });
        let style = ui.style().interact(&response);
        let (fill, stroke) = if active {
            (visuals.selection.bg_fill, visuals.selection.stroke)
        } else {
            (style.bg_fill, style.bg_stroke)
        };
        ui.painter().rect(rect, 7, fill, stroke, StrokeKind::Inside);
        response.on_hover_text(name);
    }
}

fn search_choices<'a, T: PartialEq>(
    ui: &mut egui::Ui,
    lang: Language,
    value: &mut T,
    entries: impl Iterator<Item = (T, &'a str)>,
) {
    let id = ui.scope_id().with("choice-filter");
    let mut query = ui
        .data_mut(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    let filter = keyboard::search_field(ui, lang, &mut query);
    ui.separator();
    let mut matches = false;
    for (choice, label) in entries {
        if keyboard::search_text(label).contains(&filter) {
            matches = true;
            if ui.selectable_value(value, choice, label).clicked() {
                query.clear();
                ui.close();
            }
        }
    }
    if !matches {
        ui.weak(lang.text("No matches", "Sin coincidencias"));
    }
    ui.data_mut(|data| data.insert_temp(id, query));
}

fn shortcut_keys(lang: Language) -> Vec<(u8, String)> {
    let layout = match lang {
        Language::English => Layout::Ansi,
        Language::Spanish => Layout::IsoEs,
    };
    keyboard::named_keys(layout, lang)
        .into_iter()
        .filter_map(|(usage, name)| {
            let key = u8::try_from(usage).ok()?;
            ButtonAction::supports_key(key).then_some((key, String::from(name)))
        })
        .chain((0x68..=0x73).map(|key| (key, format!("F{}", key - 0x68 + 13))))
        .collect()
}

fn shortcut_fields(
    ui: &mut egui::Ui,
    lang: Language,
    row: egui::Id,
    key: &mut u8,
    modifiers: &mut u8,
    keys: &[(u8, String)],
) {
    let selected = keys
        .iter()
        .find(|(code, _)| code == key)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| format!("HID 0x{key:02X}"));
    let label = ui.label(lang.text("Key", "Tecla"));
    egui::ComboBox::from_id_salt(row.with("key"))
        .width(125.0)
        .height(230.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            let entries = keys.iter().map(|(code, name)| (*code, name.as_str()));
            search_choices(ui, lang, key, entries);
        })
        .response
        .labelled_by(label.id)
        .on_hover_text(lang.text(
            "The mouse sends the physical key. Your Windows keyboard layout determines the character.",
            "El ratón envía la posición física. La distribución de Windows determina el carácter.",
        ));
    for (offset, labels) in [
        (0, ["Ctrl", lang.text("Shift", "Mayús"), "Alt", "Win"]),
        (
            4,
            [
                lang.text("Ctrl R", "Ctrl der."),
                lang.text("Shift R", "Mayús der."),
                lang.text("Alt R", "Alt der."),
                lang.text("Win R", "Win der."),
            ],
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            for (index, label) in labels.into_iter().enumerate() {
                let bit = 1 << (offset + index);
                let mut selected = *modifiers & bit != 0;
                if ui.checkbox(&mut selected, label).changed() {
                    if selected {
                        *modifiers |= bit;
                    } else {
                        *modifiers &= !bit;
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_diagram_selects_the_reported_physical_positions() {
        let context = egui::Context::default();
        let mut selected = 0;
        let mut render = |count, pos: Option<egui::Pos2>| {
            let events = pos.map_or_else(Vec::new, |pos| {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            });
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| mouse_diagram(ui, Language::Spanish, count, &mut selected),
            );
            output.textures_delta.clear();
            (output, selected)
        };
        let (initial, _) = render(5, None);
        let origin = initial
            .shapes
            .iter()
            .find_map(|clip| match &clip.shape {
                egui::Shape::Rect(rect) if rect.rect.size() == egui::vec2(116.0, 184.0) => {
                    Some(rect.rect.min - egui::vec2(37.0, 4.0))
                }
                _ => None,
            })
            .expect("The diagram has a mouse body");
        for (index, point) in [
            (1, egui::vec2(125.0, 55.0)),
            (2, egui::vec2(95.0, 58.0)),
            (3, egui::vec2(29.0, 118.0)),
            (4, egui::vec2(29.0, 82.0)),
            (0, egui::vec2(65.0, 55.0)),
        ] {
            assert_eq!(render(5, Some(origin + point)).1, index);
        }
        render(4, None);
        assert_eq!(render(4, Some(origin + egui::vec2(29.0, 82.0))).1, 0);
    }
}

use crate::{
    App, DEVICE_REFRESH_INTERVAL, Page,
    draft_review::{Choice, Conflict, Merge, conflict_row},
    home::{flash_tap_readings, reading_grid},
    keyboard,
    language::Language,
    performance_ui::settings_card,
    worker::Command,
};
use corsair_devices::{
    FlashTapPriority, FlashTapStatus, LightingMode, StoredFlashTap, is_stored_flash_tap_key,
};
use corsair_profiles::Layout;
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Default)]
pub(super) struct FlashTapEditor {
    verified: Option<StoredFlashTap>,
    drafts: BTreeMap<u8, FlashTapDraft>,
    due: Option<Instant>,
    read_error: Option<(u8, String)>,
    feedback: Option<(u8, Result<(), String>)>,
    saving: Option<u8>,
    review_slot: Option<u8>,
    choices: Vec<Option<Choice>>,
}

struct FlashTapDraft {
    expected: StoredFlashTap,
    status: FlashTapStatus,
    color: [u8; 3],
}

impl FlashTapEditor {
    pub(super) fn has_draft(&self, slot: u8) -> bool {
        self.drafts.contains_key(&slot)
    }

    pub(super) fn refresh(&mut self) {
        self.due = None;
    }

    pub(super) fn reset_readings(&mut self) {
        self.refresh();
        self.verified = None;
        self.read_error = None;
        self.feedback = None;
        self.saving = None;
        self.choices.clear();
    }

    pub(super) fn read_result(
        &mut self,
        slot: u8,
        result: Result<StoredFlashTap, String>,
        lang: Language,
    ) {
        match result {
            Ok(settings) => {
                if self.verified.as_ref() != Some(&settings) {
                    if self.review_slot == Some(slot) {
                        self.choices.clear();
                    }
                    if let Some(draft) = self.drafts.get_mut(&slot)
                        && draft.expected.same_profile_resource(&settings)
                    {
                        let (status, color, conflicts) = draft.merge(lang, &settings, &[]);
                        if conflicts.is_empty() {
                            draft.expected = settings.clone();
                            draft.status = status;
                            draft.color = color;
                            if status == settings.status && color == settings.color {
                                self.discard(slot);
                            }
                        }
                    }
                }
                self.verified = Some(settings);
                self.read_error = None;
            }
            Err(error) => {
                self.read_error = Some((slot, error));
            }
        }
    }

    pub(super) fn save_result(&mut self, slot: u8, result: Result<StoredFlashTap, String>) {
        self.saving = None;
        let feedback = match result {
            Ok(settings) => {
                self.verified = Some(settings);
                self.read_error = None;
                self.discard(slot);
                Ok(())
            }
            Err(error) => {
                self.refresh();
                Err(error)
            }
        };
        self.feedback = Some((slot, feedback));
    }

    fn discard(&mut self, slot: u8) {
        self.drafts.remove(&slot);
        if self.review_slot == Some(slot) {
            self.review_slot = None;
            self.choices.clear();
        }
    }

    fn error(&self, slot: u8) -> Option<&str> {
        self.read_error
            .as_ref()
            .filter(|(failed_slot, _)| *failed_slot == slot)
            .map(|(_, error)| error.as_str())
    }

    fn verified_slot(&self, slot: u8) -> Option<&StoredFlashTap> {
        self.verified
            .as_ref()
            .filter(|reading| reading.profile.slot == slot)
    }
}

impl App {
    pub(super) fn flash_tap_page(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let connected = self.control_present();
        let game_mode = self
            .performance
            .is_some_and(|performance| performance.game_mode);
        if game_mode && ui.horizontal_wrapped(|ui| {
            ui.weak(lang.text(
                "Game Mode is active. Its FlashTap override can take priority over the profile.",
                "Modo Juego está activo. Su ajuste de FlashTap puede prevalecer sobre el del perfil.",
            ));
            ui.link(lang.text("Open Game Mode settings", "Abrir ajustes de Modo Juego")).clicked()
        }).inner {
            self.select_page(Page::Performance);
            return;
        }
        if let Some(slot) = self.keyboard_review_slot() {
            let confirmed_slot = self.edit_profile_slot() == Some(slot);
            let hardware = self
                .lighting
                .is_some_and(|lighting| lighting.mode == LightingMode::Hardware);
            if !connected {
                ui.label(self.status());
            } else if self.lighting.is_some() && !hardware {
                ui.weak(lang.text(
                    "Switch to hardware mode to save FlashTap settings.",
                    "Activa el modo hardware para guardar los ajustes de FlashTap.",
                ));
            }
            if connected || self.flash_tap_editor.has_draft(slot) {
                settings_card(ui, |ui| {
                    self.flash_tap_editor.profile(
                        ui,
                        lang,
                        slot,
                        connected && confirmed_slot,
                        hardware,
                    );
                });
            }
            self.flash_tap_editor
                .review(ui, lang, slot, connected && confirmed_slot);
            if confirmed_slot {
                self.poll_flash_tap(ui, slot);
            } else if connected {
                ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
            }
        } else if !connected {
            ui.label(self.status());
        } else {
            ui.weak(lang.text("Reading the active profile…", "Leyendo el perfil activo…"));
        }
        if let Some(status) = self.flash_tap {
            ui.add_space(12.0);
            egui::CollapsingHeader::new(
                lang.text("Active keyboard reading", "Lectura activa del teclado"),
            )
            .id_salt("flash-tap-live-state")
            .show(ui, |ui| {
                reading_grid(
                    ui,
                    "flash-tap-readings",
                    lang,
                    &flash_tap_readings(status, Layout::IsoEs, lang),
                );
            });
        }
    }

    pub(super) fn flash_tap_footer(&mut self, ui: &mut egui::Ui) {
        let connected = self.control_present();
        let Some(slot) = self.keyboard_review_slot() else {
            return;
        };
        let lang = self.language;
        let hardware = self
            .lighting
            .is_some_and(|lighting| lighting.mode == LightingMode::Hardware);
        let confirmed_slot = self.edit_profile_slot() == Some(slot);
        let memory_ready = confirmed_slot && self.can_read_memory();
        let editor = &mut self.flash_tap_editor;
        let Some(draft) = editor.drafts.get(&slot) else {
            return;
        };
        let saved = editor
            .verified_slot(slot)
            .filter(|_| connected && confirmed_slot && editor.error(slot).is_none());
        let saving = editor.saving == Some(slot);
        let reason = if saving {
            Some(lang.text("Saving and verifying…", "Guardando y verificando…"))
        } else if !connected {
            Some(lang.text(
                "Reconnect the keyboard to save.",
                "Reconecta el teclado para guardar.",
            ))
        } else if saved.is_none() {
            Some(lang.text(
                "Waiting for the slot readout…",
                "Esperando la lectura de la ranura…",
            ))
        } else if !hardware {
            Some(lang.text(
                "Switch to hardware mode to save.",
                "Activa el modo hardware para guardar.",
            ))
        } else if saved.is_some_and(|saved| *saved != draft.expected) {
            Some(lang.text(
                "The slot changed. Review changes before saving.",
                "La ranura cambió. Revisa los cambios antes de guardar.",
            ))
        } else {
            None
        };
        let frame = egui::Frame::new()
            .fill(ui.visuals().window_fill)
            .inner_margin(12);
        let (review, discard, save) = egui::Panel::bottom("flash-tap-actions")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("FlashTap");
                    let profile = saved.map_or(&draft.expected.profile, |saved| &saved.profile);
                    ui.weak(crate::profile_settings::slot_label(
                        lang,
                        std::slice::from_ref(profile),
                        slot,
                    ));
                    if saving {
                        ui.spinner();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let review = ui
                        .button(lang.text("Review changes", "Revisar cambios"))
                        .clicked();
                    let save = ui
                        .add_enabled(
                            reason.is_none() && memory_ready,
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
                    if let Some(reason) = reason {
                        ui.weak(reason);
                    }
                    (review, discard, save)
                })
                .inner
            })
            .inner;
        if review {
            editor.review_slot = Some(slot);
            editor.choices.clear();
            ui.ctx().request_repaint();
        } else if discard {
            editor.discard(slot);
            editor.feedback = None;
            ui.ctx().request_repaint();
        } else if save {
            let command = Command::SaveStoredFlashTap {
                expected: draft.expected.clone(),
                proposed: draft.status,
                color: draft.color,
            };
            if self.command(command) {
                self.memory_pending = true;
                self.flash_tap_editor.saving = Some(slot);
                self.flash_tap_editor.feedback = None;
            }
        }
    }

    fn poll_flash_tap(&mut self, ui: &egui::Ui, slot: u8) {
        if !self.can_read_memory() {
            return;
        }
        let now = Instant::now();
        let due = self.flash_tap_editor.due.unwrap_or(now);
        let changed_slot = self
            .flash_tap_editor
            .verified
            .as_ref()
            .is_some_and(|data| data.profile.slot != slot)
            && self
                .flash_tap_editor
                .read_error
                .as_ref()
                .is_none_or(|(failed_slot, _)| *failed_slot != slot);
        let periodic = self.flash_tap_editor.due.is_some() && !changed_slot;
        if (now >= due || changed_slot)
            && crate::background_reads::allowed(ui.ctx(), periodic)
            && self.command(Command::ReadStoredFlashTap(slot))
        {
            self.memory_pending = true;
            self.flash_tap_editor.due = Some(now + DEVICE_REFRESH_INTERVAL);
            ui.ctx().request_repaint_after(DEVICE_REFRESH_INTERVAL);
        } else if now < due {
            ui.ctx().request_repaint_after(due - now);
        }
    }
}

impl FlashTapEditor {
    fn profile(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        slot: u8,
        connected: bool,
        hardware: bool,
    ) {
        if let Some((_, result)) = self
            .feedback
            .as_ref()
            .filter(|(result_slot, _)| *result_slot == slot)
        {
            match result {
                Ok(()) => ui.label(lang.text(
                    "FlashTap saved and verified in this profile.",
                    "FlashTap guardado y verificado en este perfil.",
                )),
                Err(error) => ui.colored_label(ui.visuals().error_fg_color, error),
            };
        }
        let read_error = self.error(slot);
        if let Some(error) = read_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let draft = self.drafts.get(&slot);
        let verified = self.verified_slot(slot);
        let Some(baseline) = verified.or_else(|| draft.map(|draft| &draft.expected)) else {
            if connected && read_error.is_none() {
                ui.weak(lang.text(
                    "Reading saved FlashTap settings…",
                    "Leyendo los ajustes guardados de FlashTap…",
                ));
            }
            return;
        };
        let stale = draft.is_some_and(|draft| draft.expected != *baseline);
        let enabled = connected
            && hardware
            && verified.is_some()
            && !stale
            && read_error.is_none()
            && self.saving != Some(slot);
        let (mut value, mut color) = draft.map_or((baseline.status, baseline.color), |draft| {
            (draft.status, draft.color)
        });
        let prior = (value, color);
        ui.add_enabled_ui(enabled, |ui| {
            flash_tap_fields(ui, lang, &mut value, &mut color);
        });
        if (value, color) != prior {
            if (value, color) == (baseline.status, baseline.color) {
                self.discard(slot);
            } else {
                self.drafts.insert(
                    slot,
                    FlashTapDraft {
                        expected: baseline.clone(),
                        status: value,
                        color,
                    },
                );
            }
            self.feedback = None;
            ui.ctx().request_repaint();
        }
    }

    fn review(&mut self, ui: &mut egui::Ui, lang: Language, slot: u8, connected: bool) {
        if self.review_slot != Some(slot) {
            return;
        }
        let Some(draft) = self.drafts.get(&slot) else {
            return;
        };
        let confirmed = connected && self.error(slot).is_none();
        let current = self
            .verified
            .as_ref()
            .filter(|current| confirmed && current.profile.slot == slot);
        let changed = current.filter(|&current| *current != draft.expected);
        let merge_base = changed.filter(|&current| draft.expected.same_profile_resource(current));
        let conflicts =
            merge_base.map_or_else(Vec::new, |current| draft.merge(lang, current, &[]).2);
        self.choices.resize(conflicts.len(), None);
        let ready = self.choices.iter().all(Option::is_some);
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let review = egui::Modal::new(egui::Id::unique(("flash-tap-review", slot))).show(ctx, |ui| {
            ui.set_width((viewport.width() - 48.0).clamp(270.0, 570.0));
            ui.heading(lang.text("Review FlashTap", "Revisar FlashTap"));
            let profile = current.map_or(&draft.expected.profile, |current| &current.profile);
            ui.strong(crate::profile_settings::slot_label(lang, std::slice::from_ref(profile), slot));
            ui.add_space(8.0);
            if changed.is_some() && merge_base.is_none() {
                ui.label(lang.text(
                    "This slot now uses a different settings table. Discard the draft to edit the current slot.",
                    "Esta ranura usa otra tabla de ajustes. Descarta el borrador para editar la ranura actual.",
                ));
            }
            if !conflicts.is_empty() {
                ui.label(lang.text(
                    "Choose which value to keep for each setting that changed in both places.",
                    "Elige qué valor conservar en cada ajuste que cambió en ambos sitios.",
                ));
            } else if current.is_none() {
                ui.weak(lang.text("Compared with the original reading.", "Comparado con la lectura original."));
            }
            egui::ScrollArea::vertical()
                .max_height((viewport.height() - 200.0).clamp(100.0, 385.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if conflicts.is_empty() {
                        draft.show_comparison(ui, lang);
                    }
                    for (index, conflict) in conflicts.into_iter().enumerate() {
                        ui.push_id(index, |ui| {
                            conflict_row(
                                ui,
                                lang,
                                conflict,
                                &mut self.choices[index],
                                lang.text("Use keyboard value", "Usar valor del teclado"),
                            );
                        });
                    }
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let back = ui.button(lang.text("Back to editing", "Volver a la edición")).clicked();
                let update = merge_base.is_some() && ui
                    .add_enabled(
                        ready && self.saving != Some(slot),
                        egui::Button::new(lang.text("Update draft", "Actualizar borrador"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                (back, update)
            }).inner
        });
        if let Some(current) = merge_base.filter(|_| review.inner.1) {
            let (status, color, _) = draft.merge(lang, current, &self.choices);
            if (status, color) == (current.status, current.color) {
                self.discard(slot);
            } else {
                self.drafts.insert(
                    slot,
                    FlashTapDraft {
                        expected: current.clone(),
                        status,
                        color,
                    },
                );
            }
            self.feedback = None;
        }
        if review.inner.0 || review.inner.1 || review.should_close() {
            self.review_slot = None;
            self.choices.clear();
            ui.ctx().request_repaint();
        }
    }
}

impl FlashTapDraft {
    fn merge(
        &self,
        lang: Language,
        current: &StoredFlashTap,
        choices: &[Option<Choice>],
    ) -> (FlashTapStatus, [u8; 3], Vec<Conflict>) {
        let original = &self.expected.status;
        let saved = &current.status;
        let draft = &self.status;
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        let mut merge = Merge::new(choices);
        let enabled = merge.value(
            "FlashTap",
            (&original.enabled, &saved.enabled, &draft.enabled),
            |enabled| state_label(lang, *enabled).to_owned(),
            true,
        );
        let keys = merge.value(
            lang.text("Key pair", "Par de teclas"),
            (&original.keys, &saved.keys, &draft.keys),
            |keys| pair_label(*keys, &names),
            draft.keys[0] != draft.keys[1] && draft.keys.into_iter().all(is_stored_flash_tap_key),
        );
        let priority = merge.value(
            lang.text("Priority", "Prioridad"),
            (&original.priority, &saved.priority, &draft.priority),
            |priority| priority_label(lang, *priority).to_owned(),
            true,
        );
        let color = merge.value(
            lang.text("Indicator color", "Color del indicador"),
            (&self.expected.color, &current.color, &self.color),
            |rgb| crate::color_control::format_hex(*rgb),
            true,
        );
        (
            FlashTapStatus {
                enabled,
                keys,
                priority,
            },
            color,
            merge.into_conflicts(),
        )
    }

    fn show_comparison(&self, ui: &mut egui::Ui, lang: Language) {
        let original = self.expected.status;
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        let changes = [
            (
                "FlashTap",
                state_label(lang, original.enabled).to_owned(),
                state_label(lang, self.status.enabled).to_owned(),
            ),
            (
                lang.text("Key pair", "Par de teclas"),
                pair_label(original.keys, &names),
                pair_label(self.status.keys, &names),
            ),
            (
                lang.text("Priority", "Prioridad"),
                priority_label(lang, original.priority).to_owned(),
                priority_label(lang, self.status.priority).to_owned(),
            ),
            (
                lang.text("Indicator color", "Color del indicador"),
                crate::color_control::format_hex(self.expected.color),
                crate::color_control::format_hex(self.color),
            ),
        ];
        for (setting, before, after) in changes {
            if before != after {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(setting);
                    ui.label(lang.format_change(before, after));
                });
            }
        }
    }
}

fn state_label(lang: Language, enabled: bool) -> &'static str {
    if enabled {
        lang.text("On", "Activado")
    } else {
        lang.text("Off", "Desactivado")
    }
}

fn pair_label(keys: [u8; 2], names: &[(u16, &str)]) -> String {
    let [first, second] = keys.map(|key| key_name(key, names));
    format!("{first} + {second}")
}

fn priority_label(lang: Language, priority: FlashTapPriority) -> &'static str {
    match priority {
        FlashTapPriority::LastKey => lang.text("Last pressed", "Última pulsada"),
        FlashTapPriority::FirstKey => lang.text("First pressed", "Primera pulsada"),
        FlashTapPriority::Neutral => lang.text("Neither", "Ninguna"),
    }
}

fn flash_tap_fields(
    ui: &mut egui::Ui,
    lang: Language,
    value: &mut FlashTapStatus,
    color: &mut [u8; 3],
) {
    ui.checkbox(
        &mut value.enabled,
        lang.text("Enable FlashTap", "Activar FlashTap"),
    );
    flash_tap_controls(ui, lang, value);
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(lang.text("Indicator color", "Color del indicador"));
        crate::color_control::srgb(ui, lang, label.id, color);
    });
}

pub(super) fn flash_tap_controls(ui: &mut egui::Ui, lang: Language, value: &mut FlashTapStatus) {
    let names = keyboard::named_keys(Layout::IsoEs, lang);
    flash_tap_pair(ui, lang, &mut value.keys, &names);
    flash_tap_priority(ui, lang, value.keys, &mut value.priority, &names);
}

fn flash_tap_pair(
    ui: &mut egui::Ui,
    lang: Language,
    keys: &mut [u8; 2],
    names: &[(u16, &'static str)],
) {
    let one_label = lang.text("Key 1", "Tecla 1");
    let two_label = lang.text("Key 2", "Tecla 2");
    ui.horizontal_wrapped(|ui| {
        let [one, two] = keys;
        key_picker(ui, one_label, one, *two, names);
        key_picker(ui, two_label, two, *one, names);
    });
    egui::CollapsingHeader::new(lang.text("Choose on the keyboard", "Elegir en el teclado"))
        .id_salt("flashtap-keyboard")
        .show(ui, |ui| {
            let id = ui.scope_id().with("flashtap-key-position");
            let mut replace_second = ui
                .data_mut(|data| data.get_temp::<bool>(id))
                .unwrap_or(false);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut replace_second,
                    false,
                    lang.text("Replace key 1", "Cambiar tecla 1"),
                );
                ui.selectable_value(
                    &mut replace_second,
                    true,
                    lang.text("Replace key 2", "Cambiar tecla 2"),
                );
            });
            ui.data_mut(|data| data.insert_temp(id, replace_second));
            let index = usize::from(replace_second);
            let other = keys[1 - index];
            let available = names
                .iter()
                .filter_map(|&(usage, _)| {
                    let key = u8::try_from(usage).ok()?;
                    (key != other && is_stored_flash_tap_key(key)).then_some(usage)
                })
                .collect();
            let mut selection = BTreeSet::from([u16::from(keys[index])]);
            keyboard::show(
                ui,
                Layout::IsoEs,
                &mut selection,
                keyboard::View::Pick {
                    available: &available,
                    marked: &BTreeSet::from([u16::from(other)]),
                    mark_label: lang.text("Other FlashTap key", "Otra tecla de FlashTap"),
                    pending: None,
                },
                ui.visuals().selection.stroke.color,
                lang,
            );
            if let Some(&key) = selection.first() {
                keys[index] = key as u8;
            }
        });
}

fn flash_tap_priority(
    ui: &mut egui::Ui,
    lang: Language,
    keys: [u8; 2],
    selected: &mut FlashTapPriority,
    names: &[(u16, &str)],
) {
    ui.strong(lang.text(
        "When both keys are held",
        "Al mantener pulsadas las dos teclas",
    ));
    ui.horizontal_wrapped(|ui| {
        for priority in [
            FlashTapPriority::LastKey,
            FlashTapPriority::FirstKey,
            FlashTapPriority::Neutral,
        ] {
            ui.selectable_value(selected, priority, priority_label(lang, priority));
        }
    });
    let [first, second] = keys.map(|key| key_name(key, names));
    let output = match selected {
        FlashTapPriority::LastKey => Some(second.as_str()),
        FlashTapPriority::FirstKey => Some(first.as_str()),
        FlashTapPriority::Neutral => None,
    };
    ui.weak(match (lang, output) {
        (Language::English, Some(output)) => {
            format!("With FlashTap on, holding {first} and then pressing {second} sends {output}.")
        }
        (Language::Spanish, Some(output)) => {
            format!("Con FlashTap activo, si mantienes {first} y luego pulsas {second}, se envía {output}.")
        }
        (Language::English, None) => {
            format!("With FlashTap on, holding {first} and then pressing {second} sends neither key.")
        }
        (Language::Spanish, None) => {
            format!("Con FlashTap activo, si mantienes {first} y luego pulsas {second}, no se envía ninguna tecla.")
        }
    });
}

fn key_picker(
    ui: &mut egui::Ui,
    title: &str,
    value: &mut u8,
    other: u8,
    names: &[(u16, &'static str)],
) {
    let label = ui.label(title);
    egui::ComboBox::from_id_salt(label.id)
        .selected_text(key_name(*value, names))
        .show_ui(ui, |ui| {
            for &(usage, name) in names {
                if let Ok(code) = u8::try_from(usage)
                    && is_stored_flash_tap_key(code)
                {
                    ui.add_enabled_ui(code != other, |ui| {
                        ui.selectable_value(value, code, name);
                    });
                }
            }
        })
        .response
        .labelled_by(label.id);
}

fn key_name(key: u8, names: &[(u16, &str)]) -> String {
    names
        .iter()
        .find_map(|&(usage, name)| (usage == u16::from(key)).then_some(name.to_owned()))
        .unwrap_or_else(|| format!("0x{key:02X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_pair_picker_changes_one_key_and_previews_the_selected_priority() {
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .rev()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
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
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
            let mut value = FlashTapStatus {
                enabled: true,
                keys: [0x04, 0x07],
                priority: FlashTapPriority::LastKey,
            };
            let mut render = |events| {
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
                        flash_tap_controls(ui, lang, &mut value);
                    },
                );
                output.textures_delta.clear();
                (output, value.keys, value.priority)
            };
            let (initial, _, _) = render(Vec::new());
            render(click(
                &initial,
                lang.text("Choose on the keyboard", "Elegir en el teclado"),
            ));
            let (open, _, _) = render(Vec::new());
            let (_, selected, _) = render(click(&open, "D"));
            assert_eq!(selected, [0x04, 0x07], "Cannot duplicate the other key");
            let (open, _, _) = render(Vec::new());
            let (replaced, selected, priority) = render(click(&open, "W"));
            assert_eq!(selected, [0x1a, 0x07]);
            assert_eq!(priority, FlashTapPriority::LastKey);
            render(click(
                &replaced,
                lang.text("Replace key 2", "Cambiar tecla 2"),
            ));
            let (open, _, _) = render(Vec::new());
            let (replaced, selected, _) = render(click(&open, "E"));
            assert_eq!(selected, [0x1a, 0x08]);
            let (preview, selected, priority) = render(click(
                &replaced,
                lang.text("First pressed", "Primera pulsada"),
            ));
            assert_eq!(selected, [0x1a, 0x08]);
            assert_eq!(priority, FlashTapPriority::FirstKey);
            let expected = lang.text(
                "With FlashTap on, holding W and then pressing E sends W.",
                "Con FlashTap activo, si mantienes W y luego pulsas E, se envía W.",
            );
            assert!(preview.shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == expected)
            }));
        }
    }
}

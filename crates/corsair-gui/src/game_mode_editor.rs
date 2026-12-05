use crate::{
    App, Page,
    flash_tap::flash_tap_controls,
    language::Language,
    performance_ui::settings_card,
    peripheral_editor::{Draft, reconcile},
    rapid_trigger,
    settings_search::SettingsAnchor,
    worker::Command,
};
use corsair_devices::{
    ActuationThreshold, GameModeActuation, GameModeSettings, Identity, RapidTriggerMode,
};
use eframe::egui;

#[derive(Default)]
pub(super) struct GameModeDrafts {
    overrides: Option<Draft<GameModeSettings>>,
    actuation: Option<Draft<GameModeActuation>>,
    review_actuation: bool,
}

impl App {
    pub(super) fn actuation_usage(&mut self, ui: &mut egui::Ui, editing_profile: bool) -> bool {
        let Some(performance) = self.performance.filter(|_| self.control_present()) else {
            return false;
        };
        let lang = self.language;
        let game_mode = self.game_mode.unwrap_or(performance.game_mode);
        let actuation = effective_actuation(game_mode, self.game_actuation_override);
        let open = ui
            .horizontal_wrapped(|ui| {
                ui.strong(lang.text("Actuation in use", "Actuación en uso"));
                ui.label(match actuation {
                    EffectiveActuation::Profile => lang.text("Active profile", "Perfil activo"),
                    EffectiveActuation::GameMode => {
                        lang.text("Game Mode override", "Ajustes propios de Modo Juego")
                    }
                    EffectiveActuation::Unknown => lang.text(
                        "Game Mode · override unavailable",
                        "Modo Juego · actuación independiente sin confirmar",
                    ),
                });
                ui.small_button(lang.text("Game Mode actuation…", "Actuación de Modo Juego…"))
                    .clicked()
            })
            .inner;
        if editing_profile && actuation == EffectiveActuation::GameMode {
            ui.weak(lang.text(
                "Edits here are saved to the selected profile.",
                "Los cambios de esta sección se guardan en el perfil seleccionado.",
            ));
        }
        ui.add_space(6.0);
        if open {
            self.open_game_mode_actuation(ui.ctx());
        }
        open
    }

    pub(super) fn open_game_mode_actuation(&mut self, ctx: &egui::Context) {
        self.select_page(Page::Performance);
        self.settings_anchor = Some(SettingsAnchor::GameActuation);
        ctx.request_repaint();
    }

    pub(super) fn finish_game_mode_actuation(&mut self, result: Result<GameModeActuation, String>) {
        self.memory_pending = false;
        self.next_device_read = None;
        if !self.control_present() {
            return;
        }
        match result {
            Ok(actuation) => {
                if let Some(settings) = &mut self.game_mode_settings {
                    settings.actuation = Some(actuation);
                }
                self.game_mode_drafts.actuation = None;
                self.game_mode_drafts.review_actuation = false;
                let lang = self.language;
                self.notice = Some(
                    lang.text(
                        "Game Mode actuation saved and verified.",
                        "Actuación de Modo Juego guardada y verificada.",
                    )
                    .into(),
                );
            }
            Err(error) => {
                if let Some(settings) = &mut self.game_mode_settings {
                    settings.actuation = None;
                }
                self.notice = Some(error);
            }
        }
    }

    pub(super) fn finish_game_mode_settings(
        &mut self,
        result: Result<(Identity, GameModeSettings), String>,
    ) {
        self.memory_pending = false;
        self.next_device_read = None;
        if !self.control_present() {
            return;
        }
        match result {
            Ok((identity, settings)) => {
                if self
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.identity != identity)
                {
                    return;
                }
                self.game_mode_drafts.reconcile_readings(settings);
                self.game_mode_settings = Some(settings);
                self.game_actuation_override = Some(settings.actuation_override);
                self.notice = Some(
                    self.language
                        .text(
                            "Game Mode overrides saved and verified.",
                            "Ajustes de Modo Juego guardados y verificados.",
                        )
                        .into(),
                );
            }
            Err(error) => {
                self.game_mode_settings = None;
                self.game_actuation_override = None;
                self.notice = Some(error);
            }
        }
    }

    pub(super) fn game_mode_footer(&mut self, ui: &mut egui::Ui) {
        if !self.game_mode_drafts.has_draft() {
            return;
        }
        let lang = self.language;
        let current = self.game_mode_settings;
        let ready =
            self.can_read_memory() && self.performance.is_some_and(|status| status.hardware_mode);
        let show_actuation_review = self.game_mode_drafts.review_actuation;
        let command = egui::Panel::bottom("game-mode-actions")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                let mut command = None;
                let drafts = &mut self.game_mode_drafts;
                if let Some(draft) = drafts.overrides {
                    let (apply, discard) = override_actions(
                        ui,
                        lang,
                        draft,
                        current.map(GameModeSettings::overrides),
                        ready && !show_actuation_review,
                        self.memory_pending,
                    );
                    if discard {
                        drafts.overrides = None;
                        ui.ctx().request_repaint();
                    } else if apply {
                        command = Some(Command::SaveGameModeOverrides {
                            expected: draft.expected,
                            proposed: draft.value,
                        });
                    }
                    if drafts.actuation.is_some() {
                        ui.separator();
                    }
                }
                let actuation = drafts.actuation_actions(
                    ui,
                    lang,
                    current.and_then(|settings| settings.actuation),
                    ready && command.is_none(),
                    self.memory_pending,
                );
                command.or(actuation)
            })
            .inner;
        if let Some(command) = command
            && self.command(command)
        {
            self.memory_pending = true;
            self.notice = None;
        }
    }

    pub(super) fn show_game_mode_settings(&mut self, ui: &mut egui::Ui) {
        let Some(settings) = self.game_mode_settings else {
            return;
        };
        let lang = self.language;
        let editable =
            self.can_read_memory() && self.performance.is_some_and(|status| status.hardware_mode);
        ui.add_space(12.0);
        let show_overrides = self.take_settings_anchor(SettingsAnchor::GameOverrides);
        let show_field = matches!(
            self.settings_anchor,
            Some(SettingsAnchor::GameLighting | SettingsAnchor::GameFlashTap)
        );
        let overrides =
            egui::CollapsingHeader::new(lang.text("Game Mode overrides", "Ajustes de Modo Juego"))
                .id_salt("game-mode-settings")
                .default_open(true)
                .open((show_overrides || show_field).then_some(true))
                .show(ui, |ui| {
                    self.game_mode_drafts.show(
                        ui,
                        lang,
                        settings,
                        editable,
                        &mut self.settings_anchor,
                    )
                });
        if show_overrides {
            overrides
                .header_response
                .scroll_to_me(Some(egui::Align::TOP));
        }
        if let Some(expected) = settings.actuation {
            let show_actuation = self.take_settings_anchor(SettingsAnchor::GameActuation);
            let section = egui::CollapsingHeader::new(
                lang.text("Game Mode actuation", "Actuación de Modo Juego"),
            )
            .id_salt("game-mode-actuation")
            .open(show_actuation.then_some(true))
            .show(ui, |ui| {
                self.game_mode_drafts
                    .show_actuation(ui, lang, expected, editable)
            });
            if show_actuation {
                section.header_response.scroll_to_me(Some(egui::Align::TOP));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EffectiveActuation {
    Profile,
    GameMode,
    Unknown,
}

fn effective_actuation(game_mode: bool, actuation_override: Option<bool>) -> EffectiveActuation {
    match (game_mode, actuation_override) {
        (false, _) | (true, Some(false)) => EffectiveActuation::Profile,
        (true, Some(true)) => EffectiveActuation::GameMode,
        (true, None) => EffectiveActuation::Unknown,
    }
}

impl GameModeDrafts {
    pub(super) fn has_draft(&self) -> bool {
        self.draft_locations().next().is_some()
    }

    pub(super) fn draft_locations(&self) -> impl Iterator<Item = SettingsAnchor> {
        [
            (SettingsAnchor::GameOverrides, self.overrides.is_some()),
            (SettingsAnchor::GameActuation, self.actuation.is_some()),
        ]
        .into_iter()
        .filter_map(|(anchor, pending)| pending.then_some(anchor))
    }

    pub(super) fn reconcile_readings(&mut self, settings: GameModeSettings) {
        if let Some(draft) = &mut self.overrides {
            reconcile_overrides(draft, settings);
            if draft.expected == draft.value {
                self.overrides = None;
            }
        }
        if let Some(actuation) = settings.actuation {
            reconcile(&mut self.actuation, actuation);
            if self.actuation.is_none() {
                self.review_actuation = false;
            }
        }
    }

    fn show_actuation(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        expected: GameModeActuation,
        editable: bool,
    ) {
        reconcile(&mut self.actuation, expected);
        let previous = self.actuation.map_or(expected, |draft| draft.value);
        let mut value = previous;
        let enable_inputs = editable
            && self
                .actuation
                .is_none_or(|draft| draft.expected == expected);
        settings_card(ui, |ui| {
            ui.add_enabled_ui(enable_inputs, |ui| actuation_controls(ui, lang, &mut value));
            if value != previous {
                self.actuation = (value != expected).then_some(Draft { expected, value });
                ui.ctx().request_repaint();
            }
        });
    }

    fn actuation_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<GameModeActuation>,
        ready: bool,
        busy: bool,
    ) -> Option<Command> {
        let draft = self.actuation?;
        let can_apply = ready && !busy && current == Some(draft.expected);
        let (apply, discard) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(lang.text("Game Mode actuation", "Actuación de Modo Juego"));
                let apply = ui
                    .add_enabled(
                        can_apply,
                        egui::Button::new(lang.text("Apply actuation", "Aplicar actuación"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if ui
                    .button(lang.text("Review actuation…", "Revisar actuación…"))
                    .clicked()
                {
                    self.review_actuation = true;
                }
                let discard = ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(lang.text("Discard actuation", "Descartar actuación")),
                    )
                    .clicked();
                (apply, discard)
            })
            .inner;
        if discard {
            self.actuation = None;
            self.review_actuation = false;
            ui.ctx().request_repaint();
            return None;
        }
        let status = if busy {
            Some(lang.text("Waiting for the keyboard…", "Esperando al teclado…"))
        } else if current.is_none() {
            Some(lang.text(
                "You can review the draft. Applying requires a fresh keyboard reading.",
                "Puedes revisar el borrador. Para aplicar hace falta una lectura actual del teclado.",
            ))
        } else if current != Some(draft.expected) {
            Some(lang.text(
                "The saved actuation changed. Review the draft, or discard it to edit the current settings.",
                "La actuación guardada cambió. Revisa el borrador o descártalo para editar los ajustes actuales.",
            ))
        } else {
            None
        };
        if let Some(status) = status {
            ui.weak(status);
        }
        if self.review_actuation {
            let review = egui::Modal::new(egui::Id::unique("game-mode-actuation-review")).show(
                ui.ctx(),
                |ui| {
                    let width = (ui.ctx().content_rect().width() - 48.0).clamp(280.0, 490.0);
                    ui.set_width(width);
                    ui.heading(lang.text(
                        "Review Game Mode actuation",
                        "Revisar actuación de Modo Juego",
                    ));
                    ui.weak(lang.text(
                        "These settings apply across all onboard profiles.",
                        "Estos ajustes se comparten entre todos los perfiles internos.",
                    ));
                    if let Some(status) = status {
                        ui.weak(status);
                    }
                    ui.add_space(8.0);
                    let height = (ui.ctx().content_rect().height() - 200.0).max(100.0);
                    egui::ScrollArea::vertical()
                        .max_height(height)
                        .show(ui, |ui| {
                            let before_label =
                                if current.is_none_or(|value| value != draft.expected) {
                                    lang.text("Original value", "Valor original")
                                } else {
                                    lang.text("Saved", "Guardado")
                                };
                            for (label, before, proposed) in actuation_changes(lang, draft) {
                                ui.strong(label);
                                ui.columns(2, |cols| {
                                    cols[0].weak(before_label);
                                    cols[0].label(before);
                                    cols[1].weak(lang.text("Draft", "Borrador"));
                                    cols[1].label(proposed);
                                });
                                ui.separator();
                            }
                        });
                    ui.button(lang.text("Back to editing", "Volver a editar"))
                        .clicked()
                },
            );
            if review.inner || review.should_close() {
                self.review_actuation = false;
            }
        }
        apply.then_some(Command::SaveGameModeActuation {
            expected: draft.expected,
            proposed: draft.value,
        })
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        settings: GameModeSettings,
        editable: bool,
        anchor: &mut Option<SettingsAnchor>,
    ) {
        let expected = settings.overrides();
        let previous = self.overrides.map_or(expected, |draft| draft.value);
        let mut proposed = previous;
        let editable = editable
            && self
                .overrides
                .is_none_or(|draft| draft.expected == expected);
        ui.add_enabled_ui(editable, |ui| {
            override_controls(ui, lang, &mut proposed, anchor)
        });
        if editable && proposed != previous {
            self.overrides = (proposed != expected).then_some(Draft {
                expected,
                value: proposed,
            });
            ui.ctx().request_repaint();
        }
    }
}

fn actuation_changes(
    lang: Language,
    draft: Draft<GameModeActuation>,
) -> impl Iterator<Item = (&'static str, String, String)> {
    let before = draft.expected;
    let after = draft.value;
    let threshold = move |value: ActuationThreshold| {
        let state = if value.enabled {
            lang.text("Enabled", "Activado")
        } else {
            lang.text("Disabled", "Desactivado")
        };
        format!("{state} · {}", lang.distance(value.tenths_mm))
    };
    let thresholds = [
        (
            lang.text("Primary actuation", "Actuación principal"),
            before.primary,
            after.primary,
        ),
        (
            lang.text("Primary reset", "Rearme principal"),
            before.primary_reset,
            after.primary_reset,
        ),
        (
            lang.text("Secondary actuation", "Actuación secundaria"),
            before.secondary,
            after.secondary,
        ),
        (
            lang.text("Secondary reset", "Rearme secundario"),
            before.secondary_reset,
            after.secondary_reset,
        ),
    ]
    .into_iter()
    .filter(|(_, before, after)| before != after)
    .map(move |(label, before, after)| (label, threshold(before), threshold(after)));
    let rapid_trigger_mode = (before.rapid_trigger_mode != after.rapid_trigger_mode).then(|| {
        (
            lang.text("Rapid Trigger mode", "Modo de Rapid Trigger"),
            rapid_trigger::rapid_trigger_mode(lang, before.rapid_trigger_mode).to_owned(),
            rapid_trigger::rapid_trigger_mode(lang, after.rapid_trigger_mode).to_owned(),
        )
    });
    let distances = [
        (
            lang.text("Initial deadzone", "Zona muerta inicial"),
            before.rapid_trigger_deadzone_tenths_mm,
            after.rapid_trigger_deadzone_tenths_mm,
        ),
        (
            lang.text("Press sensitivity", "Sensibilidad al pulsar"),
            before.rapid_trigger_press_tenths_mm,
            after.rapid_trigger_press_tenths_mm,
        ),
        (
            lang.text("Release sensitivity", "Sensibilidad al soltar"),
            before.rapid_trigger_release_tenths_mm,
            after.rapid_trigger_release_tenths_mm,
        ),
    ]
    .into_iter()
    .filter(|(_, before, after)| before != after)
    .map(move |(label, before, after)| (label, lang.distance(before), lang.distance(after)));
    thresholds.chain(rapid_trigger_mode).chain(distances)
}

fn override_controls(
    ui: &mut egui::Ui,
    lang: Language,
    value: &mut GameModeSettings,
    anchor: &mut Option<SettingsAnchor>,
) {
    settings_card(ui, |ui| {
        SettingsAnchor::GameLighting
            .scroll_to(anchor, ui.heading(lang.text("Lighting", "Iluminación")));
        ui.checkbox(
            &mut value.lighting_override,
            lang.text(
                "Use fixed lighting in Game Mode",
                "Usar iluminación fija en Modo Juego",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Fixed color", "Color fijo"));
            crate::color_control::srgb(ui, lang, label.id, &mut value.lighting_color);
        });
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Brightness", "Brillo"));
            ui.add(
                egui::Slider::new(&mut value.brightness_tenths_percent, 0..=1000)
                    .clamping(egui::SliderClamping::Edits)
                    .step_by(10.0)
                    .custom_formatter(|value, _| crate::brightness_percentage(value as u16, lang))
                    .custom_parser(|text| {
                        let percent = text.trim().trim_end_matches('%').trim().replace(',', ".");
                        Some(percent.parse::<f64>().ok()? * 10.0)
                    }),
            )
            .labelled_by(label.id);
        });
    });
    ui.add_space(10.0);
    settings_card(ui, |ui| {
        ui.heading(lang.text("Keyboard behavior", "Comportamiento del teclado"));
        for (value, label) in [
            (
                &mut value.win_lock_override,
                lang.text("Win lock override", "Bloqueo de Win en Modo Juego"),
            ),
            (
                &mut value.switch_animation,
                lang.text(
                    "Show an animation when switching modes",
                    "Mostrar una animación al cambiar de modo",
                ),
            ),
            (
                &mut value.actuation_override,
                lang.text(
                    "Use separate actuation settings",
                    "Usar ajustes de actuación propios",
                ),
            ),
        ] {
            ui.checkbox(value, label);
        }
    });
    ui.add_space(10.0);
    settings_card(ui, |ui| {
        SettingsAnchor::GameFlashTap.scroll_to(
            anchor,
            ui.heading(lang.text("Game Mode FlashTap", "FlashTap de Modo Juego")),
        );
        ui.checkbox(
            &mut value.flash_tap_override.enabled,
            lang.text("Use FlashTap override", "Usar FlashTap de Modo Juego"),
        );
        flash_tap_controls(ui, lang, &mut value.flash_tap_override);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Indicator color", "Color del indicador"));
            crate::color_control::srgb(ui, lang, label.id, &mut value.flash_tap_color);
        });
    });
}

fn override_actions(
    ui: &mut egui::Ui,
    lang: Language,
    draft: Draft<GameModeSettings>,
    current: Option<GameModeSettings>,
    ready: bool,
    busy: bool,
) -> (bool, bool) {
    let count = draft.expected.override_change_count(draft.value);
    ui.horizontal_wrapped(|ui| {
        ui.strong(lang.text("Game Mode overrides", "Ajustes de Modo Juego"));
        match count {
            Ok(1) => { ui.weak(lang.text("1 change", "1 cambio")); }
            Ok(count) => { ui.weak(format!("{count} {}", lang.text("changes", "cambios"))); }
            Err(_) => {
                ui.weak(lang.text(
                    "Choose a spare FlashTap key before swapping the two saved keys.",
                    "Elige una tecla FlashTap libre antes de intercambiar las dos guardadas.",
                ));
            }
        }
        if current.is_some_and(|settings| settings != draft.expected) {
            ui.weak(lang.text(
                "Settings changed on the keyboard. Discard these drafts to edit the latest values.",
                "Los ajustes cambiaron en el teclado. Descarta los borradores para editar los valores actuales.",
            ));
        } else if current.is_none() {
            ui.weak(lang.text("Waiting for keyboard settings…", "Esperando los ajustes del teclado…"));
        }
        let apply = ui.add_enabled(
            ready && current == Some(draft.expected) && count.is_ok_and(|count| count > 0),
            egui::Button::new(lang.text("Apply overrides", "Aplicar ajustes")).fill(ui.visuals().selection.bg_fill),
        ).clicked();
        let discard = ui.add_enabled(!busy, egui::Button::new(lang.text("Discard changes", "Descartar cambios"))).clicked();
        (apply, discard)
    }).inner
}

fn reconcile_overrides(draft: &mut Draft<GameModeSettings>, current: GameModeSettings) {
    fn field<T: Copy + Eq>(before: &mut T, proposed: &mut T, actual: T) {
        if before == proposed || *proposed == actual {
            *before = actual;
            *proposed = actual;
        }
    }
    let before = &mut draft.expected;
    let proposed = &mut draft.value;
    for (before, proposed, actual) in [
        (
            &mut before.lighting_override,
            &mut proposed.lighting_override,
            current.lighting_override,
        ),
        (
            &mut before.win_lock_override,
            &mut proposed.win_lock_override,
            current.win_lock_override,
        ),
        (
            &mut before.switch_animation,
            &mut proposed.switch_animation,
            current.switch_animation,
        ),
        (
            &mut before.actuation_override,
            &mut proposed.actuation_override,
            current.actuation_override,
        ),
        (
            &mut before.flash_tap_override.enabled,
            &mut proposed.flash_tap_override.enabled,
            current.flash_tap_override.enabled,
        ),
    ] {
        field(before, proposed, actual);
    }
    for (before, proposed, actual) in [
        (
            &mut before.lighting_color,
            &mut proposed.lighting_color,
            current.lighting_color,
        ),
        (
            &mut before.flash_tap_color,
            &mut proposed.flash_tap_color,
            current.flash_tap_color,
        ),
    ] {
        field(before, proposed, actual);
    }
    field(
        &mut before.brightness_tenths_percent,
        &mut proposed.brightness_tenths_percent,
        current.brightness_tenths_percent,
    );
    field(
        &mut before.flash_tap_override.priority,
        &mut proposed.flash_tap_override.priority,
        current.flash_tap_override.priority,
    );
    for (index, actual) in current.flash_tap_override.keys.into_iter().enumerate() {
        field(
            &mut before.flash_tap_override.keys[index],
            &mut proposed.flash_tap_override.keys[index],
            actual,
        );
    }
}

fn actuation_controls(ui: &mut egui::Ui, lang: Language, value: &mut GameModeActuation) {
    for (heading, threshold, reset) in [
        (
            lang.text("Primary actuation", "Actuación principal"),
            &mut value.primary,
            &mut value.primary_reset,
        ),
        (
            lang.text("Secondary actuation", "Actuación secundaria"),
            &mut value.secondary,
            &mut value.secondary_reset,
        ),
    ] {
        ui.push_id(heading, |ui| {
            ui.strong(heading);
            threshold_control(ui, lang, lang.text("Trigger", "Activación"), threshold, 1);
            threshold_control(ui, lang, lang.text("Reset", "Rearme"), reset, 0);
        });
        ui.separator();
    }
    ui.strong("Rapid Trigger");
    ui.horizontal_wrapped(|ui| {
        for mode in [
            RapidTriggerMode::Disabled,
            RapidTriggerMode::Enabled,
            RapidTriggerMode::Continuous,
        ] {
            ui.selectable_value(
                &mut value.rapid_trigger_mode,
                mode,
                rapid_trigger::rapid_trigger_mode(lang, mode),
            );
        }
    });
    for (label, distance, max) in [
        (
            lang.text("Initial deadzone", "Zona muerta inicial"),
            &mut value.rapid_trigger_deadzone_tenths_mm,
            40,
        ),
        (
            lang.text("Press sensitivity", "Sensibilidad al pulsar"),
            &mut value.rapid_trigger_press_tenths_mm,
            10,
        ),
        (
            lang.text("Release sensitivity", "Sensibilidad al soltar"),
            &mut value.rapid_trigger_release_tenths_mm,
            10,
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(label);
            ui.add(distance_slider(lang, distance, 1..=max))
                .labelled_by(label.id);
        });
    }
}

fn threshold_control(
    ui: &mut egui::Ui,
    lang: Language,
    label: &str,
    threshold: &mut ActuationThreshold,
    min: u8,
) {
    ui.horizontal_wrapped(|ui| {
        let checkbox = ui.checkbox(&mut threshold.enabled, label);
        ui.add(distance_slider(lang, &mut threshold.tenths_mm, min..=40))
            .labelled_by(checkbox.id);
    });
}

pub(super) fn distance_slider<'a>(
    lang: Language,
    value: &'a mut u8,
    range: std::ops::RangeInclusive<u8>,
) -> egui::Slider<'a> {
    egui::Slider::new(value, range)
        .clamping(egui::SliderClamping::Edits)
        .custom_formatter(move |v, _| lang.distance(v as u8))
        .custom_parser(|text| {
            Some(
                (text
                    .trim()
                    .trim_end_matches("mm")
                    .trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()?
                    * 10.0)
                    .round(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mode_has_actuation_priority_only_with_its_override_enabled() {
        assert_eq!(
            effective_actuation(false, Some(true)),
            EffectiveActuation::Profile
        );
        assert_eq!(
            effective_actuation(false, None),
            EffectiveActuation::Profile
        );
        assert_eq!(
            effective_actuation(true, Some(false)),
            EffectiveActuation::Profile
        );
        assert_eq!(
            effective_actuation(true, Some(true)),
            EffectiveActuation::GameMode
        );
        assert_eq!(effective_actuation(true, None), EffectiveActuation::Unknown);
    }
    use corsair_devices::{FlashTapPriority, FlashTapStatus};

    #[test]
    fn game_mode_draft_keeps_only_pending_properties_after_a_partial_save() {
        let expected = GameModeSettings {
            lighting_override: false,
            lighting_color: [1, 2, 3],
            brightness_tenths_percent: 1000,
            win_lock_override: false,
            switch_animation: true,
            actuation_override: false,
            actuation: None,
            flash_tap_override: FlashTapStatus {
                enabled: false,
                keys: [4, 7],
                priority: FlashTapPriority::LastKey,
            },
            flash_tap_color: [4, 5, 6],
        };
        let mut value = GameModeSettings {
            lighting_override: true,
            brightness_tenths_percent: 800,
            ..expected
        };
        value.flash_tap_override.keys = [7, 8];
        let mut drafts = GameModeDrafts {
            overrides: Some(Draft { expected, value }),
            ..Default::default()
        };
        let mut current = GameModeSettings {
            brightness_tenths_percent: 800,
            switch_animation: false,
            ..expected
        };
        current.flash_tap_override.keys[1] = 8;
        drafts.reconcile_readings(current);
        let remaining = drafts.overrides.unwrap();
        assert_eq!(remaining.expected, current);
        assert!(matches!(
            remaining.expected.override_change_count(remaining.value),
            Ok(2)
        ));
        assert!(!remaining.value.switch_animation);
        assert_eq!(remaining.value.flash_tap_override.keys, [7, 8]);
        drafts.reconcile_readings(remaining.value);
        assert!(!drafts.has_draft());
    }

    fn game_actuation_fixture() -> GameModeActuation {
        GameModeActuation {
            primary: ActuationThreshold {
                enabled: true,
                tenths_mm: 20,
            },
            primary_reset: ActuationThreshold {
                enabled: true,
                tenths_mm: 19,
            },
            secondary: ActuationThreshold {
                enabled: false,
                tenths_mm: 30,
            },
            secondary_reset: ActuationThreshold {
                enabled: false,
                tenths_mm: 29,
            },
            rapid_trigger_mode: RapidTriggerMode::Enabled,
            rapid_trigger_deadzone_tenths_mm: 10,
            rapid_trigger_press_tenths_mm: 1,
            rapid_trigger_release_tenths_mm: 1,
        }
    }

    #[test]
    fn game_mode_actuation_renders_both_thresholds_without_changing_read_values() {
        let context = egui::Context::default();
        let mut settings = game_actuation_fixture();
        let expected = settings;
        let mut output = context.run_ui(Default::default(), |ui| {
            actuation_controls(ui, Language::Spanish, &mut settings);
        });
        output.textures_delta.clear();
        assert_eq!(settings, expected);
        for label in [
            "Actuación principal",
            "Actuación secundaria",
            "Zona muerta inicial",
            "Sensibilidad al soltar",
        ] {
            assert!(
                output.shapes.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                }),
                "Missing {label}"
            );
        }
    }

    #[test]
    fn game_actuation_footer_reviews_offline_and_requires_a_matching_read_to_save() {
        let expected = game_actuation_fixture();
        let mut proposed = expected;
        proposed.primary.tenths_mm = 21;
        proposed.rapid_trigger_release_tenths_mm = 3;
        let context = egui::Context::default();
        context.style_mut_of(context.theme(), |style| style.animation_time = 0.0);
        let mut drafts = GameModeDrafts {
            actuation: Some(Draft {
                expected,
                value: proposed,
            }),
            ..Default::default()
        };
        let mut render = |current, events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(540.0, 620.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = drafts.actuation_actions(ui, Language::Spanish, current, true, false);
                },
            );
            output.textures_delta.clear();
            (output, action)
        };
        let position = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
        };
        let click = |output: &egui::FullOutput, label| {
            let pos = position(output, label).unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let (offline, _) = render(None, Vec::new());
        assert!(
            render(None, click(&offline, "Aplicar actuación"))
                .1
                .is_none()
        );
        assert!(
            render(None, click(&offline, "Revisar actuación…"))
                .1
                .is_none()
        );
        let (review, _) = render(None, Vec::new());
        for label in [
            "Actuación principal",
            "Sensibilidad al soltar",
            "Valor original",
            "Activado · 2,1 mm",
        ] {
            assert!(position(&review, label).is_some(), "Missing {label}");
        }
        assert!(position(&review, "Actuación secundaria").is_none());
        assert!(render(None, click(&review, "Volver a editar")).1.is_none());

        let changed = GameModeActuation {
            rapid_trigger_deadzone_tenths_mm: 12,
            ..expected
        };
        let (stale, _) = render(Some(changed), Vec::new());
        assert!(
            render(Some(changed), click(&stale, "Aplicar actuación"))
                .1
                .is_none()
        );
        let (reconnected, _) = render(Some(expected), Vec::new());
        assert!(matches!(
            render(Some(expected), click(&reconnected, "Aplicar actuación")).1,
            Some(Command::SaveGameModeActuation { expected: base, proposed: change })
                if base == expected && change == proposed
        ));
        let (offline, _) = render(None, Vec::new());
        assert!(
            render(None, click(&offline, "Descartar actuación"))
                .1
                .is_none()
        );
        assert!(!drafts.has_draft());
        assert!(!drafts.review_actuation);
    }
}

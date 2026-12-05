use crate::{
    App,
    language::Language,
    peripheral_editor::{Draft, draft_actions, reconcile},
    profile_settings::shortcut_labels,
    settings_search::SettingsAnchor,
    worker::Command,
};
use corsair_devices::{POLLING_RATES, PerformanceChange, PerformanceStatus};
use eframe::egui::{self, Frame, RichText};

#[derive(Default)]
pub(super) struct PerformanceDrafts {
    base: Option<Draft<u16>>,
    game: Option<Draft<u16>>,
}

impl PerformanceDrafts {
    pub(super) fn has_draft(&self) -> bool {
        self.base.is_some() || self.game.is_some()
    }

    pub(super) fn draft_locations(&self) -> impl Iterator<Item = SettingsAnchor> {
        [
            (SettingsAnchor::BasePolling, self.base.is_some()),
            (SettingsAnchor::GamePolling, self.game.is_some()),
        ]
        .into_iter()
        .filter_map(|(anchor, pending)| pending.then_some(anchor))
    }

    pub(super) fn reconcile(&mut self, status: PerformanceStatus) {
        if status.hardware_mode {
            reconcile(&mut self.base, status.polling_hz);
            reconcile(&mut self.game, status.game_polling_hz);
        }
    }
}

impl App {
    pub(super) fn performance(&mut self, ui: &mut egui::Ui) {
        let lang = self.language;
        let connected = self.control_present();
        let can_read = self.can_read_memory();
        let status = self.performance.filter(|_| connected);
        settings_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(lang.text("Active polling rate", "Sondeo activo"));
                if let Some(status) = status {
                    ui.label(
                        RichText::new(format!("{} Hz", status.active_polling_hz()))
                            .strong()
                            .color(self.accent()),
                    );
                    ui.weak(if status.game_mode && status.game_polling_override {
                        lang.text("Game Mode rate", "Frecuencia de Modo Juego")
                    } else {
                        lang.text("Base rate", "Frecuencia base")
                    });
                }
                if ui
                    .add_enabled(
                        can_read,
                        egui::Button::new(lang.text("Refresh", "Actualizar")),
                    )
                    .clicked()
                    && self.command(Command::ReadPerformance)
                {
                    self.memory_pending = true;
                }
                if self.memory_pending || connected && status.is_none() && self.card_refresh_pending
                {
                    ui.spinner();
                    ui.weak(lang.text("Waiting for keyboard…", "Esperando al teclado…"));
                }
            });
            if let Some(notice) = &self.notice {
                ui.label(notice);
            }
            if !connected && !self.memory_pending {
                ui.weak(lang.text(
                    "Connect the registered keyboard to edit its performance settings.",
                    "Conecta el teclado vinculado para editar sus ajustes de rendimiento.",
                ));
            } else if status.is_some_and(|status| !status.hardware_mode) {
                ui.label(lang.text(
                    "Switch the keyboard to hardware mode to edit these settings.",
                    "Cambia el teclado a modo hardware para editar estos ajustes.",
                ));
            }
        });
        let Some(status) = status else {
            return;
        };
        let can_edit = can_read && status.hardware_mode;
        ui.add_space(12.0);
        ui.weak(lang.text(
            "These settings apply across all onboard profiles.",
            "Estos ajustes se comparten entre todos los perfiles internos.",
        ));
        ui.add_space(5.0);
        let change = if ui.available_width() >= 760.0 {
            ui.columns(2, |columns| {
                let base = self.standard_performance(&mut columns[0], status, can_edit);
                self.game_performance(&mut columns[1], status, can_edit)
                    .or(base)
            })
        } else {
            let base = self.standard_performance(ui, status, can_edit);
            ui.add_space(12.0);
            self.game_performance(ui, status, can_edit).or(base)
        };
        ui.add_space(10.0);
        ui.weak(lang.text(
            "Changing the active rate briefly reconnects the keyboard.",
            "El teclado se reconecta brevemente cuando cambia la frecuencia activa.",
        ));
        if let Some(change) = change
            && self.command(Command::ChangePerformance {
                expected: status,
                change,
            })
        {
            self.memory_pending = true;
        }
        self.show_game_mode_settings(ui);
    }

    fn standard_performance(
        &mut self,
        ui: &mut egui::Ui,
        status: PerformanceStatus,
        editable: bool,
    ) -> Option<PerformanceChange> {
        let lang = self.language;
        settings_card(ui, |ui| {
            let heading = polling_mode_heading(ui, lang, Rate::Base, status);
            SettingsAnchor::BasePolling.scroll_to(&mut self.settings_anchor, heading);
            let change = rate_editor(
                ui,
                lang,
                Rate::Base,
                status,
                &mut self.performance_drafts.base,
                editable,
            );
            ui.separator();
            let mut win_lock = status.win_lock;
            let win_lock_available = !status.game_mode && status.known_shortcut_mask();
            let label = if status.windows_only_mask() {
                lang.text("Lock Windows key", "Bloquear tecla Win")
            } else {
                lang.text("Lock configured shortcuts", "Bloquear atajos configurados")
            };
            let changed = ui
                .add_enabled(
                    editable && win_lock_available,
                    egui::Checkbox::new(&mut win_lock, label),
                )
                .changed();
            if status.game_mode {
                ui.weak(lang.text(
                    "Turn off Game Mode to edit the normal Win lock.",
                    "Desactiva Modo Juego para ajustar el bloqueo de Win del modo normal.",
                ));
            } else if !status.known_shortcut_mask() {
                ui.weak(lang.text(
                    "Choose supported shortcuts in the active profile to use this lock.",
                    "Configura atajos compatibles en el perfil activo para utilizar el bloqueo.",
                ));
            } else if !status.windows_only_mask() {
                let shortcuts = shortcut_labels(lang)
                    .into_iter()
                    .filter(|(bit, _)| status.shortcut_mask & bit != 0)
                    .map(|(_, label)| label)
                    .collect::<Vec<_>>()
                    .join(", ");
                ui.weak(shortcuts);
            }
            changed
                .then(|| {
                    if status.windows_only_mask() {
                        PerformanceChange::WinLock(win_lock)
                    } else {
                        PerformanceChange::ShortcutLock(win_lock)
                    }
                })
                .or(change)
        })
    }

    fn game_performance(
        &mut self,
        ui: &mut egui::Ui,
        status: PerformanceStatus,
        editable: bool,
    ) -> Option<PerformanceChange> {
        let lang = self.language;
        settings_card(ui, |ui| {
            let heading = polling_mode_heading(ui, lang, Rate::Game, status);
            SettingsAnchor::GamePolling.scroll_to(&mut self.settings_anchor, heading);
            let mut enabled = status.game_mode;
            let changed_mode = ui
                .add_enabled(
                    editable,
                    egui::Checkbox::new(
                        &mut enabled,
                        lang.text("Enable Game Mode", "Activar Modo Juego"),
                    ),
                )
                .changed();
            let mut separate = status.game_polling_override;
            let changed_override = ui
                .add_enabled(
                    editable,
                    egui::Checkbox::new(
                        &mut separate,
                        lang.text("Use a separate polling rate", "Usar una frecuencia propia"),
                    ),
                )
                .changed();
            if !status.game_polling_override {
                let hz = status.polling_hz;
                ui.weak(match lang {
                    Language::English => format!("Uses the base rate · {hz} Hz"),
                    Language::Spanish => format!("Usa la frecuencia base · {hz} Hz"),
                });
            }
            let change = rate_editor(
                ui,
                lang,
                Rate::Game,
                status,
                &mut self.performance_drafts.game,
                editable,
            )
            .or(changed_override.then_some(PerformanceChange::GamePollingOverride(separate)))
            .or(changed_mode.then_some(PerformanceChange::GameMode(enabled)));
            if self
                .game_mode_settings
                .is_some_and(|settings| settings.actuation.is_some())
                && ui
                    .small_button(lang.text("Game Mode actuation…", "Actuación de Modo Juego…"))
                    .clicked()
            {
                self.open_game_mode_actuation(ui.ctx());
            }
            change
        })
    }
}

pub(super) fn settings_card<T>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> T) -> T {
    Frame::new()
        .fill(ui.visuals().window_fill)
        .stroke(ui.visuals().widgets.inactive.bg_stroke)
        .inner_margin(14)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            content(ui)
        })
        .inner
}

enum Rate {
    Base,
    Game,
}

fn polling_mode_heading(
    ui: &mut egui::Ui,
    lang: Language,
    rate: Rate,
    status: PerformanceStatus,
) -> egui::Response {
    let (label, active) = match rate {
        Rate::Base => (lang.text("Standard mode", "Modo normal"), !status.game_mode),
        Rate::Game => (lang.text("Game Mode", "Modo Juego"), status.game_mode),
    };
    ui.horizontal_wrapped(|ui| {
        let heading = ui.heading(label);
        if active {
            ui.weak(lang.text("Active", "Activo"));
        }
        heading
    })
    .inner
}

fn rate_editor(
    ui: &mut egui::Ui,
    lang: Language,
    rate: Rate,
    status: PerformanceStatus,
    draft: &mut Option<Draft<u16>>,
    editable: bool,
) -> Option<PerformanceChange> {
    let (id, label, confirmed) = match rate {
        Rate::Base => (
            "base_polling",
            lang.text("Base polling rate", "Frecuencia base"),
            status.polling_hz,
        ),
        Rate::Game => (
            "game_polling",
            lang.text("Game Mode polling rate", "Frecuencia de Modo Juego"),
            status.game_polling_hz,
        ),
    };
    let previous = draft.map_or(confirmed, |pending| pending.value);
    let mut choice = previous;
    let editing = editable && draft.is_none_or(|pending| pending.expected == confirmed);
    ui.label(RichText::new(label).strong());
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(editing, |ui| {
            egui::ComboBox::from_id_salt(id)
                .width(112.0)
                .selected_text(format!("{choice} Hz"))
                .show_ui(ui, |ui| {
                    for hz in POLLING_RATES
                        .into_iter()
                        .filter(|&hz| hz <= status.max_polling_hz)
                    {
                        ui.selectable_value(&mut choice, hz, format!("{hz} Hz"));
                    }
                })
                .response
                .on_hover_text(label);
        });
        ui.weak(format!(
            "{} {confirmed} Hz",
            lang.text("On keyboard", "En el teclado")
        ));
        if choice != previous {
            *draft = (choice != confirmed).then_some(Draft {
                expected: confirmed,
                value: choice,
            });
        }
        let pending = (*draft)?;
        let supported =
            POLLING_RATES.contains(&pending.value) && pending.value <= status.max_polling_hz;
        if !supported {
            ui.weak(lang.text(
                "Choose a rate supported by the current connection.",
                "Elige una frecuencia compatible con la conexión actual.",
            ));
        }
        draft_actions(ui, lang, draft, confirmed, editable && supported).then_some(match rate {
            Rate::Base => PerformanceChange::PollingRate(pending.value),
            Rate::Game => PerformanceChange::GamePollingRate(pending.value),
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciles_confirmed_rates_without_replacing_the_draft_baseline() {
        let mut drafts = PerformanceDrafts {
            base: Some(Draft {
                expected: 1000,
                value: 2000,
            }),
            game: Some(Draft {
                expected: 1000,
                value: 4000,
            }),
        };
        let confirmed = PerformanceStatus {
            polling_hz: 2000,
            hardware_mode: true,
            game_mode: false,
            win_lock: false,
            shortcut_mask: 1,
            game_polling_hz: 1000,
            game_polling_override: true,
            max_polling_hz: 8000,
        };
        drafts.reconcile(confirmed);
        assert!(drafts.base.is_none());
        assert_eq!(drafts.game.map(|pending| pending.value), Some(4000));
        drafts.reconcile(PerformanceStatus {
            max_polling_hz: 2000,
            game_polling_hz: 2000,
            ..confirmed
        });
        assert_eq!(drafts.game.map(|pending| pending.expected), Some(1000));
        drafts.reconcile(PerformanceStatus {
            game_polling_hz: 4000,
            hardware_mode: false,
            ..confirmed
        });
        assert!(drafts.game.is_some());
        drafts.reconcile(PerformanceStatus {
            game_polling_hz: 4000,
            ..confirmed
        });
        assert!(drafts.game.is_none());
    }

    #[test]
    fn a_polling_draft_applies_only_with_the_confirmed_baseline_and_supported_rate() {
        let context = egui::Context::default();
        let original = PerformanceStatus {
            polling_hz: 1000,
            hardware_mode: true,
            game_mode: false,
            win_lock: false,
            shortcut_mask: 1,
            game_polling_hz: 1000,
            game_polling_override: true,
            max_polling_hz: 8000,
        };
        let mut draft = Some(Draft {
            expected: 1000,
            value: 4000,
        });
        let mut render = |status, events| {
            let mut request = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    request =
                        rate_editor(ui, Language::English, Rate::Base, status, &mut draft, true)
                },
            );
            output.textures_delta.clear();
            (output.shapes, request)
        };
        for (status, should_apply) in [
            (
                PerformanceStatus {
                    polling_hz: 2000,
                    ..original
                },
                false,
            ),
            (
                PerformanceStatus {
                    max_polling_hz: 2000,
                    ..original
                },
                false,
            ),
            (original, true),
        ] {
            let (shapes, _) = render(status, vec![]);
            let pos = shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Apply" => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            let press = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            let (_, request) = render(
                status,
                vec![egui::Event::PointerMoved(pos), press(true), press(false)],
            );
            assert_eq!(
                request,
                should_apply.then_some(PerformanceChange::PollingRate(4000))
            );
        }
    }
}

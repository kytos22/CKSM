use crate::{
    language::Language,
    performance_ui::settings_card,
    profile_lighting::effect_name,
    worker::{Command, LightingRecoveryList},
};
use corsair_devices::{KeyboardId, StoredLighting};
use eframe::egui;
use std::time::SystemTime;

#[derive(Default)]
pub(super) struct LightingRecoveryEditor {
    loaded: Option<Result<LightingRecoveryList, String>>,
    loading: bool,
    selected: usize,
    confirmation: Option<usize>,
    confirmation_snapshot: Option<StoredLighting>,
}

impl LightingRecoveryEditor {
    pub(super) fn loaded(&mut self, result: Result<LightingRecoveryList, String>) {
        self.loaded = Some(result);
        self.loading = false;
        self.selected = 0;
        self.confirmation = None;
        self.confirmation_snapshot = None;
    }

    pub(super) fn edit(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        keyboard: &KeyboardId,
        lighting: &StoredLighting,
        can_save: bool,
    ) -> Option<Command> {
        if self.confirmation.is_some() && self.confirmation_snapshot.as_ref() != Some(lighting) {
            self.confirmation = None;
            self.confirmation_snapshot = None;
        }
        settings_card(ui, |ui| {
            let response =
                egui::CollapsingHeader::new(lang.text("Lighting backups", "Copias de iluminación"))
                    .id_salt("keyboard_lighting_recovery")
                    .show(ui, |ui| self.body(ui, lang, keyboard, lighting, can_save));
            response.body_returned.flatten()
        })
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        keyboard: &KeyboardId,
        lighting: &StoredLighting,
        can_save: bool,
    ) -> Option<Command> {
        let refresh = ui
            .add_enabled(
                !self.loading && self.loaded.is_some(),
                egui::Button::new(lang.text("Refresh backups", "Actualizar copias")),
            )
            .clicked();
        if refresh || (self.loaded.is_none() && !self.loading) {
            self.loading = true;
            return Some(Command::ListLightingRecovery {
                keyboard: keyboard.clone(),
                expected: lighting.clone(),
            });
        }
        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(lang.text("Loading backups…", "Cargando copias…"));
            });
            return None;
        }
        let Some(Ok(list)) = self.loaded.as_ref() else {
            if let Some(Err(error)) = self.loaded.as_ref() {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!(
                        "{} {error}",
                        lang.text(
                            "Could not load backups:",
                            "No se pudieron cargar las copias:"
                        )
                    ),
                );
                return None;
            }
            return None;
        };
        if list.legacy {
            ui.weak(lang.text(
                "Older files are available for diagnosis. Automatic restore requires a version 2 copy.",
                "Los archivos antiguos sirven para diagnóstico. La restauración automática requiere una copia de versión 2.",
            ));
        }
        if list.entries.is_empty() {
            ui.weak(lang.text(
                "No backups for this slot yet. SPM makes a copy when you replace the effect.",
                "Aún no hay copias de esta ranura. SPM guarda una al sustituir el efecto.",
            ));
            return None;
        }
        self.selected = self.selected.min(list.entries.len() - 1);
        egui::ComboBox::from_id_salt("lighting-recovery-entry")
            .selected_text(backup_label(
                lang,
                self.selected,
                list.entries[self.selected].modified,
            ))
            .show_ui(ui, |ui| {
                for (index, entry) in list.entries.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        index,
                        backup_label(lang, index, entry.modified),
                    );
                }
            });
        if self.confirmation != Some(self.selected) {
            self.confirmation = None;
            self.confirmation_snapshot = None;
        }

        let selected = &list.entries[self.selected];
        let compatible = selected.backup.matches(keyboard, lighting);
        let already_current = selected.backup.is_current(lighting);
        ui.add_space(6.0);
        ui.strong(lang.text("Current lighting", "Iluminación actual"));
        ui.label(layer_summary(lang, &lighting.layers));
        ui.separator();
        ui.strong(lang.text("Selected backup", "Copia seleccionada"));
        ui.label(layer_summary(lang, selected.backup.layers()));
        if !compatible {
            ui.weak(lang.text(
                "This backup is not compatible with the current keyboard slot.",
                "Esta copia no es compatible con la ranura actual del teclado.",
            ));
        } else if already_current {
            ui.weak(lang.text(
                "This backup already matches the current slot.",
                "Esta copia ya coincide con la ranura actual.",
            ));
        }

        if self.confirmation.is_some() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} {}?",
                    lang.text(
                        "Replace all lighting in slot",
                        "¿Sustituir toda la iluminación de la ranura"
                    ),
                    lighting.profile.slot,
                ),
            );
            let mut command = None;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        can_save && compatible && !already_current,
                        egui::Button::new(lang.text("Confirm restore", "Confirmar restauración"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked()
                {
                    command = Some(Command::RestoreLighting {
                        expected: lighting.clone(),
                        backup: selected.backup.clone(),
                    });
                }
                if ui.button(lang.text("Cancel", "Cancelar")).clicked() {
                    self.confirmation = None;
                    self.confirmation_snapshot = None;
                }
            });
            if command.is_some() {
                self.confirmation = None;
                self.confirmation_snapshot = None;
            }
            return command;
        }

        if ui
            .add_enabled(
                can_save && compatible && !already_current,
                egui::Button::new(lang.text("Review restore…", "Revisar restauración…"))
                    .fill(ui.visuals().selection.bg_fill),
            )
            .clicked()
        {
            self.confirmation = Some(self.selected);
            self.confirmation_snapshot = Some(lighting.clone());
        }
        None
    }
}

fn backup_label(lang: Language, index: usize, modified: Option<SystemTime>) -> String {
    format!(
        "{} {} · {}",
        lang.text("Backup", "Copia"),
        index + 1,
        modified.map_or_else(
            || lang.text("date unknown", "fecha desconocida").to_owned(),
            |time| lang.relative_time(time),
        ),
    )
}

fn layer_summary(lang: Language, layers: &[corsair_devices::LightingLayer]) -> String {
    if layers.is_empty() {
        return lang.text("No layers", "Sin capas").to_owned();
    }
    let names = layers
        .iter()
        .take(3)
        .map(|layer| {
            let name = effect_name(lang, layer.effect);
            let Some(parameters) = layer.parameters.as_ref() else {
                return name.to_owned();
            };
            if parameters.flags & 0x02 != 0 || parameters.colors.is_empty() {
                return name.to_owned();
            }
            let colors = parameters
                .colors
                .iter()
                .take(2)
                .map(|&[r, g, b, _]| format!("#{r:02X}{g:02X}{b:02X}"))
                .collect::<Vec<_>>()
                .join(" / ");
            format!("{name} {colors}")
        })
        .collect::<Vec<_>>()
        .join(" · ");
    if layers.len() > 3 {
        format!(
            "{} {} · {names} · +{}",
            layers.len(),
            lang.text("layers", "capas"),
            layers.len() - 3,
        )
    } else if layers.len() > 1 {
        format!(
            "{} {} · {names}",
            layers.len(),
            lang.text("layers", "capas"),
        )
    } else {
        names
    }
}

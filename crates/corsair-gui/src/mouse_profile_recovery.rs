use crate::{
    language::Language,
    performance_ui::settings_card,
    peripherals::{
        MouseEdit, MouseOnboardValues, MouseProfileBackup, MouseProfileRecoverySnapshot,
    },
};
use eframe::egui;

#[derive(Default)]
pub(super) struct ProfileRecovery {
    loaded: Option<LoadedBackups>,
    selected: usize,
    confirmation: Option<usize>,
}

struct LoadedBackups {
    profile: MouseProfileRecoverySnapshot,
    backups: Result<Vec<MouseProfileBackup>, String>,
}

impl ProfileRecovery {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseProfileRecoverySnapshot,
        editable: bool,
    ) -> Option<MouseEdit> {
        settings_card(ui, |ui| {
            let response =
                egui::CollapsingHeader::new(lang.text("Profile backups", "Copias de seguridad"))
                    .id_salt("mouse_profile_recovery")
                    .show(ui, |ui| self.body(ui, lang, profile, editable));
            response.body_returned.flatten()
        })
    }

    fn reload(&mut self, profile: &MouseProfileRecoverySnapshot) {
        self.loaded = Some(LoadedBackups {
            profile: profile.clone(),
            backups: profile.load_backups(),
        });
        self.selected = 0;
        self.confirmation = None;
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        profile: &MouseProfileRecoverySnapshot,
        editable: bool,
    ) -> Option<MouseEdit> {
        let load = self
            .loaded
            .as_ref()
            .is_none_or(|loaded| !loaded.profile.same_revision(profile));
        if ui
            .button(lang.text("Refresh backups", "Actualizar copias"))
            .clicked()
            || load
        {
            self.reload(profile);
        }
        let loaded = self.loaded.as_ref()?;
        let Ok(backups) = &loaded.backups else {
            ui.colored_label(
                ui.visuals().error_fg_color,
                lang.text(
                    "Could not load backups. Refresh to try again.",
                    "No se pudieron cargar las copias. Actualiza para volver a intentarlo.",
                ),
            );
            return None;
        };
        if backups.is_empty() {
            ui.weak(lang.text(
                "SPM creates a backup the next time it saves changes to this slot.",
                "SPM creará una copia la próxima vez que guardes cambios en esta ranura.",
            ));
            return None;
        }
        egui::ComboBox::from_id_salt("mouse_profile_recovery_backup")
            .selected_text(backup_label(self.selected, &backups[self.selected], lang))
            .show_ui(ui, |ui| {
                for (index, backup) in backups.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        index,
                        backup_label(index, backup, lang),
                    );
                }
            });

        let backup = &backups[self.selected];
        let already_current = backup.matches_current(profile);
        ui.add_space(6.0);
        ui.label(format!(
            "{} {}",
            lang.text("Target slot", "Ranura de destino"),
            profile.sector
        ));
        ui.strong(lang.text("Current profile", "Perfil actual"));
        ui.label(snapshot_summary(profile, lang));
        ui.separator();
        ui.strong(lang.text("Selected backup", "Copia seleccionada"));
        ui.label(values_summary(&backup.values, lang));
        if already_current {
            ui.weak(lang.text(
                "Already matches the current profile.",
                "Ya coincide con el perfil actual.",
            ));
        } else if let Some(current) = &profile.values {
            ui.weak(difference_summary(current, &backup.values, lang));
        }

        if self.confirmation != Some(self.selected) {
            self.confirmation = None;
        }
        if self.confirmation.is_some() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} {}?",
                    lang.text(
                        "Restore this backup to slot",
                        "¿Restaurar esta copia en la ranura"
                    ),
                    profile.sector
                ),
            );
            let mut result = None;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        editable,
                        egui::Button::new(lang.text("Confirm restore", "Confirmar restauración"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked()
                {
                    result = Some(MouseEdit::RestoreBackup {
                        expected: Box::new(profile.clone()),
                        backup: Box::new(backup.clone()),
                    });
                    self.confirmation = None;
                }
                if ui.button(lang.text("Cancel", "Cancelar")).clicked() {
                    self.confirmation = None;
                }
            });
            return result;
        }

        if ui
            .add_enabled(
                editable && !already_current,
                egui::Button::new(
                    lang.text("Restore selected backup…", "Restaurar copia seleccionada…"),
                )
                .fill(ui.visuals().selection.bg_fill),
            )
            .clicked()
        {
            self.confirmation = Some(self.selected);
        }
        None
    }
}

fn backup_label(index: usize, backup: &MouseProfileBackup, lang: Language) -> String {
    format!(
        "{} {} · {}",
        lang.text("Backup", "Copia"),
        index + 1,
        backup.modified.map_or_else(
            || lang.text("date unknown", "fecha desconocida").to_owned(),
            |modified| lang.relative_time(modified),
        )
    )
}

fn snapshot_summary(snapshot: &MouseProfileRecoverySnapshot, lang: Language) -> String {
    match &snapshot.values {
        Some(values) => values_summary(values, lang),
        None => lang
            .text(
                "Current profile could not be decoded.",
                "No se pudo descodificar el perfil actual.",
            )
            .to_owned(),
    }
}

fn values_summary(values: &MouseOnboardValues, lang: Language) -> String {
    let name = values
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(lang.text("Unnamed profile", "Perfil sin nombre"));
    let dpi = values
        .stages
        .iter()
        .enumerate()
        .filter_map(|(index, stage)| stage.map(|stage| (index, stage)))
        .map(|(index, stage)| {
            let marker = if index == usize::from(values.default_stage) {
                " *"
            } else {
                ""
            };
            let value = stage
                .y
                .filter(|y| *y != stage.x)
                .map_or_else(|| stage.x.to_string(), |y| format!("{} × {y}", stage.x));
            format!("{value}{marker}")
        })
        .collect::<Vec<_>>()
        .join(" / ");
    format!(
        "{name} · {} {} · USB {} Hz · LIGHTSPEED {} Hz",
        lang.text(
            "DPI stages (* default)",
            "Niveles de DPI (* predeterminado)"
        ),
        if dpi.is_empty() {
            lang.text("unavailable", "no disponibles").into()
        } else {
            dpi
        },
        values.wired_hz,
        values.wireless_hz,
    )
}

fn difference_summary(
    current: &MouseOnboardValues,
    saved: &MouseOnboardValues,
    lang: Language,
) -> String {
    let mut differences = Vec::new();
    if current.name != saved.name {
        differences.push(lang.text("name", "nombre"));
    }
    if current.stages != saved.stages
        || current.default_stage != saved.default_stage
        || current.shift_stage != saved.shift_stage
    {
        differences.push(lang.text("DPI", "DPI"));
    }
    if current.wired_hz != saved.wired_hz || current.wireless_hz != saved.wireless_hz {
        differences.push(lang.text("report rates", "frecuencias"));
    }
    if current.buttons != saved.buttons {
        differences.push(lang.text("button mappings", "asignaciones de botones"));
    }
    if current.power_save_s != saved.power_save_s || current.power_off_s != saved.power_off_s {
        differences.push(lang.text("timers", "temporizadores"));
    }
    if current.angle_snapping != saved.angle_snapping
        || current.bunny_hopping_ms != saved.bunny_hopping_ms
    {
        differences.push(lang.text("optional features", "opciones adicionales"));
    }
    if differences.is_empty() {
        lang.text(
            "Other slot data differs",
            "Difieren otros datos de la ranura",
        )
        .into()
    } else {
        format!(
            "{} {}",
            lang.text("Differs in", "Diferencias en"),
            differences.join(", ")
        )
    }
}

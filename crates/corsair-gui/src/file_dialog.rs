use crate::{App, worker::Command};
use corsair_profiles::ActuationBackup;
use std::path::PathBuf;

pub(super) enum FileAction {
    OpenActuation,
    ExportActuation(ActuationBackup),
    OpenWorkspace,
    ExportWorkspace,
}

impl App {
    pub(super) fn show_file_dialog(&mut self, frame: &eframe::Frame) {
        let Some(action) = self.file_action.take() else {
            return;
        };
        let lang = self.language;
        let (title, file_name) = match &action {
            FileAction::OpenActuation => (
                lang.text("Open actuation backup", "Abrir copia de actuación"),
                None,
            ),
            FileAction::ExportActuation(backup) => (
                lang.text("Export actuation backup", "Exportar copia de actuación"),
                Some(format!(
                    "k70-actuation-slot-{}.json",
                    backup.table().profile.slot
                )),
            ),
            FileAction::OpenWorkspace => (
                lang.text("Open workspace profile", "Abrir perfil de trabajo"),
                None,
            ),
            FileAction::ExportWorkspace => (
                lang.text("Export workspace profile", "Exportar perfil de trabajo"),
                Some("k70-profile.json".to_owned()),
            ),
        };
        let path = match choose_json_path(frame, title, file_name.as_deref()) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                let message = Some(format!(
                    "{} · {error}",
                    lang.text(
                        "Could not open the file picker",
                        "No se pudo abrir el selector de archivos"
                    )
                ));
                match action {
                    FileAction::OpenActuation | FileAction::ExportActuation(_) => {
                        self.actuation_file_notice = message;
                    }
                    FileAction::OpenWorkspace | FileAction::ExportWorkspace => {
                        self.workspace_file_notice = message;
                    }
                }
                return;
            }
        };
        let command = match action {
            FileAction::OpenActuation => Command::OpenActuationBackup(path),
            FileAction::ExportActuation(backup) => Command::ExportActuationBackup(path, backup),
            FileAction::OpenWorkspace => {
                self.workspace_file_notice = Some(match corsair_profiles::load(&path) {
                    Ok(profile) => {
                        self.profile = profile.clone();
                        self.follow_device_layout = false;
                        self.saved = profile;
                        self.rgb_selection.clear();
                        lang.text("Workspace profile opened.", "Perfil de trabajo abierto.")
                            .into()
                    }
                    Err(error) => error.to_string(),
                });
                return;
            }
            FileAction::ExportWorkspace => {
                let mut profile = self.profile.clone();
                if let Some(snapshot) = &self.snapshot {
                    profile.device_snapshot = Some(snapshot.clone());
                }
                self.workspace_file_notice =
                    Some(match corsair_profiles::export(&path, &profile) {
                        Ok(()) => {
                            self.saved = profile.clone();
                            self.profile = profile;
                            lang.text(
                                "Workspace profile exported.",
                                "Perfil de trabajo exportado.",
                            )
                            .into()
                        }
                        Err(corsair_profiles::Error::Exists) => existing_file(lang),
                        Err(error) => error.to_string(),
                    });
                return;
            }
        };
        if self.command(command) {
            self.memory_pending = true;
            self.actuation_file_notice = None;
        }
    }
}

pub(super) fn existing_file(lang: crate::language::Language) -> String {
    lang.text(
        "That file already exists. Export again with a new name.",
        "Ese archivo ya existe. Vuelve a exportar con un nombre nuevo.",
    )
    .into()
}

#[cfg(windows)]
fn choose_json_path(
    frame: &eframe::Frame,
    title: &str,
    file_name: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    use raw_window_handle::HasWindowHandle;

    let handle = frame.window_handle().map_err(|error| error.to_string())?;
    corsair_hid::file_dialog::choose_json_file(handle, title, file_name)
        .map_err(|error| error.to_string())
}

#[cfg(not(windows))]
fn choose_json_path(
    _frame: &eframe::Frame,
    _title: &str,
    _file_name: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    Err("The file picker requires Windows".into())
}

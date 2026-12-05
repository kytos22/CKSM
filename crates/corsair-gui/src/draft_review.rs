use crate::{language::Language, peripheral_editor::Draft};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Saved,
    Draft,
}

pub(super) struct Conflict {
    pub setting: String,
    pub original: String,
    pub saved: String,
    pub draft: String,
    pub can_keep: bool,
}

pub(super) struct Merge<'a> {
    choices: &'a [Option<Choice>],
    conflicts: Vec<Conflict>,
}

impl<'a> Merge<'a> {
    pub(super) fn new(choices: &'a [Option<Choice>]) -> Self {
        Self {
            choices,
            conflicts: Vec::new(),
        }
    }

    pub(super) fn value<T: Clone + Eq>(
        &mut self,
        setting: impl Into<String>,
        (original, saved, draft): (&T, &T, &T),
        describe: impl Fn(&T) -> String,
        can_keep: bool,
    ) -> T {
        if draft == original || draft == saved {
            return saved.clone();
        }
        if saved == original && can_keep {
            return draft.clone();
        }
        let index = self.conflicts.len();
        self.conflicts.push(Conflict {
            setting: setting.into(),
            original: describe(original),
            saved: describe(saved),
            draft: describe(draft),
            can_keep,
        });
        if can_keep && self.choices.get(index) == Some(&Some(Choice::Draft)) {
            draft.clone()
        } else {
            saved.clone()
        }
    }

    pub(super) fn into_conflicts(self) -> Vec<Conflict> {
        self.conflicts
    }
}

pub(super) fn conflict_row(
    ui: &mut egui::Ui,
    lang: Language,
    conflict: Conflict,
    choice: &mut Option<Choice>,
    saved_label: &str,
) {
    ui.strong(conflict.setting);
    ui.weak(format!(
        "{} · {}",
        lang.text("Original value", "Valor original"),
        conflict.original,
    ));
    ui.columns(2, |columns| {
        columns[0].selectable_value(choice, Some(Choice::Saved), saved_label);
        columns[0].label(conflict.saved);
        columns[1].add_enabled_ui(conflict.can_keep, |ui| {
            ui.selectable_value(
                choice,
                Some(Choice::Draft),
                lang.text("Keep draft", "Conservar el borrador"),
            );
        });
        columns[1].label(conflict.draft);
    });
    if !conflict.can_keep {
        ui.weak(lang.text(
            "Use the current device value for this setting.",
            "Usa el valor actual del dispositivo para este ajuste.",
        ));
    }
    ui.separator();
}

pub(super) fn review_field<T: Copy + Eq>(
    ui: &mut egui::Ui,
    lang: Language,
    setting: &str,
    draft: &mut Option<Draft<T>>,
    current: Option<(T, Option<T>)>,
    editable: bool,
    describe: impl Fn(T) -> String,
) {
    let Some(pending) = *draft else {
        return;
    };
    let label = ui.strong(setting);
    let changed = current.is_some_and(|(value, _)| value != pending.expected);
    if changed {
        ui.weak(format!(
            "{} · {}",
            lang.text("Original value", "Valor original"),
            describe(pending.expected),
        ));
    }
    ui.columns(2, |columns| {
        columns[0].weak(if current.is_some() {
            lang.text("On device", "En el dispositivo")
        } else {
            lang.text("Original value", "Valor original")
        });
        columns[0].label(describe(
            current.map_or(pending.expected, |(value, _)| value),
        ));
        columns[1].weak(lang.text("Draft", "Borrador"));
        columns[1].strong(describe(pending.value));
    });
    ui.horizontal_wrapped(|ui| {
        let reset = if changed {
            lang.text("Use device value", "Usar valor del dispositivo")
        } else {
            lang.text("Restore", "Restaurar")
        };
        if ui
            .add_enabled(editable, egui::Button::new(reset))
            .labelled_by(label.id)
            .clicked()
        {
            *draft = None;
            ui.ctx().request_repaint();
        }
        if let Some((expected, proposed)) = current.filter(|_| changed)
            && ui
                .add_enabled(
                    editable && proposed.is_some(),
                    egui::Button::new(
                        lang.text("Keep draft value", "Conservar el valor del borrador"),
                    ),
                )
                .labelled_by(label.id)
                .clicked()
            && let Some(value) = proposed
        {
            *draft = (value != expected).then_some(Draft { expected, value });
            ui.ctx().request_repaint();
        }
    });
    if current.is_some_and(|(_, proposed)| proposed.is_none()) {
        ui.weak(lang.text(
            "The draft value is unavailable with the current device settings.",
            "El valor del borrador no está disponible con los ajustes actuales del dispositivo.",
        ));
    }
    ui.separator();
}

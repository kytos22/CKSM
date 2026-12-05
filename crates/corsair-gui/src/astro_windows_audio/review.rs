use crate::{draft_review::review_field, language::Language, peripheral_editor::Draft};
use corsair_hid::audio::{Endpoint, EndpointLevel};
use eframe::egui;

use super::{ChannelDraft, WindowsAudioDrafts};

impl WindowsAudioDrafts {
    pub(super) fn review(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        pending: &[(String, Option<&Endpoint>)],
        saving: bool,
    ) {
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let modal =
            egui::Modal::new(ui.scope_id().with("windows-channel-review")).show(ctx, |ui| {
                ui.set_width((viewport.width() - 48.0).clamp(280.0, 530.0));
                ui.heading(lang.text("Review Windows audio", "Revisar audio de Windows"));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((viewport.height() - 135.0).clamp(100.0, 395.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for capture in [false, true] {
                            let rows = pending
                                .iter()
                                .filter_map(|(id, endpoint)| {
                                    let draft = self.channels.get(id)?;
                                    (draft.capture == capture).then_some((id, *endpoint))
                                })
                                .collect::<Vec<_>>();
                            if rows.is_empty() {
                                continue;
                            }
                            ui.heading(if capture {
                                lang.text("Recording", "Grabación")
                            } else {
                                lang.text("Playback", "Reproducción")
                            });
                            for (id, endpoint) in rows {
                                if let Some(draft) = self.channels.get_mut(id) {
                                    ui.push_id(id, |ui| {
                                        review_channel(ui, lang, draft, endpoint, !saving)
                                    });
                                }
                            }
                        }
                    });
                ui.separator();
                ui.button(lang.text("Back to editing", "Volver a editar"))
                    .clicked()
            });
        self.channels.retain(|_, draft| !draft.is_empty());
        self.review_open = !modal.inner
            && !modal.should_close()
            && pending.iter().any(|(id, _)| self.channels.contains_key(id));
    }
}

fn review_channel(
    ui: &mut egui::Ui,
    lang: Language,
    draft: &mut ChannelDraft,
    endpoint: Option<&Endpoint>,
    editable: bool,
) {
    ui.strong(&draft.name);
    if endpoint.is_none() {
        ui.weak(lang.text("Channel unavailable", "Canal no disponible"));
    }
    let level = endpoint.and_then(|endpoint| endpoint.level);
    let level_name = if draft.capture {
        lang.text("Input level", "Nivel de entrada")
    } else {
        lang.text("Volume", "Volumen")
    };
    review_level(ui, lang, level_name, &mut draft.volume, level, editable);
    let mut mute = draft
        .mute
        .map(|(expected, value)| Draft { expected, value });
    let current_mute = endpoint
        .and_then(|endpoint| endpoint.muted)
        .zip(mute)
        .map(|(value, pending)| (value, Some(pending.value)));
    review_field(
        ui,
        lang,
        lang.text("Windows mute", "Silencio de Windows"),
        &mut mute,
        current_mute,
        editable,
        |muted| {
            if muted {
                lang.text("Muted", "Silenciado")
            } else {
                lang.text("Unmuted", "Con sonido")
            }
            .to_owned()
        },
    );
    draft.mute = mute.map(|pending| (pending.expected, pending.value));
    ui.add_space(6.0);
}

fn review_level(
    ui: &mut egui::Ui,
    lang: Language,
    level_name: &str,
    draft: &mut Option<(EndpointLevel, u8)>,
    actual: Option<EndpointLevel>,
    editable: bool,
) {
    let Some((original, proposed)) = *draft else {
        return;
    };
    let label = ui.label(level_name);
    let changed = actual.filter(|&level| level != original);
    if changed.is_some() {
        ui.weak(format!(
            "{} · {}%",
            lang.text("Original value", "Valor original"),
            original.percent(),
        ));
    }
    ui.columns(2, |columns| {
        columns[0].weak(if actual.is_some() {
            lang.text("In Windows", "En Windows")
        } else {
            lang.text("Original value", "Valor original")
        });
        columns[0].label(format!("{}%", actual.unwrap_or(original).percent()));
        columns[1].weak(lang.text("Draft", "Borrador"));
        columns[1].strong(format!("{proposed}%"));
    });
    ui.horizontal_wrapped(|ui| {
        let restore = if changed.is_some() {
            lang.text("Use Windows level", "Usar nivel de Windows")
        } else {
            lang.text("Restore level", "Restaurar nivel")
        };
        if ui
            .add_enabled(editable, egui::Button::new(restore))
            .labelled_by(label.id)
            .clicked()
        {
            *draft = None;
            ui.ctx().request_repaint();
        } else if let Some(level) = changed
            && ui
                .add_enabled(
                    editable,
                    egui::Button::new(
                        lang.text("Keep draft level", "Conservar el nivel del borrador"),
                    ),
                )
                .labelled_by(label.id)
                .clicked()
        {
            *draft = (level.percent() != proposed).then_some((level, proposed));
            ui.ctx().request_repaint();
        }
    });
}

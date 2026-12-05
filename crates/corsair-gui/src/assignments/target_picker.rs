use crate::{keyboard, language::Language};
use corsair_devices::{StoredMediaKey, StoredRemapTarget, is_stored_remap_key};
use corsair_profiles::Layout;
use eframe::egui;
use std::collections::BTreeSet;

use super::{key_name, media_label, original_action, remap_menu};

#[derive(Default)]
pub(super) struct TargetPicker {
    open: bool,
    media: bool,
    filter: String,
    focus_search: bool,
}

impl TargetPicker {
    pub(super) fn open(&mut self, current: Option<StoredRemapTarget>) {
        *self = Self {
            open: true,
            media: matches!(current, Some(StoredRemapTarget::Media(_))),
            focus_search: true,
            ..Self::default()
        };
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        keys: &[(u16, &'static str)],
        (source, secondary): (u8, bool),
        target: &mut Option<StoredRemapTarget>,
        editable: bool,
    ) {
        if !self.open {
            return;
        }
        let ctx = ui.ctx();
        let viewport = ctx.content_rect();
        let modal = egui::Modal::new(ui.scope_id().with("remap-action-picker")).show(ctx, |ui| {
            ui.set_width((viewport.width() - 48.0).clamp(270.0, 900.0));
            ui.heading(lang.text("Choose action", "Elegir acción"));
            let name = key_name(keys, source);
            let point = if secondary {
                lang.text("Secondary", "Secundaria")
            } else {
                lang.text("Primary", "Principal")
            };
            ui.strong(format!("{name} · {point}"));
            ui.add_space(6.0);
            let placeholder =
                lang.text("Search for a key or action", "Busca una tecla o una acción");
            let search = ui
                .add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text(placeholder)
                        .desired_width(280.0),
                )
                .accessible_name(placeholder);
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            let filter = keyboard::search_text(&self.filter);
            if filter.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.media, false, lang.text("Keyboard", "Teclado"));
                    ui.selectable_value(&mut self.media, true, lang.text("Media", "Multimedia"));
                });
            }
            ui.add_space(6.0);
            let picked = ui
                .add_enabled_ui(editable, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height((viewport.height() - 200.0).clamp(115.0, 460.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let exclude = (!secondary).then_some(source);
                            if !filter.is_empty() {
                                return remap_menu(ui, lang, keys, exclude, &filter, target);
                            }
                            if self.media {
                                let mut picked = false;
                                for action in StoredMediaKey::ALL {
                                    picked |= ui
                                        .selectable_value(
                                            target,
                                            Some(StoredRemapTarget::Media(action)),
                                            media_label(lang, action),
                                        )
                                        .clicked();
                                }
                                picked
                            } else {
                                choose_key(ui, lang, keys, exclude, target)
                            }
                        })
                        .inner
                })
                .inner;
            ui.separator();
            let (restore, cancel) = ui
                .horizontal_wrapped(|ui| {
                    let restore = ui
                        .add_enabled(
                            editable,
                            egui::Button::new(original_action(lang, keys, source, secondary)),
                        )
                        .clicked();
                    let cancel = ui.button(lang.text("Cancel", "Cancelar")).clicked();
                    (restore, cancel)
                })
                .inner;
            if restore {
                *target = None;
            }
            picked || restore || cancel
        });
        if modal.inner || modal.should_close() {
            self.open = false;
            ui.ctx().request_repaint();
        }
    }
}

fn choose_key(
    ui: &mut egui::Ui,
    lang: Language,
    keys: &[(u16, &'static str)],
    exclude: Option<u8>,
    target: &mut Option<StoredRemapTarget>,
) -> bool {
    let available = keys
        .iter()
        .filter_map(|&(usage, _)| {
            let key = u8::try_from(usage).ok()?;
            (Some(key) != exclude && is_stored_remap_key(key)).then_some(usage)
        })
        .collect();
    let marked = match target {
        Some(StoredRemapTarget::Key(key)) => BTreeSet::from([u16::from(*key)]),
        _ => BTreeSet::new(),
    };
    let mut picked = BTreeSet::new();
    keyboard::show(
        ui,
        Layout::IsoEs,
        &mut picked,
        keyboard::View::Pick {
            available: &available,
            marked: &marked,
            mark_label: lang.text("Current choice", "Acción seleccionada"),
            pending: None,
        },
        ui.visuals().selection.stroke.color,
        lang,
    );
    if let Some(key) = picked.first() {
        *target = Some(StoredRemapTarget::Key(*key as u8));
        true
    } else {
        false
    }
}

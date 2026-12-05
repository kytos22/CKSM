use crate::{
    App, AstroSection, HomeDevice, Page,
    astro_eq_presets::EqTarget,
    language::Language,
    mouse_profile_editor::MouseSection,
    peripheral_editor::{MouseDraftContext, mouse_connection_label},
    profile_settings::slot_label,
    settings_search::SettingsAnchor,
};
use eframe::egui;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DraftDialog {
    #[default]
    Closed,
    Review,
    ConfirmExit,
    ExitConfirmed,
}

impl DraftDialog {
    pub(super) fn is_open(self) -> bool {
        matches!(self, Self::Review | Self::ConfirmExit)
    }

    fn intercept_close(&mut self, pending: bool, ctx: &egui::Context) -> bool {
        if pending && *self != Self::ExitConfirmed {
            *self = Self::ConfirmExit;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            true
        } else {
            false
        }
    }

    fn confirm_exit(&mut self, ctx: &egui::Context) {
        *self = Self::ExitConfirmed;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Location {
    Section(SettingsAnchor),
    Backup,
    KeyboardSlot(u8, SettingsAnchor),
    MouseProfile(u16, MouseSection, SettingsAnchor),
    MouseSoftware(MouseSection, bool),
    Equalizer(EqTarget),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Destination {
    device: HomeDevice,
    page: Page,
    location: Location,
}

struct Entry {
    destination: Destination,
    label: String,
}

struct Group {
    device_name: &'static str,
    entries: Vec<Entry>,
}

fn draft_label(lang: Language) -> &'static str {
    lang.text("Unapplied changes", "Cambios sin aplicar")
}

fn draft_list(ui: &mut egui::Ui, lang: Language, groups: &[Group]) -> Option<Destination> {
    let mut selected = None;
    if groups.is_empty() {
        ui.weak(lang.text(
            "All changes are up to date.",
            "Todos los cambios están al día.",
        ));
    }
    for (index, group) in groups.iter().enumerate() {
        if index != 0 {
            ui.add_space(8.0);
            ui.separator();
        }
        ui.strong(group.device_name);
        for entry in &group.entries {
            if ui
                .add_sized(
                    [ui.available_width(), 32.0],
                    egui::Button::new("").left_text(&entry.label).wrap(),
                )
                .clicked()
            {
                selected = Some(entry.destination);
            }
        }
    }
    selected
}

impl App {
    pub(super) fn has_pending_drafts(&self) -> bool {
        HomeDevice::ALL.into_iter().any(|device| {
            self.is_registered(device)
                && Page::for_device(device).iter().any(|&page| {
                    let (pending, slots) = self.page_drafts(page);
                    pending || !slots.is_empty()
                })
        })
    }

    pub(super) fn open_drafts(&mut self) {
        self.settings_search.close();
        self.draft_dialog = DraftDialog::Review;
    }

    pub(super) fn review_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested()) {
            let pending = self.has_pending_drafts();
            if self.draft_dialog.intercept_close(pending, ctx) {
                self.settings_search.close();
                egui::Popup::close_all(ctx);
            }
        }
    }

    fn draft_groups(&self) -> Vec<Group> {
        let lang = self.language;
        HomeDevice::ALL
            .into_iter()
            .filter(|&device| self.is_registered(device))
            .filter_map(|device| {
                let mut entries = Vec::new();
                for &page in Page::for_device(device) {
                    let title = page.name(lang);
                    let mut add = |location, detail: Option<String>| {
                        entries.push(Entry {
                            destination: Destination {
                                device,
                                page,
                                location,
                            },
                            label: detail.map_or_else(
                                || title.to_owned(),
                                |detail| format!("{title} · {detail}"),
                            ),
                        });
                    };
                    let (pending, slots) = self.page_drafts(page);
                    if pending {
                        match page {
                            Page::Actuation => add(
                                Location::Backup,
                                Some(lang.text("Backup preview", "Vista de copia").into()),
                            ),
                            Page::Rgb => add(
                                Location::Section(SettingsAnchor::PageTop),
                                Some(
                                    lang.text("Keyboard brightness", "Brillo del teclado")
                                        .into(),
                                ),
                            ),
                            Page::MousePerformance => {
                                for (section, wireless) in
                                    self.peripheral_editors.mouse_software_drafts()
                                {
                                    add(
                                        Location::MouseSoftware(section, wireless),
                                        Some(format!(
                                            "{} · {}",
                                            mouse_connection_label(lang, wireless),
                                            section.label(lang)
                                        )),
                                    );
                                }
                            }
                            Page::Performance => {
                                for anchor in self
                                    .performance_drafts
                                    .draft_locations()
                                    .chain(self.game_mode_drafts.draft_locations())
                                {
                                    let name = match anchor {
                                        SettingsAnchor::BasePolling => {
                                            lang.text("Base polling", "Sondeo base")
                                        }
                                        SettingsAnchor::GamePolling => {
                                            lang.text("Game Mode polling", "Sondeo de Modo Juego")
                                        }
                                        SettingsAnchor::GameOverrides => lang
                                            .text("Game Mode overrides", "Ajustes de Modo Juego"),
                                        SettingsAnchor::GameActuation => lang
                                            .text("Game Mode actuation", "Actuación de Modo Juego"),
                                        _ => title,
                                    };
                                    add(Location::Section(anchor), Some(name.into()));
                                }
                            }
                            Page::HeadsetAudio(AstroSection::Equalizer) => {
                                for target in self
                                    .peripheral_editors
                                    .headset_drafts()
                                    .pending_equalizers()
                                {
                                    add(
                                        Location::Equalizer(target),
                                        Some(target.name(lang).into()),
                                    );
                                }
                            }
                            Page::HeadsetAudio(AstroSection::WindowsAudio) => {
                                for capture in self
                                    .peripheral_editors
                                    .headset_drafts()
                                    .pending_windows_directions()
                                {
                                    let (anchor, label) = if capture {
                                        (
                                            SettingsAnchor::WindowsRecording,
                                            lang.text("Recording", "Grabación"),
                                        )
                                    } else {
                                        (
                                            SettingsAnchor::WindowsPlayback,
                                            lang.text("Playback", "Reproducción"),
                                        )
                                    };
                                    add(Location::Section(anchor), Some(label.into()));
                                }
                            }
                            Page::HeadsetAudio(
                                section @ (AstroSection::Listening | AstroSection::Microphone),
                            ) => {
                                if self
                                    .peripheral_editors
                                    .headset_drafts()
                                    .has_hardware_draft(section)
                                {
                                    add(Location::Section(SettingsAnchor::PageTop), None);
                                }
                            }
                            _ => add(Location::Section(SettingsAnchor::PageTop), None),
                        }
                    }
                    for slot in slots {
                        if page.uses_keyboard_edit_profile() {
                            let slot = slot as u8;
                            let name = slot_label(lang, &self.slots, slot);
                            if page == Page::Actuation {
                                if self.has_primary_actuation_draft(slot) {
                                    let label =
                                        lang.text("Primary actuation", "Actuación principal");
                                    add(
                                        Location::KeyboardSlot(slot, SettingsAnchor::PageTop),
                                        Some(format!("{name} · {label}")),
                                    );
                                }
                                if self.advanced_actuation_editor.has_draft(slot) {
                                    let label =
                                        lang.text("Secondary & reset", "Secundaria y rearme");
                                    add(
                                        Location::KeyboardSlot(
                                            slot,
                                            SettingsAnchor::SecondaryActuation,
                                        ),
                                        Some(format!("{name} · {label}")),
                                    );
                                }
                            } else if page == Page::Profiles {
                                for anchor in self.profile_settings_editor.draft_locations(slot) {
                                    let label = if anchor == SettingsAnchor::ProfileName {
                                        lang.text("Profile name", "Nombre del perfil")
                                    } else {
                                        lang.text("Profile settings", "Ajustes del perfil")
                                    };
                                    add(
                                        Location::KeyboardSlot(slot, anchor),
                                        Some(format!("{name} · {label}")),
                                    );
                                }
                            } else {
                                let anchor = if page == Page::Rgb {
                                    SettingsAnchor::KeyboardLighting
                                } else {
                                    SettingsAnchor::PageTop
                                };
                                add(Location::KeyboardSlot(slot, anchor), Some(name));
                            }
                        } else if page == Page::MouseButtons {
                            add(
                                Location::MouseProfile(
                                    slot,
                                    MouseSection::Buttons,
                                    SettingsAnchor::PageTop,
                                ),
                                Some(self.mouse_profile_label(slot)),
                            );
                        } else if page == Page::MousePerformance {
                            let name = self.mouse_profile_label(slot);
                            let drafts = self.peripheral_editors.mouse_onboard_drafts();
                            if drafts.has_name_draft(slot) {
                                let label = lang.text("Profile name", "Nombre del perfil");
                                add(
                                    Location::MouseProfile(
                                        slot,
                                        MouseSection::Sensitivity,
                                        SettingsAnchor::MouseProfileName,
                                    ),
                                    Some(format!("{name} · {label}")),
                                );
                            }
                            for section in drafts.performance_drafts(slot) {
                                let label = section.label(lang);
                                add(
                                    Location::MouseProfile(slot, section, SettingsAnchor::PageTop),
                                    Some(format!("{name} · {label}")),
                                );
                            }
                        }
                    }
                }
                (!entries.is_empty()).then(|| Group {
                    device_name: self.device_name(device),
                    entries,
                })
            })
            .collect()
    }

    fn open_draft_location(&mut self, destination: Destination) {
        self.select_device(destination.device);
        self.select_page(destination.page);
        let anchor = match destination.location {
            Location::Section(anchor) => anchor,
            Location::Backup => {
                self.actuation_sources.preview_file = true;
                self.set_layout(corsair_profiles::Layout::IsoEs);
                SettingsAnchor::PageTop
            }
            Location::KeyboardSlot(slot, anchor) => {
                self.select_edit_profile(Some(slot));
                if destination.page == Page::Actuation && anchor == SettingsAnchor::PageTop {
                    self.set_layout(corsair_profiles::Layout::IsoEs);
                }
                anchor
            }
            Location::MouseProfile(slot, section, anchor) => {
                self.select_mouse_edit_profile(Some(slot));
                if section != MouseSection::Buttons {
                    self.peripheral_editors.open_mouse_section(section);
                }
                self.peripheral_editors
                    .open_mouse_draft(MouseDraftContext::Onboard);
                anchor
            }
            Location::MouseSoftware(section, wireless) => {
                self.peripheral_editors.open_mouse_section(section);
                self.peripheral_editors
                    .open_mouse_draft(MouseDraftContext::Software(wireless));
                SettingsAnchor::PageTop
            }
            Location::Equalizer(target) => {
                self.peripheral_editors.open_headset_equalizer(target);
                SettingsAnchor::PageTop
            }
        };
        self.settings_anchor = Some(anchor);
    }

    pub(super) fn drafts_dialog(&mut self, ctx: &egui::Context) {
        let lang = self.language;
        let groups = self.draft_groups();
        let confirming_exit = self.draft_dialog == DraftDialog::ConfirmExit;
        let modal = egui::Modal::new(egui::Id::unique("unapplied-changes")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
            ui.heading(draft_label(lang));
            if confirming_exit && !groups.is_empty() {
                ui.label(lang.text(
                    "Closing SPM will discard these drafts.",
                    "Al cerrar SPM se descartarán estos borradores.",
                ));
            }
            ui.add_space(6.0);
            let list_height = (ctx.content_rect().height() - 170.0).clamp(100.0, 420.0);
            let selected = egui::ScrollArea::vertical()
                .max_height(list_height)
                .auto_shrink([false, true])
                .show(ui, |ui| draft_list(ui, lang, &groups))
                .inner;
            ui.add_space(6.0);
            let (close, exit) = ui
                .horizontal_wrapped(|ui| {
                    let label = if confirming_exit {
                        lang.text("Keep editing", "Seguir editando")
                    } else {
                        lang.text("Close", "Cerrar")
                    };
                    let close = ui.button(label).clicked();
                    let exit = confirming_exit
                        && ui
                            .button(if groups.is_empty() {
                                lang.text("Exit SPM", "Salir de SPM")
                            } else {
                                lang.text("Exit without applying", "Salir sin aplicar")
                            })
                            .clicked();
                    (close, exit)
                })
                .inner;
            (selected, close, exit)
        });
        let (selected, close, exit) = modal.inner;
        if exit {
            self.draft_dialog.confirm_exit(ctx);
        } else if selected.is_some() || close || modal.should_close() {
            self.draft_dialog = DraftDialog::Closed;
        }
        if let Some(destination) = selected {
            self.open_draft_location(destination);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_with_drafts_requires_an_explicit_exit_and_can_be_canceled() {
        use egui::{ViewportCommand, ViewportId};

        let context = egui::Context::default();
        let mut dialog = DraftDialog::Closed;
        let frame = |action: &mut dyn FnMut()| {
            let mut output = context.run_ui(Default::default(), |_| action());
            output.textures_delta.clear();
            output
                .viewport_output
                .remove(&ViewportId::ROOT)
                .unwrap()
                .commands
                .into_iter()
                .filter(|command| {
                    matches!(
                        command,
                        ViewportCommand::Close | ViewportCommand::CancelClose
                    )
                })
                .collect::<Vec<_>>()
        };

        assert!(frame(&mut || assert!(!dialog.intercept_close(false, &context))).is_empty());
        assert_eq!(
            frame(&mut || assert!(dialog.intercept_close(true, &context))),
            [ViewportCommand::CancelClose],
        );
        assert!(dialog == DraftDialog::ConfirmExit);
        // Dismissing the review leaves the drafts available on the next close request.
        dialog = DraftDialog::Closed;
        assert_eq!(
            frame(&mut || assert!(dialog.intercept_close(true, &context))),
            [ViewportCommand::CancelClose],
        );
        assert_eq!(
            frame(&mut || dialog.confirm_exit(&context)),
            [ViewportCommand::Close]
        );
        assert!(frame(&mut || assert!(!dialog.intercept_close(true, &context))).is_empty());
    }

    #[test]
    fn the_draft_list_routes_to_the_exact_profile_or_connection() {
        let groups = [
            Group {
                device_name: "K70 PRO TKL",
                entries: vec![Entry {
                    destination: Destination {
                        device: HomeDevice::Keyboard,
                        page: Page::Rapid,
                        location: Location::KeyboardSlot(5, SettingsAnchor::PageTop),
                    },
                    label: "Rapid Trigger · Ranura 5".into(),
                }],
            },
            Group {
                device_name: "PRO X SUPERLIGHT 2",
                entries: vec![
                    Entry {
                        destination: Destination {
                            device: HomeDevice::Mouse,
                            page: Page::MousePerformance,
                            location: Location::MouseSoftware(MouseSection::Polling, false),
                        },
                        label: "Rendimiento · Cable USB · Frecuencia de sondeo".into(),
                    },
                    Entry {
                        destination: Destination {
                            device: HomeDevice::Mouse,
                            page: Page::MousePerformance,
                            location: Location::MouseProfile(
                                3,
                                MouseSection::Polling,
                                SettingsAnchor::PageTop,
                            ),
                        },
                        label: "Rendimiento · Ranura 3 · Frecuencia de sondeo".into(),
                    },
                    Entry {
                        destination: Destination {
                            device: HomeDevice::Mouse,
                            page: Page::MousePerformance,
                            location: Location::MouseProfile(
                                3,
                                MouseSection::Power,
                                SettingsAnchor::PageTop,
                            ),
                        },
                        label: "Rendimiento · Ranura 3 · Energía y reposo".into(),
                    },
                ],
            },
            Group {
                device_name: "ASTRO A50",
                entries: vec![
                    Entry {
                        destination: Destination {
                            device: HomeDevice::Headset,
                            page: Page::HeadsetAudio(AstroSection::Equalizer),
                            location: Location::Equalizer(EqTarget::Headphones),
                        },
                        label: "Ecualización · Auriculares".into(),
                    },
                    Entry {
                        destination: Destination {
                            device: HomeDevice::Headset,
                            page: Page::HeadsetAudio(AstroSection::Equalizer),
                            location: Location::Equalizer(EqTarget::Microphone),
                        },
                        label: "Ecualización · Micrófono".into(),
                    },
                ],
            },
        ];
        let context = egui::Context::default();
        let render = |events| {
            let mut selected = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| selected = draft_list(ui, Language::Spanish, &groups),
            );
            output.textures_delta.clear();
            (output.shapes, selected)
        };
        let (shapes, selected) = render(Vec::new());
        assert!(selected.is_none());
        for entry in groups.iter().flat_map(|group| &group.entries) {
            let pos = shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == entry.label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let (_, selected) = render(vec![
                egui::Event::PointerMoved(pos),
                press(true),
                press(false),
            ]);
            assert!(selected == Some(entry.destination));
        }
    }
}

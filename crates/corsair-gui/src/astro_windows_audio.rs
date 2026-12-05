use crate::{
    language::Language, performance_ui::settings_card, peripherals::AstroEdit,
    settings_search::SettingsAnchor,
};
use corsair_hid::audio::{DefaultRole, Endpoint, EndpointChange, EndpointEdit, EndpointLevel};
use eframe::egui;
use std::collections::BTreeMap;

mod balance;
mod review;

#[derive(Default)]
pub(super) struct WindowsAudioDrafts {
    channels: BTreeMap<String, ChannelDraft>,
    review_open: bool,
    review_direction: Option<bool>,
}

#[derive(Clone, PartialEq, Eq)]
struct ChannelDraft {
    name: String,
    volume: Option<(EndpointLevel, u8)>,
    mute: Option<(bool, bool)>,
    capture: bool,
    microphone: bool,
}

impl ChannelDraft {
    fn new(endpoint: &Endpoint) -> Self {
        Self {
            name: endpoint.name.clone(),
            volume: None,
            mute: None,
            capture: endpoint.capture,
            microphone: endpoint.microphone,
        }
    }

    fn is_empty(&self) -> bool {
        self.volume.is_none() && self.mute.is_none()
    }

    fn matches_direction(&self, capture: Option<bool>) -> bool {
        match capture {
            Some(true) => self.microphone,
            Some(false) => !self.capture,
            None => true,
        }
    }

    fn stage_volume(&mut self, level: EndpointLevel, percent: u8) {
        self.volume = (percent != level.percent()).then_some((level, percent));
    }

    fn reconcile(&mut self, endpoint: &Endpoint) {
        self.name.clone_from(&endpoint.name);
        if self.volume.is_some_and(|(_, percent)| {
            endpoint
                .level
                .is_some_and(|level| level.percent() == percent)
        }) {
            self.volume = None;
        }
        if self
            .mute
            .is_some_and(|(_, value)| endpoint.muted == Some(value))
        {
            self.mute = None;
        }
    }

    fn stale(&self, level: EndpointLevel, muted: bool) -> bool {
        self.volume.is_some_and(|(expected, _)| expected != level)
            || self.mute.is_some_and(|(expected, _)| expected != muted)
    }

    fn change(&self, level: EndpointLevel, muted: bool) -> Option<EndpointEdit> {
        if self.stale(level, muted) {
            return None;
        }
        match (self.volume, self.mute) {
            (Some((expected, percent)), Some((expected_mute, muted))) => {
                Some(EndpointEdit::LevelAndMute {
                    expected,
                    expected_mute,
                    percent,
                    muted,
                })
            }
            (Some((expected, percent)), None) => Some(EndpointEdit::Volume {
                expected,
                muted,
                percent,
            }),
            (None, Some((expected, value))) => Some(EndpointEdit::Mute {
                expected,
                level,
                value,
            }),
            (None, None) => None,
        }
    }
}

impl WindowsAudioDrafts {
    pub(super) fn pending_directions(&self) -> impl Iterator<Item = bool> {
        [
            (false, self.has_pending(Some(false))),
            (true, self.channels.values().any(|draft| draft.capture)),
        ]
        .into_iter()
        .filter_map(|(capture, pending)| pending.then_some(capture))
    }

    pub(super) fn has_pending(&self, direction: Option<bool>) -> bool {
        self.channels
            .values()
            .any(|draft| draft.matches_direction(direction))
    }

    pub(super) fn reconcile_readings(&mut self, endpoints: &[Endpoint]) {
        for endpoint in endpoints {
            if let Some(draft) = self.channels.get_mut(&endpoint.id) {
                draft.reconcile(endpoint);
                if draft.is_empty() {
                    self.channels.remove(&endpoint.id);
                }
            }
        }
        if self.review_open && !self.has_pending(self.review_direction) {
            self.review_open = false;
        }
    }

    fn show_missing(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoints: &[Endpoint],
        direction: Option<bool>,
    ) {
        let is_missing = |id: &str| !endpoints.iter().any(|endpoint| endpoint.id == id);
        if !self
            .channels
            .iter()
            .any(|(id, draft)| draft.matches_direction(direction) && is_missing(id))
        {
            return;
        }
        settings_card(ui, |ui| {
            ui.heading(lang.text(
                "Unavailable Windows channels",
                "Canales de Windows sin lectura",
            ));
            self.channels.retain(|id, draft| {
                if !draft.matches_direction(direction) || !is_missing(id) {
                    return true;
                }
                ui.push_id(id, |ui| {
                    ui.strong(&draft.name);
                    let keep = !show_unavailable_draft(ui, lang, draft);
                    ui.add_space(8.0);
                    keep
                })
                .inner
            });
        });
    }

    pub(super) fn show_direction(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoints: &[Endpoint],
        capture: bool,
        editable: bool,
    ) -> Option<AstroEdit> {
        self.show_missing(ui, lang, endpoints, Some(capture));
        let matching = |endpoint: &Endpoint| {
            if capture {
                endpoint.microphone
            } else {
                !endpoint.capture
            }
        };
        if !endpoints.iter().any(matching) {
            return None;
        }
        ui.add_space(12.0);
        settings_card(ui, |ui| {
            ui.heading(if capture {
                lang.text("Windows recording", "Grabación de Windows")
            } else {
                lang.text("Windows playback", "Reproducción de Windows")
            });
            let endpoints: Vec<_> = endpoints
                .iter()
                .filter(|endpoint| matching(endpoint))
                .collect();
            self.endpoint_group(ui, lang, &endpoints, !capture, editable, &mut None)
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoints: &[Endpoint],
        editable: bool,
        anchor: &mut Option<SettingsAnchor>,
    ) -> Option<AstroEdit> {
        self.show_missing(ui, lang, endpoints, None);
        if endpoints.is_empty() {
            return None;
        }
        let mut change = None;
        for (capture, heading, target) in [
            (
                false,
                lang.text("Playback", "Reproducción"),
                SettingsAnchor::WindowsPlayback,
            ),
            (
                true,
                lang.text("Recording", "Grabación"),
                SettingsAnchor::WindowsRecording,
            ),
        ] {
            let group: Vec<_> = endpoints
                .iter()
                .filter(|endpoint| endpoint.capture == capture)
                .collect();
            if group.is_empty() {
                continue;
            }
            change = settings_card(ui, |ui| {
                target.scroll_to(anchor, ui.heading(heading));
                self.endpoint_group(ui, lang, &group, !capture, editable, anchor)
            })
            .or(change);
            ui.add_space(12.0);
        }
        change
    }

    fn endpoint_group(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoints: &[&Endpoint],
        playback: bool,
        editable: bool,
        anchor: &mut Option<SettingsAnchor>,
    ) -> Option<AstroEdit> {
        if playback {
            if let Some(heading) = balance::show(ui, lang, endpoints, &mut self.channels, editable)
            {
                SettingsAnchor::WindowsBalance.scroll_to(anchor, heading);
            } else if *anchor == Some(SettingsAnchor::WindowsBalance) {
                SettingsAnchor::WindowsBalance.scroll_to(
                    anchor,
                    ui.weak(lang.text(
                        "Windows balance requires verified A50 Game and A50 Voice outputs.",
                        "Para ajustar el balance de Windows hacen falta las salidas verificadas A50 Game y A50 Voice.",
                    )),
                );
            }
        }
        let mut change = None;
        for (index, &endpoint) in endpoints.iter().enumerate() {
            if index != 0 {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
            }
            let edit = ui
                .push_id(&endpoint.id, |ui| {
                    self.endpoint_row(ui, lang, endpoint, editable)
                })
                .inner;
            if let Some(edit) = edit {
                change = Some(AstroEdit::WindowsEndpoint {
                    id: endpoint.id.clone(),
                    capture: endpoint.capture,
                    change: edit,
                });
            }
        }
        change
    }

    pub(super) fn footer_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoints: &[Endpoint],
        editable: bool,
        saving: bool,
        direction: Option<bool>,
    ) -> Option<AstroEdit> {
        if self.review_direction != direction {
            self.review_open = false;
            self.review_direction = direction;
        }
        let pending: Vec<_> = self
            .channels
            .iter()
            .filter(|(_, draft)| draft.matches_direction(direction))
            .map(|(id, _)| {
                (
                    id.clone(),
                    endpoints.iter().find(|endpoint| endpoint.id == *id),
                )
            })
            .collect();
        self.group_actions(ui, lang, &pending, editable, saving)
    }

    fn group_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        pending: &[(String, Option<&Endpoint>)],
        editable: bool,
        saving: bool,
    ) -> Option<AstroEdit> {
        if pending.is_empty() {
            self.review_open = false;
            return None;
        }
        let changes: Option<Vec<_>> = pending
            .iter()
            .map(|(id, endpoint)| {
                let endpoint = (*endpoint)?;
                let draft = self.channels.get(id)?;
                let level = endpoint.level?;
                let muted = endpoint.muted?;
                Some(EndpointChange {
                    id: id.clone(),
                    capture: endpoint.capture,
                    change: draft.change(level, muted)?,
                })
            })
            .collect();
        let (save, discard) = ui
            .horizontal_wrapped(|ui| {
                let count = pending.len();
                let label = match (lang, count) {
                    (Language::English, 1) => "Apply Windows channel".into(),
                    (Language::Spanish, 1) => "Aplicar canal de Windows".into(),
                    (Language::English, _) => format!("Apply {count} Windows channels"),
                    (Language::Spanish, _) => format!("Aplicar {count} canales de Windows"),
                };
                if ui
                    .button(lang.text("Review Windows changes…", "Revisar cambios de Windows…"))
                    .clicked()
                {
                    self.review_open = true;
                }
                let save = ui
                    .add_enabled(
                        editable && !saving && changes.is_some(),
                        egui::Button::new(label).fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                let discard = ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(
                            lang.text("Discard Windows changes", "Descartar cambios de Windows"),
                        ),
                    )
                    .clicked();
                (save, discard)
            })
            .inner;
        if discard {
            for (id, _) in pending {
                self.channels.remove(id);
            }
            self.review_open = false;
            ui.ctx().request_repaint();
            return None;
        }
        if changes.is_none() {
            ui.weak(lang.text(
                "Review channels that changed or are unavailable before applying the group.",
                "Revisa los canales que cambiaron o no están disponibles antes de aplicar el grupo.",
            ));
        }
        if self.review_open {
            self.review(ui, lang, pending, saving);
            return None;
        }
        save.then_some(AstroEdit::WindowsEndpoints(changes?))
    }

    fn endpoint_row(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        endpoint: &Endpoint,
        editable: bool,
    ) -> Option<EndpointEdit> {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&endpoint.name);
            if let Some(role) = role_label(lang, &endpoint.default_roles) {
                ui.weak(role);
            }
            if let Some(muted) = endpoint.muted {
                ui.weak(if muted {
                    lang.text("Muted in Windows", "Silenciado en Windows")
                } else {
                    lang.text("Unmuted in Windows", "Con sonido en Windows")
                });
            }
        });
        let (Some(level), Some(muted)) = (endpoint.level, endpoint.muted) else {
            ui.weak(lang.text(
                "Windows volume control unavailable",
                "Control de volumen de Windows no disponible",
            ));
            if let Some(draft) = self.channels.get(&endpoint.id)
                && show_unavailable_draft(ui, lang, draft)
            {
                self.channels.remove(&endpoint.id);
            }
            return None;
        };
        let original = self.channels.get(&endpoint.id);
        let mut draft = original
            .cloned()
            .unwrap_or_else(|| ChannelDraft::new(endpoint));
        draft.reconcile(endpoint);
        let confirmed = level.percent();
        let volume_conflict = draft.volume.filter(|(expected, _)| *expected != level);
        let mut percent = draft.volume.map_or(confirmed, |(_, percent)| percent);
        let mut mute = draft.mute.map_or(muted, |(_, mute)| mute);
        let level_label = if endpoint.capture {
            lang.text("Input level", "Nivel de entrada")
        } else {
            lang.text("Volume", "Volumen")
        };
        let change = ui
            .horizontal_wrapped(|ui| {
                ui.label(level_label);
                if ui
                    .add_enabled(
                        editable && volume_conflict.is_none(),
                        egui::Slider::new(&mut percent, 0..=100)
                            .trailing_fill(true)
                            .update_while_editing(false)
                            .suffix("%"),
                    )
                    .accessible_name(format!("{level_label} · {}", endpoint.name))
                    .changed()
                {
                    draft.stage_volume(level, percent);
                }
                let mute_label = lang.text("Mute in Windows", "Silenciar en Windows");
                let mute_switch = ui
                    .add_enabled(editable, egui::Checkbox::new(&mut mute, mute_label))
                    .accessible_name(format!("{mute_label} · {}", endpoint.name));
                if mute_switch.changed() {
                    draft.mute = (mute != muted).then_some((muted, mute));
                }
                if draft.is_empty() {
                    return None;
                }
                let mute_state = if muted {
                    lang.text("Muted", "Silenciado")
                } else {
                    lang.text("Unmuted", "Con sonido")
                };
                ui.weak(format!(
                    "{} {confirmed}% · {mute_state}",
                    lang.text("In Windows", "En Windows"),
                ));
                if volume_conflict.is_some() {
                    return None;
                }
                let apply_label = lang.text("Apply", "Aplicar");
                let apply = ui
                    .add_enabled(
                        editable && !draft.stale(level, muted),
                        egui::Button::new(apply_label).fill(ui.visuals().selection.bg_fill),
                    )
                    .accessible_name(format!("{apply_label} · {}", endpoint.name))
                    .clicked();
                let discard_label = lang.text("Discard", "Descartar");
                if ui
                    .button(discard_label)
                    .accessible_name(format!("{discard_label} · {}", endpoint.name))
                    .clicked()
                {
                    draft = ChannelDraft::new(endpoint);
                    return None;
                }
                apply.then(|| draft.change(level, muted)).flatten()
            })
            .inner;
        if let Some((original, proposed)) = volume_conflict {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!(
                    "{level_label} · {} {}% · Windows {confirmed}% · {} {proposed}%",
                    lang.text("Original", "Original"),
                    original.percent(),
                    lang.text("Draft", "Borrador"),
                ));
            });
            ui.horizontal_wrapped(|ui| {
                let use_windows = if endpoint.capture {
                    lang.text("Use Windows input level", "Usar nivel de Windows")
                } else {
                    lang.text("Use Windows volume", "Usar volumen de Windows")
                };
                if ui
                    .add_enabled(editable, egui::Button::new(use_windows))
                    .accessible_name(format!("{use_windows} · {}", endpoint.name))
                    .clicked()
                {
                    draft.volume = None;
                }
                let keep = lang.text("Keep draft", "Conservar borrador");
                if ui
                    .add_enabled(editable, egui::Button::new(keep))
                    .accessible_name(format!("{keep} · {level_label} · {}", endpoint.name))
                    .clicked()
                {
                    draft.stage_volume(level, proposed);
                }
            });
        }
        let pending = (!draft.is_empty()).then_some(draft);
        if pending.as_ref() != original {
            if let Some(pending) = pending {
                self.channels.insert(endpoint.id.clone(), pending);
            } else {
                self.channels.remove(&endpoint.id);
            }
            ui.ctx().request_repaint();
        }
        change
    }
}

fn show_unavailable_draft(ui: &mut egui::Ui, lang: Language, draft: &ChannelDraft) -> bool {
    let level_label = if draft.capture {
        lang.text("Input level", "Nivel de entrada")
    } else {
        lang.text("Volume", "Volumen")
    };
    ui.columns(2, |cols| {
        let levels = draft
            .volume
            .map(|(original, proposed)| [original.percent(), proposed]);
        let mute = draft.mute.map(|(original, proposed)| [original, proposed]);
        for (index, label) in [
            lang.text("Original value", "Valor original"),
            lang.text("Draft", "Borrador"),
        ]
        .into_iter()
        .enumerate()
        {
            cols[index].weak(label);
            if let Some(levels) = levels {
                cols[index].label(format!("{level_label} · {}%", levels[index]));
            }
            if let Some(mute) = mute {
                cols[index].label(if mute[index] {
                    lang.text("Muted", "Silenciado")
                } else {
                    lang.text("Unmuted", "Con sonido")
                });
            }
        }
    });
    let discard_label = lang.text("Discard channel draft", "Descartar borrador del canal");
    let discard = ui
        .button(discard_label)
        .accessible_name(format!("{discard_label} · {}", draft.name))
        .clicked();
    if discard {
        ui.ctx().request_repaint();
    }
    discard
}

fn role_label(lang: Language, roles: &[DefaultRole]) -> Option<&'static str> {
    let main = roles.contains(&DefaultRole::System) || roles.contains(&DefaultRole::Multimedia);
    let voice = roles.contains(&DefaultRole::Communications);
    match (main, voice) {
        (true, true) => Some(lang.text("Default device", "Dispositivo predeterminado")),
        (true, false) => Some(lang.text("Default audio", "Audio predeterminado")),
        (false, true) => {
            Some(lang.text("Default communications", "Comunicaciones predeterminadas"))
        }
        (false, false) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(percent: f32, step: u32) -> EndpointLevel {
        EndpointLevel {
            scalar_bits: (percent / 100.0).to_bits(),
            step,
            step_count: 21,
        }
    }

    #[test]
    fn windows_drafts_have_one_destination_per_playback_or_recording_group() {
        let mut drafts = WindowsAudioDrafts::default();
        for (id, capture, microphone) in [
            ("game", false, false),
            ("voice", false, false),
            ("stream", true, false),
        ] {
            drafts.channels.insert(
                id.into(),
                ChannelDraft {
                    name: id.into(),
                    volume: Some((level(50.0, 10), 60)),
                    mute: None,
                    capture,
                    microphone,
                },
            );
        }
        assert_eq!(
            drafts.pending_directions().collect::<Vec<_>>(),
            [false, true]
        );
        assert!(
            !drafts.has_pending(Some(true)),
            "recording also includes Stream Out"
        );
        drafts.channels.remove("game");
        drafts.channels.remove("voice");
        assert_eq!(drafts.pending_directions().collect::<Vec<_>>(), [true]);
    }

    #[test]
    fn windows_footer_applies_playback_and_recording_together_at_the_minimum_size() {
        let current = level(50.0, 10);
        let endpoint = |name: &str, capture| Endpoint {
            id: name.into(),
            name: name.into(),
            capture,
            microphone: capture,
            format: None,
            volume_percent: Some(50),
            level: Some(current),
            muted: Some(false),
            default_roles: vec![],
        };
        let endpoints = [endpoint("Game", false), endpoint("Mic", true)];
        let expected = endpoints
            .iter()
            .map(|endpoint| EndpointChange {
                id: endpoint.id.clone(),
                capture: endpoint.capture,
                change: EndpointEdit::Volume {
                    expected: current,
                    muted: false,
                    percent: 60,
                },
            })
            .collect::<Vec<_>>();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 475.0));
        for lang in Language::ALL {
            let mut drafts = WindowsAudioDrafts::default();
            for endpoint in &endpoints {
                let mut draft = ChannelDraft::new(endpoint);
                draft.stage_volume(current, 60);
                drafts.channels.insert(endpoint.id.clone(), draft);
            }
            let context = egui::Context::default();
            let mut render = |endpoints: &[Endpoint], events| {
                let mut edit = None;
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        edit = egui::Panel::bottom("windows-test-footer")
                            .resizable(false)
                            .frame(egui::Frame::new().inner_margin(12))
                            .show(ui, |ui| {
                                drafts.footer_actions(ui, lang, endpoints, true, false, None)
                            })
                            .inner;
                        egui::CentralPanel::default().show(ui, |ui| {
                            egui::ScrollArea::vertical().show(ui, |ui| ui.add_space(900.0));
                        });
                    },
                );
                output.textures_delta.clear();
                (output.shapes, edit)
            };
            let click = |shapes: &[egui::epaint::ClippedShape], label: &str| {
                let (pos, clip) = shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some((text.pos + text.galley.size() * 0.5, clipped.clip_rect))
                        }
                        _ => None,
                    })
                    .unwrap();
                assert!(pos.y > 400.0 && bounds.contains(pos) && clip.contains(pos));
                let press = |pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), press(true), press(false)]
            };
            let apply = lang.text("Apply 2 Windows channels", "Aplicar 2 canales de Windows");
            let discard = lang.text("Discard Windows changes", "Descartar cambios de Windows");
            let (missing, _) = render(&endpoints[..1], vec![]);
            assert!(render(&endpoints[..1], click(&missing, apply)).1.is_none());
            let (visible, _) = render(&endpoints, vec![]);
            let (applied, edit) = render(&endpoints, click(&visible, apply));
            let Some(AstroEdit::WindowsEndpoints(edits)) = edit else {
                panic!("Expected both playback and recording changes");
            };
            assert_eq!(edits, expected);
            assert!(render(&endpoints, click(&applied, discard)).1.is_none());
            assert!(!drafts.has_pending(None));
        }
    }

    #[test]
    fn missing_windows_channel_drafts_can_be_reviewed_and_discarded_individually() {
        let current = level(50.0, 10);
        let mut drafts = WindowsAudioDrafts::default();
        for (id, name, capture, target) in [
            ("game", "A50 Game", false, 65),
            ("mic", "A50 Mic", true, 35),
        ] {
            drafts.channels.insert(
                id.into(),
                ChannelDraft {
                    name: name.into(),
                    volume: Some((current, target)),
                    mute: (!capture).then_some((false, true)),
                    capture,
                    microphone: capture,
                },
            );
        }
        let lang = Language::Spanish;
        let ctx = egui::Context::default();
        let mut render = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 475.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(
                        drafts
                            .footer_actions(ui, lang, &[], false, false, None)
                            .is_none()
                    );
                    assert!(drafts.show(ui, lang, &[], false, &mut None).is_none());
                },
            );
            output.textures_delta.clear();
            output
        };
        let positions = |output: &egui::FullOutput, label| {
            output
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let before = render(Vec::new());
        for label in [
            "A50 Game",
            "A50 Mic",
            "Volumen · 50%",
            "Volumen · 65%",
            "Nivel de entrada · 35%",
            "Con sonido",
            "Silenciado",
        ] {
            assert!(!positions(&before, label).is_empty(), "Missing {label}");
        }
        let discard = positions(&before, "Descartar borrador del canal");
        assert_eq!(discard.len(), 2);
        let pos = discard[0];
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![
            egui::Event::PointerMoved(pos),
            button(true),
            button(false),
        ]);
        let retained = render(Vec::new());
        assert!(positions(&retained, "A50 Game").is_empty());
        assert!(!positions(&retained, "Nivel de entrada · 35%").is_empty());
        assert_eq!(drafts.pending_directions().collect::<Vec<_>>(), [true]);
    }

    #[test]
    fn mute_is_staged_with_the_channel_level_until_apply() {
        let current = level(50.0, 10);
        let mut endpoint = Endpoint {
            id: "A50 Mic".into(),
            name: "A50 Mic".into(),
            capture: true,
            microphone: true,
            format: None,
            volume_percent: Some(50),
            level: Some(current),
            muted: Some(false),
            default_roles: Vec::new(),
        };
        let mut drafts = WindowsAudioDrafts::default();
        let mut draft = ChannelDraft::new(&endpoint);
        draft.volume = Some((current, 65));
        drafts.channels.insert(endpoint.id.clone(), draft);
        let context = egui::Context::default();
        let mut render = |events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = drafts.endpoint_row(ui, Language::Spanish, &endpoint, true);
                },
            );
            output.textures_delta.clear();
            (output.shapes, action)
        };
        let click = |shapes: &[egui::epaint::ClippedShape], label| {
            let pos = shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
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
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        let (initial, _) = render(Vec::new());
        let (pending, action) = render(click(&initial, "Silenciar en Windows"));
        assert!(action.is_none());
        assert_eq!(
            render(click(&pending, "Aplicar")).1,
            Some(EndpointEdit::LevelAndMute {
                expected: current,
                expected_mute: false,
                percent: 65,
                muted: true,
            })
        );

        endpoint.muted = Some(true);
        drafts.reconcile_readings(std::slice::from_ref(&endpoint));
        assert_eq!(
            drafts.channels[&endpoint.id].change(current, true),
            Some(EndpointEdit::Volume {
                expected: current,
                muted: true,
                percent: 65,
            })
        );
    }

    #[test]
    fn accepting_a_new_windows_level_leaves_the_pending_mute_change() {
        let current = level(75.0, 15);
        let endpoint = Endpoint {
            id: "game".into(),
            name: "A50 Game".into(),
            capture: false,
            microphone: false,
            format: None,
            volume_percent: Some(75),
            level: Some(current),
            muted: Some(false),
            default_roles: vec![],
        };
        let mut drafts = WindowsAudioDrafts::default();
        let mut draft = ChannelDraft::new(&endpoint);
        draft.stage_volume(level(50.0, 10), 65);
        draft.mute = Some((false, true));
        drafts.channels.insert(endpoint.id.clone(), draft);
        let ctx = egui::Context::default();
        let mut render = |events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 475.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = drafts.endpoint_row(ui, Language::Spanish, &endpoint, true);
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
            let pos = position(output, label).expect("Expected channel action is visible");
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };

        let (conflict, _) = render(Vec::new());
        assert!(
            position(
                &conflict,
                "Volumen · Original 50% · Windows 75% · Borrador 65%"
            )
            .is_some()
        );
        assert!(position(&conflict, "Aplicar").is_none());
        assert!(
            render(click(&conflict, "Usar volumen de Windows"))
                .1
                .is_none()
        );
        let (resolved, _) = render(Vec::new());
        assert_eq!(
            render(click(&resolved, "Aplicar")).1,
            Some(EndpointEdit::Mute {
                level: current,
                expected: false,
                value: true,
            })
        );
    }

    #[test]
    fn windows_balance_shares_the_draft_with_individual_a50_playback_levels() {
        let endpoint = |id: &str, name: &str, level, muted| Endpoint {
            id: id.into(),
            name: name.into(),
            capture: false,
            microphone: false,
            format: None,
            volume_percent: Some(EndpointLevel::percent(level)),
            level: Some(level),
            muted: Some(muted),
            default_roles: Vec::new(),
        };
        let game = level(80.0, 16);
        let voice = level(30.0, 6);
        let mut endpoints = [
            endpoint("game", "Headphones (4- A50 Game)", game, false),
            endpoint("voice", "Headset Earphone (4- A50 Voice)", voice, true),
        ];
        let context = egui::Context::default();
        let mut drafts = WindowsAudioDrafts::default();
        let mut game_draft = ChannelDraft::new(&endpoints[0]);
        game_draft.stage_volume(game, 65);
        drafts.channels.insert("game".into(), game_draft);
        let render = |drafts: &mut WindowsAudioDrafts, endpoints: &[Endpoint], events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let lang = Language::Spanish;
                    action = drafts
                        .show_direction(ui, lang, endpoints, false, true)
                        .or_else(|| {
                            drafts.footer_actions(ui, lang, endpoints, true, false, Some(false))
                        });
                },
            );
            output.textures_delta.clear();
            (output.shapes, action)
        };
        let position = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let click = |shapes: &[egui::epaint::ClippedShape], label| {
            let pos = position(shapes, label).unwrap_or_else(|| panic!("Missing {label}"));
            let press = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        let (initial, _) = render(&mut drafts, &endpoints, vec![]);
        let (centered, action) = render(&mut drafts, &endpoints, click(&initial, "Centrar"));
        assert!(action.is_none());
        assert!(position(&centered, "Juego 65% · Voz 65%").is_some());
        assert_eq!(drafts.channels["game"].volume, Some((game, 65)));
        assert_eq!(drafts.channels["voice"].volume, Some((voice, 65)));
        assert!(drafts.has_pending(Some(false)));
        assert!(!drafts.has_pending(Some(true)));

        let (_, mute) = render(
            &mut drafts,
            &endpoints,
            click(&centered, "Silenciar en Windows"),
        );
        assert!(mute.is_none());
        assert_eq!(drafts.channels["game"].mute, Some((false, true)));
        assert!(drafts.has_pending(Some(false)));
        endpoints[0].muted = Some(true);

        let new_game = level(75.0, 15);
        endpoints[0].level = Some(new_game);
        let (stale, _) = render(&mut drafts, &endpoints, vec![]);
        let (_, action) = render(
            &mut drafts,
            &endpoints,
            click(&stale, "Aplicar 2 canales de Windows"),
        );
        assert!(action.is_none());
        let (stale, _) = render(&mut drafts, &endpoints, vec![]);
        let (_, reviewed) = render(&mut drafts, &endpoints, click(&stale, "Conservar borrador"));
        assert!(reviewed.is_none());
        let (ready, _) = render(&mut drafts, &endpoints, vec![]);
        let (_, action) = render(
            &mut drafts,
            &endpoints,
            click(&ready, "Aplicar 2 canales de Windows"),
        );
        assert_eq!(
            action,
            Some(AstroEdit::WindowsEndpoints(vec![
                EndpointChange {
                    id: "game".into(),
                    capture: false,
                    change: EndpointEdit::Volume {
                        expected: new_game,
                        muted: true,
                        percent: 65
                    }
                },
                EndpointChange {
                    id: "voice".into(),
                    capture: false,
                    change: EndpointEdit::Volume {
                        expected: voice,
                        muted: true,
                        percent: 65
                    }
                },
            ]))
        );
        endpoints[0].level = Some(level(65.0, 13));
        endpoints[1].level = Some(level(65.0, 13));
        drafts.reconcile_readings(&endpoints);
        assert!(!drafts.has_pending(Some(false)));

        let mut duplicate = endpoints.to_vec();
        duplicate.push(endpoint("duplicate", "A50 Game", game, false));
        let (ambiguous, _) = render(&mut drafts, &duplicate, vec![]);
        assert!(position(&ambiguous, "Balance de juego y voz de Windows").is_none());
        for endpoints in [&endpoints[..], &duplicate[..]] {
            let mut anchor = Some(SettingsAnchor::WindowsBalance);
            let mut output = context.run_ui(Default::default(), |ui| {
                assert!(
                    drafts
                        .show(ui, Language::Spanish, endpoints, true, &mut anchor)
                        .is_none()
                );
            });
            output.textures_delta.clear();
            assert!(anchor.is_none());
            if endpoints.len() == 2 {
                assert!(position(&output.shapes, "Balance de juego y voz de Windows").is_some());
            } else {
                assert!(position(&output.shapes, "Centrar").is_none());
            }
        }
    }

    #[test]
    fn playback_group_only_submits_visible_levels_and_disables_stale_drafts() {
        let current = level(50.0, 10);
        for language in [Language::English, Language::Spanish] {
            let mut endpoints = [
                ("A50 Game", false, false, 65),
                ("A50 Voice", false, true, 35),
                ("A50 Mic", true, false, 70),
            ]
            .map(|(name, capture, muted, percent)| {
                (
                    Endpoint {
                        id: name.into(),
                        name: name.into(),
                        capture,
                        microphone: capture,
                        format: None,
                        volume_percent: Some(50),
                        level: Some(current),
                        muted: Some(muted),
                        default_roles: Vec::new(),
                    },
                    percent,
                )
            });
            let label = language.text("Apply 2 Windows channels", "Aplicar 2 canales de Windows");
            let context = egui::Context::default();
            let mut drafts = WindowsAudioDrafts::default();
            for (endpoint, percent) in &endpoints {
                drafts.channels.insert(
                    endpoint.id.clone(),
                    ChannelDraft {
                        name: endpoint.name.clone(),
                        volume: Some((current, *percent)),
                        mute: (endpoint.id == "A50 Game").then_some((false, true)),
                        capture: endpoint.capture,
                        microphone: endpoint.microphone,
                    },
                );
            }
            let mut render = |endpoints: &[Endpoint], events, button_text| {
                let mut edit = None;
                let mut output = context.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        edit = drafts
                            .show_direction(ui, language, endpoints, false, true)
                            .or_else(|| {
                                drafts.footer_actions(
                                    ui,
                                    language,
                                    endpoints,
                                    true,
                                    false,
                                    Some(false),
                                )
                            });
                    },
                );
                output.textures_delta.clear();
                let button_center = output.shapes.iter().find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == button_text => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                });
                (button_center.unwrap(), edit)
            };
            let click = |pos| {
                let press = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), press(true), press(false)]
            };
            let active: Vec<_> = endpoints
                .iter()
                .map(|(endpoint, _)| endpoint.clone())
                .collect();
            let (button, edit) = render(&active, vec![], label);
            assert!(edit.is_none());
            let (_, edit) = render(&active, click(button), label);
            let mut expected: Vec<_> = endpoints[0..2]
                .iter()
                .map(|(endpoint, percent)| EndpointChange {
                    id: endpoint.id.clone(),
                    capture: false,
                    change: if endpoint.id == "A50 Game" {
                        EndpointEdit::LevelAndMute {
                            expected: current,
                            expected_mute: false,
                            percent: *percent,
                            muted: true,
                        }
                    } else {
                        EndpointEdit::Volume {
                            expected: current,
                            muted: endpoint.muted.unwrap(),
                            percent: *percent,
                        }
                    },
                })
                .collect();
            assert_eq!(edit, Some(AstroEdit::WindowsEndpoints(expected.clone())));

            let new_voice = level(55.0, 11);
            endpoints[1].0.level = Some(new_voice);
            let stale: Vec<_> = endpoints
                .into_iter()
                .map(|(endpoint, _)| endpoint)
                .collect();
            let (button, _) = render(&stale, vec![], label);
            assert!(render(&stale, click(button), label).1.is_none());
            let keep_label = language.text("Keep draft", "Conservar borrador");
            let (keep, _) = render(&stale, vec![], keep_label);
            assert!(render(&stale, click(keep), label).1.is_none());
            let (apply, _) = render(&stale, vec![], label);
            expected[1].change = EndpointEdit::Volume {
                expected: new_voice,
                muted: true,
                percent: 35,
            };
            assert_eq!(
                render(&stale, click(apply), label).1,
                Some(AstroEdit::WindowsEndpoints(expected))
            );
            let discard_text =
                language.text("Discard Windows changes", "Descartar cambios de Windows");
            let (discard, _) = render(&[], vec![], discard_text);
            assert!(render(&[], click(discard), discard_text).1.is_none());
            assert!(!drafts.has_pending(Some(false)));
            assert!(drafts.has_pending(Some(true)));
        }
    }
}

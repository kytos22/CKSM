use crate::{
    astro_eq_presets::{EqPreset, EqPresetError, EqPresetLibrary, EqTarget},
    astro_eq_response,
    astro_windows_audio::WindowsAudioDrafts,
    draft_review::review_field,
    language::Language,
    performance_ui::settings_card,
    peripheral_editor::{Draft, reconcile},
    peripherals::{
        AstroEdit, AstroEqBand, AstroSection, AstroSettings, AstroStreamChannel, game_voice_levels,
    },
    settings_search::SettingsAnchor,
};
use eframe::egui;

mod eq_review;
use eq_review::{CurveReview, describe_band, show_draft_review};

type EqCurve = [AstroEqBand; 10];

impl AstroSection {
    pub(super) fn name(self, lang: Language) -> &'static str {
        match self {
            Self::Listening => lang.text("Listening", "Escucha"),
            Self::Microphone => lang.text("Microphone", "Micrófono"),
            Self::Equalizer => lang.text("Equalizer", "Ecualización"),
            Self::StreamPort => "StreamPort",
            Self::Base => lang.text("Base and power", "Base y energía"),
            Self::WindowsAudio => lang.text("Windows audio", "Audio de Windows"),
        }
    }
}

#[derive(Default)]
pub(super) struct AstroDrafts {
    volume: Option<Draft<u8>>,
    sidetone: Option<Draft<u8>>,
    brightness: Option<Draft<u8>>,
    noise_gate: Option<Draft<u8>>,
    sleep_timeout: Option<Draft<u8>>,
    alert_sounds: Option<Draft<u8>>,
    microphone_review_open: bool,
    base_review_open: bool,
    stream: Option<Draft<[AstroStreamChannel; 5]>>,
    stream_review_open: bool,
    windows_audio: WindowsAudioDrafts,
    headphone_eq: EqDraft,
    microphone_eq: EqDraft,
    selected_eq_target: Option<EqTarget>,
}

impl AstroDrafts {
    pub(super) fn pending_windows_directions(&self) -> impl Iterator<Item = bool> {
        self.windows_audio.pending_directions()
    }

    pub(super) fn has_hardware_draft(&self, section: AstroSection) -> bool {
        match section {
            AstroSection::Listening => self.volume.is_some(),
            AstroSection::Microphone => self.sidetone.is_some() || self.noise_gate.is_some(),
            AstroSection::Equalizer => self.pending_equalizers().next().is_some(),
            AstroSection::StreamPort => self.stream.is_some(),
            AstroSection::Base => {
                self.brightness.is_some()
                    || self.sleep_timeout.is_some()
                    || self.alert_sounds.is_some()
            }
            AstroSection::WindowsAudio => false,
        }
    }

    pub(super) fn select_equalizer(&mut self, target: EqTarget) {
        self.selected_eq_target = Some(target);
    }

    pub(super) fn pending_equalizers(&self) -> impl Iterator<Item = EqTarget> {
        [
            (EqTarget::Headphones, self.headphone_eq.change.is_some()),
            (EqTarget::Microphone, self.microphone_eq.change.is_some()),
        ]
        .into_iter()
        .filter_map(|(target, pending)| pending.then_some(target))
    }

    pub(super) fn has_pending(&self, section: AstroSection) -> bool {
        self.has_hardware_draft(section) || self.has_windows_draft(section)
    }

    pub(super) fn has_windows_draft(&self, section: AstroSection) -> bool {
        match section {
            AstroSection::Listening => self.windows_audio.has_pending(Some(false)),
            AstroSection::Microphone => self.windows_audio.has_pending(Some(true)),
            AstroSection::WindowsAudio => self.windows_audio.has_pending(None),
            _ => false,
        }
    }

    pub(super) fn reconcile_readings(&mut self, values: &AstroSettings) {
        for (draft, current) in [
            (&mut self.volume, values.volume),
            (&mut self.sidetone, values.sidetone),
            (&mut self.noise_gate, values.noise_gate),
            (&mut self.brightness, values.brightness),
            (&mut self.sleep_timeout, values.sleep_timeout),
            (&mut self.alert_sounds, values.alert_sounds),
        ] {
            if let Some(current) = current {
                reconcile(draft, current);
            }
        }
        if let Some(current) = values.headphone_eq {
            self.headphone_eq.observe(current);
        }
        if let Some(current) = values.microphone_eq {
            self.microphone_eq.observe(current);
        }
        if let Some(current) = values.stream_mix {
            reconcile_stream_draft(&mut self.stream, current);
        }
        self.windows_audio
            .reconcile_readings(&values.windows_endpoints);
    }

    pub(super) fn volume_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<u8>,
        editable: bool,
        saving: bool,
    ) -> Option<AstroEdit> {
        if let Some(value) = current {
            reconcile(&mut self.volume, value);
        }
        let pending = self.volume?;
        let conflict = current.is_some_and(|value| value != pending.expected);
        let label = |value| Scalar::Volume.value_label(lang, value);
        ui.horizontal_wrapped(|ui| {
            ui.strong(lang.text("Headset volume draft", "Borrador de volumen de auriculares"));
            ui.weak(match current {
                Some(value) => format!(
                    "{} {}",
                    lang.text("On headset", "En el auricular"),
                    label(value),
                ),
                None => format!(
                    "{} {}",
                    lang.text("Original value", "Valor original"),
                    label(pending.expected),
                ),
            });
            ui.strong(format!(
                "{} {}",
                lang.text("Draft", "Borrador"),
                label(pending.value),
            ));
        });
        ui.horizontal_wrapped(|ui| {
            let apply = ui
                .add_enabled(
                    editable && !saving && current.is_some() && !conflict,
                    egui::Button::new(
                        lang.text("Apply headset volume", "Aplicar volumen al auricular"),
                    )
                    .fill(ui.visuals().selection.bg_fill),
                )
                .clicked();
            let discard = if conflict {
                lang.text("Use headset value", "Usar el valor del auricular")
            } else {
                lang.text("Discard", "Descartar")
            };
            if ui
                .add_enabled(!saving, egui::Button::new(discard))
                .clicked()
            {
                self.volume = None;
                ui.ctx().request_repaint();
            }
            if let Some(expected) = current.filter(|_| conflict)
                && ui
                    .add_enabled(
                        editable && !saving,
                        egui::Button::new(lang.text("Keep draft", "Conservar borrador")),
                    )
                    .clicked()
            {
                self.volume = Some(Draft {
                    expected,
                    ..pending
                });
                ui.ctx().request_repaint();
            }
            if saving {
                ui.spinner();
                ui.weak(lang.text("Applying settings…", "Aplicando ajustes…"));
            } else if current.is_none() {
                ui.weak(lang.text(
                    "Read the headset volume to apply this draft.",
                    "Hace falta leer el volumen del auricular para aplicar el borrador.",
                ));
            }
            apply.then_some(AstroEdit::Volume {
                expected: pending.expected,
                value: pending.value,
            })
        })
        .inner
    }

    pub(super) fn windows_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        values: &AstroSettings,
        editable: bool,
        saving: bool,
        capture: Option<bool>,
    ) -> Option<AstroEdit> {
        self.windows_audio.footer_actions(
            ui,
            lang,
            &values.windows_endpoints,
            editable,
            saving,
            capture,
        )
    }

    pub(super) fn grouped_scalar_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        values: &AstroSettings,
        editable: bool,
        saving: bool,
        section: AstroSection,
    ) -> Option<AstroEdit> {
        match section {
            AstroSection::Base => {
                let [brightness, sleep, alerts] = scalar_group_actions(
                    ui,
                    lang,
                    editable,
                    saving,
                    lang.text("Apply to base", "Aplicar a la base"),
                    &mut self.base_review_open,
                    [
                        (Scalar::Brightness, &mut self.brightness, values.brightness),
                        (Scalar::Sleep, &mut self.sleep_timeout, values.sleep_timeout),
                        (Scalar::Alerts, &mut self.alert_sounds, values.alert_sounds),
                    ],
                )?;
                Some(AstroEdit::Base {
                    brightness,
                    sleep,
                    alerts,
                })
            }
            AstroSection::Microphone => {
                let [sidetone, noise_gate] = scalar_group_actions(
                    ui,
                    lang,
                    editable,
                    saving,
                    lang.text("Apply to headset", "Aplicar al auricular"),
                    &mut self.microphone_review_open,
                    [
                        (Scalar::Sidetone, &mut self.sidetone, values.sidetone),
                        (Scalar::NoiseGate, &mut self.noise_gate, values.noise_gate),
                    ],
                )?;
                Some(AstroEdit::Microphone {
                    sidetone,
                    noise_gate,
                })
            }
            _ => None,
        }
    }

    pub(super) fn stream_pending(&mut self, current: Option<[AstroStreamChannel; 5]>) -> bool {
        if let Some(current) = current {
            reconcile_stream_draft(&mut self.stream, current);
        }
        if self.stream.is_none() {
            self.stream_review_open = false;
        }
        self.stream.is_some()
    }

    fn show_stream_draft_without_reading(&self, ui: &mut egui::Ui, lang: Language) {
        let Some(pending) = self.stream else {
            return;
        };
        settings_card(ui, |ui| {
            ui.heading(lang.text("StreamPort draft", "Borrador de StreamPort"));
            stream_comparison(ui, lang, pending, None);
        });
    }

    pub(super) fn stream_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: Option<[AstroStreamChannel; 5]>,
        editable: bool,
        saving: bool,
    ) -> Option<AstroEdit> {
        let pending = self.stream?;
        let count = pending
            .value
            .iter()
            .zip(current.unwrap_or(pending.expected))
            .filter(|(draft, saved)| **draft != *saved)
            .count();
        let conflict = current.is_some_and(|current| pending.expected != current);
        let edit = ui
            .horizontal_wrapped(|ui| {
                ui.strong(lang.text("StreamPort draft", "Borrador de StreamPort"));
                ui.weak(match (lang, count) {
                    (Language::English, 1) => "1 channel with changes".to_owned(),
                    (Language::English, _) => format!("{count} channels with changes"),
                    (Language::Spanish, 1) => "1 canal con cambios".to_owned(),
                    (Language::Spanish, _) => format!("{count} canales con cambios"),
                });
                let apply = ui
                    .add_enabled(
                        editable && !saving && current.is_some() && !conflict && count > 0,
                        egui::Button::new(lang.text("Apply mix", "Aplicar mezcla"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(lang.text("Review mix…", "Revisar mezcla…")),
                    )
                    .clicked()
                {
                    self.stream_review_open = true;
                }
                if ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(lang.text("Discard", "Descartar")),
                    )
                    .clicked()
                {
                    self.stream = None;
                    self.stream_review_open = false;
                    ui.ctx().request_repaint();
                }
                if conflict {
                    ui.weak(lang.text(
                        "Review the channels that changed.",
                        "Revisa los canales que cambiaron.",
                    ));
                } else if current.is_none() {
                    ui.weak(lang.text(
                        "A current StreamPort reading is needed to apply this draft.",
                        "Para aplicar el borrador hace falta una lectura actual de StreamPort.",
                    ));
                }
                apply.then_some(AstroEdit::StreamMix {
                    expected: pending.expected,
                    value: pending.value,
                })
            })
            .inner;
        if self.stream_review_open {
            let ctx = ui.ctx();
            let viewport = ctx.content_rect();
            let review = egui::Modal::new(egui::Id::unique("streamport-review")).show(ctx, |ui| {
                ui.set_width((viewport.width() - 48.0).clamp(270.0, 560.0));
                ui.heading(lang.text("Review StreamPort mix", "Revisar mezcla de StreamPort"));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((viewport.height() - 150.0).clamp(110.0, 420.0))
                    .show(ui, |ui| stream_comparison(ui, lang, pending, current));
                ui.add_space(6.0);
                ui.button(lang.text("Back to mixer", "Volver al mezclador"))
                    .clicked()
            });
            if review.inner || review.should_close() {
                self.stream_review_open = false;
                ui.ctx().request_repaint();
            }
        }
        edit
    }

    fn selected_equalizer(
        &mut self,
        values: &AstroSettings,
    ) -> Option<(EqTarget, &mut EqDraft, Option<EqCurve>)> {
        let target = self.selected_eq_target?;
        let (draft, current) = match target {
            EqTarget::Headphones => (&mut self.headphone_eq, values.headphone_eq),
            EqTarget::Microphone => (&mut self.microphone_eq, values.microphone_eq),
        };
        Some((target, draft, current))
    }

    pub(super) fn eq_pending(&mut self, values: &AstroSettings) -> bool {
        let Some((_, draft, current)) = self.selected_equalizer(values) else {
            return false;
        };
        if let Some(current) = current {
            draft.observe(current);
        }
        draft.change.is_some()
    }

    pub(super) fn eq_actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        values: &AstroSettings,
        editable: bool,
        saving: bool,
    ) -> Option<AstroEdit> {
        let (target, draft, current) = self.selected_equalizer(values)?;
        let mut pending = draft.change?;
        if let Some(current) = current
            && pending.expected != current
            && !saving
        {
            draft.draft_review_open = false;
            draft.review_changes(ui, lang, target, current, pending, editable);
            return None;
        }
        let baseline = current.unwrap_or(pending.expected);
        let baseline_label = equalizer_reference_label(lang, current.is_some());
        let valid = pending
            .value
            .iter()
            .zip(baseline)
            .all(|(&band, previous)| band.can_replace(previous));
        let (apply, discard) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(match target {
                    EqTarget::Headphones => lang.text(
                        "Headphone EQ draft",
                        "Borrador de ecualización de auriculares",
                    ),
                    EqTarget::Microphone => lang.text(
                        "Microphone EQ draft",
                        "Borrador de ecualización de micrófono",
                    ),
                });
                if ui
                    .button(lang.text("Review bands…", "Revisar bandas…"))
                    .clicked()
                {
                    draft.draft_review_open = true;
                }
                let apply = ui
                    .add_enabled(
                        editable && !saving && valid && current == Some(pending.expected),
                        egui::Button::new(lang.text("Apply", "Aplicar"))
                            .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                let discard = ui
                    .add_enabled(
                        !saving,
                        egui::Button::new(lang.text("Discard", "Descartar")),
                    )
                    .clicked();
                if saving {
                    ui.spinner();
                    ui.weak(lang.text("Applying settings…", "Aplicando ajustes…"));
                } else if current.is_none() {
                    ui.weak(lang.text(
                        "A current curve is needed to apply this draft.",
                        "Hace falta una lectura actual de la curva para aplicar el borrador.",
                    ));
                } else if !valid {
                    ui.weak(lang.text(
                        "Review the frequency, gain and Q values before applying.",
                        "Revisa los valores de frecuencia, ganancia y Q antes de aplicar.",
                    ));
                }
                (apply, discard)
            })
            .inner;
        if discard {
            draft.change = None;
            draft.draft_review_open = false;
            draft.pending_preset = None;
            ui.ctx().request_repaint();
            return None;
        }
        if draft.draft_review_open {
            draft.draft_review_open = show_draft_review(
                ui.ctx(),
                lang,
                target,
                &baseline,
                baseline_label,
                &mut pending.value,
                !saving,
            );
            if draft
                .change
                .is_some_and(|change| change.value != pending.value)
            {
                draft.change = (pending.value != baseline).then_some(pending);
                ui.ctx().request_repaint();
            }
            return None;
        }
        apply.then_some(match target {
            EqTarget::Headphones => AstroEdit::HeadphoneEq {
                expected: pending.expected,
                value: pending.value,
            },
            EqTarget::Microphone => AstroEdit::MicrophoneEq {
                expected: pending.expected,
                value: pending.value,
            },
        })
    }
}

fn equalizer_reference_label(lang: Language, current: bool) -> &'static str {
    if current {
        lang.text("On device", "En el dispositivo")
    } else {
        lang.text("Original reading", "Lectura original")
    }
}

#[derive(Default)]
struct EqDraft {
    saved_slot: Option<usize>,
    comparison: Option<EqComparisonSource>,
    plot: EqPlot,
    presets: PresetPicker,
    change: Option<Draft<[AstroEqBand; 10]>>,
    review: Option<CurveReview>,
    draft_review_open: bool,
    pending_preset: Option<EqPresetLoad>,
}

struct EqPresetLoad {
    name: String,
    curve: EqCurve,
    active: EqCurve,
    draft: EqCurve,
}

#[derive(Clone, Copy)]
enum EqComparisonSource {
    Base,
    Local,
}

struct EqComparison {
    label: String,
    bands: [AstroEqBand; 10],
}

impl EqDraft {
    fn observe(&mut self, current: [AstroEqBand; 10]) {
        reconcile(&mut self.change, current);
        if self.change.is_none() {
            self.draft_review_open = false;
            self.pending_preset = None;
        }
        if self
            .change
            .is_none_or(|pending| pending.expected == current)
        {
            self.review = None;
        }
    }

    fn load_preset(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        current: EqCurve,
        before: EqCurve,
        selected: Option<(String, EqCurve)>,
        editable: bool,
    ) -> EqCurve {
        if let Some((name, curve)) = selected {
            if self.change.is_none() {
                return curve;
            }
            self.pending_preset = Some(EqPresetLoad {
                name,
                curve,
                active: current,
                draft: before,
            });
        }
        let Some(preset) = &self.pending_preset else {
            return before;
        };
        let current_draft = editable && preset.active == current && preset.draft == before;
        let modal = egui::Modal::new(egui::Id::unique("astro-replace-eq-draft")).show(ui.ctx(), |ui| {
            ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(270.0, 480.0));
            ui.heading(lang.text("Replace equalizer draft?", "¿Sustituir el borrador de ecualización?"));
            ui.strong(&preset.name);
            let changes = preset.draft.iter().zip(preset.curve).filter(|(old, new)| **old != *new).count();
            if current_draft {
                ui.label(match (lang, changes) {
                    (Language::English, 1) => "This curve changes 1 band in your current draft.".to_owned(),
                    (Language::Spanish, 1) => "Esta curva cambia 1 banda del borrador actual.".to_owned(),
                    (Language::English, _) => format!("This curve changes {changes} bands in your current draft."),
                    (Language::Spanish, _) => format!("Esta curva cambia {changes} bandas del borrador actual."),
                });
            } else {
                ui.weak(lang.text(
                    "The draft or the device curve changed. Review the current values first.",
                    "El borrador o la curva del dispositivo cambió. Revisa primero los valores actuales.",
                ));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let keep = ui.button(lang.text("Keep current draft", "Conservar el borrador actual")).clicked();
                let replace = ui.add_enabled(
                    current_draft,
                    egui::Button::new(lang.text("Replace draft", "Sustituir borrador")),
                ).clicked();
                (replace, keep)
            }).inner
        });
        let (replace, keep) = modal.inner;
        if replace {
            let curve = preset.curve;
            self.pending_preset = None;
            return curve;
        }
        if keep || modal.should_close() {
            self.pending_preset = None;
        }
        before
    }

    fn review_changes(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        target: EqTarget,
        current: [AstroEqBand; 10],
        pending: Draft<[AstroEqBand; 10]>,
        editable: bool,
    ) {
        let (review, discard) = ui
            .horizontal_wrapped(|ui| {
                ui.strong(lang.text("The active curve changed", "La curva activa cambió"));
                let review = ui
                    .button(lang.text("Review curve changes…", "Revisar cambios de la curva…"))
                    .clicked();
                let discard = ui.button(lang.text("Discard", "Descartar")).clicked();
                (review, discard)
            })
            .inner;
        if discard {
            self.change = None;
            self.review = None;
            self.pending_preset = None;
            ui.ctx().request_repaint();
            return;
        }
        if review {
            self.review = Some(CurveReview::new(current));
        }
        if let Some(review) = &mut self.review {
            let (value, close) = review.show(ui.ctx(), lang, target, current, pending, editable);
            if let Some(value) = value {
                self.change = (value != current).then_some(Draft {
                    expected: current,
                    value,
                });
                ui.ctx().request_repaint();
            }
            if close || value.is_some() {
                self.review = None;
            }
        }
    }
}

#[derive(Default)]
struct EqPlot {
    selected_band: usize,
    drag: Option<EqDrag>,
}

#[derive(Clone, Copy)]
struct EqDrag {
    index: usize,
    origin: egui::Pos2,
    band: AstroEqBand,
    span: f32,
}

#[derive(Default)]
struct PresetPicker {
    library: Option<Result<EqPresetLibrary, EqPresetError>>,
    selected: Option<String>,
    name: String,
    confirm_delete: Option<EqPreset>,
    status: Option<Result<(), EqPresetError>>,
    base_copy: Option<BaseEqCopy>,
}

struct BaseEqCopy {
    slot: usize,
    bands: EqCurve,
    name: String,
}

impl PresetPicker {
    fn copy_base_curve(&mut self, lang: Language, index: usize, bands: EqCurve) {
        let slot = index + 1;
        self.base_copy = Some(BaseEqCopy {
            slot,
            bands,
            name: format!("{} {slot}", lang.text("Base slot", "Ranura de la base")),
        });
        self.confirm_delete = None;
        self.status = None;
    }

    fn selected_preset(&self, target: EqTarget) -> Option<&EqPreset> {
        let name = self.selected.as_ref()?;
        self.library
            .as_ref()?
            .as_ref()
            .ok()?
            .presets(target)
            .iter()
            .find(|preset| &preset.name == name)
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        target: EqTarget,
        mut curve: Option<(&EqCurve, &mut EqCurve)>,
        can_load: bool,
    ) -> bool {
        let mut compare = false;
        egui::CollapsingHeader::new(lang.text("Presets on this PC", "Ajustes guardados en este PC"))
            .id_salt("astro-local-eq")
            .open(self.base_copy.is_some().then_some(true))
            .show(ui, |ui| {
                let result = self.library.get_or_insert_with(EqPresetLibrary::load);
                let library = match result {
                    Ok(library) => library,
                    Err(error) => {
                        ui.colored_label(ui.visuals().error_fg_color, preset_error(lang, error));
                        if ui.button(lang.text("Retry", "Reintentar")).clicked() {
                            *result = EqPresetLibrary::load();
                        }
                        if self.base_copy.is_some()
                            && ui.button(lang.text("Cancel copy", "Cancelar copia")).clicked()
                        {
                            self.base_copy = None;
                        }
                        return;
                    }
                };
                let mut remove = false;
                let mut add = None;
                let presets = library.presets(target);
                if !presets.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let label = ui.label(lang.text("Preset", "Ajuste guardado"));
                        let prior = self.selected.clone();
                        egui::ComboBox::from_id_salt(label.id)
                            .selected_text(self.selected.as_deref().unwrap_or(lang.text("Choose a preset", "Elige un ajuste")))
                            .show_ui(ui, |ui| {
                                for preset in presets {
                                    ui.selectable_value(&mut self.selected, Some(preset.name.clone()), &preset.name);
                                }
                            })
                            .response.labelled_by(label.id);
                        if self.selected != prior {
                            self.confirm_delete = None;
                            self.status = None;
                            compare = curve.is_some();
                        }
                        if let Some(preset) = presets.iter().find(|preset| Some(&preset.name) == self.selected.as_ref()) {
                            if let Some((current, value)) = &mut curve {
                                if ui.button(lang.text("Compare", "Comparar")).clicked() {
                                    compare = true;
                                }
                                let compatible = preset.bands.iter().zip(*current)
                                    .all(|(&band, &previous)| band.can_replace(previous));
                                if ui.add_enabled(
                                    can_load && compatible && **value != preset.bands,
                                    egui::Button::new(lang.text("Load into draft", "Cargar en el borrador"))
                                ).on_disabled_hover_text(lang.text(
                                    "Loading requires compatible filter values and an editable draft.",
                                    "Para cargar el ajuste, los filtros deben ser compatibles y el borrador debe poder editarse.",
                                )).clicked() {
                                    **value = preset.bands;
                                }
                            }
                            if ui.button(lang.text("Delete…", "Eliminar…")).clicked() {
                                self.confirm_delete = Some(preset.clone());
                                self.status = None;
                            }
                        }
                    });
                }
                if let Some(preset) = &self.confirm_delete {
                    ui.horizontal_wrapped(|ui| {
                        let question = match lang {
                            Language::English => format!("Delete “{}” from this PC?", preset.name),
                            Language::Spanish => format!("¿Eliminar «{}» de este PC?", preset.name),
                        };
                        ui.colored_label(ui.visuals().warn_fg_color, question);
                        remove = ui.button(lang.text("Delete preset", "Eliminar ajuste")).clicked();
                    });
                    if ui.button(lang.text("Cancel", "Cancelar")).clicked() {
                        self.confirm_delete = None;
                    }
                } else if self.base_copy.is_some() || curve.is_some() {
                    if let Some(copy) = &self.base_copy {
                        ui.strong(format!(
                            "{} {}",
                            lang.text("Copy of base slot", "Copia de la ranura de la base"),
                            copy.slot,
                        ));
                    }
                    let mut cancel_copy = false;
                    ui.horizontal_wrapped(|ui| {
                        let (name, bands, button) = if let Some(copy) = &mut self.base_copy {
                            (&mut copy.name, copy.bands, lang.text("Save copy on this PC", "Guardar copia en este PC"))
                        } else if let Some((_, value)) = curve.as_ref() {
                            (&mut self.name, **value, lang.text("Save curve on this PC", "Guardar curva en este PC"))
                        } else {
                            return;
                        };
                        let input = ui.add(
                            egui::TextEdit::singleline(name)
                                .desired_width(175.0)
                                .hint_text(lang.text("New preset name", "Nombre del nuevo ajuste")),
                        );
                        if input.changed() {
                            self.status = None;
                        }
                        if ui.add_enabled(!name.trim().is_empty(), egui::Button::new(button)).clicked() {
                            add = Some((name.trim().to_owned(), bands));
                        }
                        if self.base_copy.is_some() {
                            cancel_copy = ui.button(lang.text("Cancel copy", "Cancelar copia")).clicked();
                        }
                    });
                    if cancel_copy {
                        self.base_copy = None;
                        self.status = None;
                        ui.ctx().request_repaint();
                    }
                } else if presets.is_empty() {
                    ui.weak(lang.text("No presets saved for this equalizer.", "Aún no hay ajustes guardados para este ecualizador."));
                }
                if remove && let Some(preset) = self.confirm_delete.take() {
                    let result = library.remove(target, &preset);
                    if result.is_ok() || matches!(result, Err(EqPresetError::PresetNotFound | EqPresetError::PresetChanged)) {
                        self.selected = None;
                    }
                    if matches!(result, Err(EqPresetError::PresetNotFound | EqPresetError::PresetChanged))
                        && let Ok(fresh) = EqPresetLibrary::load()
                    {
                        *library = fresh;
                    }
                    self.status = Some(result);
                }
                if let Some((name, bands)) = add {
                    let result = library.add(target, &name, bands);
                    if result.is_ok() {
                        self.selected = Some(name);
                        if self.base_copy.take().is_none() {
                            self.name.clear();
                        }
                    } else if matches!(result, Err(EqPresetError::DuplicateName))
                        && let Ok(fresh) = EqPresetLibrary::load()
                    {
                        *library = fresh;
                    }
                    self.status = Some(result);
                }
                if let Some(status) = self.status.as_ref() {
                    match status {
                        Ok(()) => { ui.weak(lang.text("Preset library updated.", "Biblioteca de ajustes actualizada.")); }
                        Err(error) => { ui.colored_label(ui.visuals().error_fg_color, preset_error(lang, error)); }
                    }
                }
            });
        compare
    }
}

fn preset_error(lang: Language, error: &EqPresetError) -> &'static str {
    match error {
        EqPresetError::InvalidName => lang.text(
            "Enter a name of up to 64 characters without control characters.",
            "Introduce un nombre de hasta 64 caracteres sin caracteres de control.",
        ),
        EqPresetError::DuplicateName => lang.text(
            "A preset with this name already exists.",
            "Ya hay un ajuste con ese nombre.",
        ),
        EqPresetError::InvalidBands => lang.text(
            "The curve contains a frequency or gain outside the supported range.",
            "La curva contiene una frecuencia o ganancia fuera del intervalo admitido.",
        ),
        EqPresetError::PresetNotFound | EqPresetError::PresetChanged => lang.text(
            "The preset changed in another session.",
            "El ajuste cambió en otra sesión.",
        ),
        EqPresetError::LockBusy => lang.text(
            "Another SPM session is updating the library. Try again.",
            "Otra instancia de SPM está actualizando la biblioteca. Vuelve a intentarlo.",
        ),
        _ => lang.text(
            "Could not open or update the preset library.",
            "No se pudo abrir o actualizar la biblioteca de ajustes.",
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scalar {
    Volume,
    Sidetone,
    Brightness,
    NoiseGate,
    Sleep,
    Alerts,
}

impl Scalar {
    fn label(self, lang: Language) -> &'static str {
        match self {
            Self::Volume => lang.text("Headset volume", "Volumen de auriculares"),
            Self::Sidetone => lang.text("Sidetone", "Retorno del micrófono"),
            Self::Brightness => lang.text("Base brightness", "Brillo de la base"),
            Self::NoiseGate => lang.text("Noise gate", "Puerta de ruido"),
            Self::Sleep => lang.text("Automatic sleep", "Suspensión automática"),
            Self::Alerts => lang.text("Alert sounds", "Avisos sonoros"),
        }
    }

    fn choices(self) -> &'static [(u8, &'static str, &'static str)] {
        match self {
            Self::NoiseGate => &[
                (0, "Off", "Desactivada"),
                (1, "Home", "Casa"),
                (2, "Night", "Noche"),
                (4, "Tournament", "Torneo"),
            ],
            Self::Sleep => &[
                (0, "Never", "Nunca"),
                (15, "15 min", "15 min"),
                (30, "30 min", "30 min"),
                (60, "60 min", "60 min"),
            ],
            Self::Alerts => &[
                (0, "Off", "Desactivados"),
                (1, "All", "Todos"),
                (2, "Minimal", "Mínimos"),
            ],
            _ => &[],
        }
    }

    fn max(self) -> u8 {
        match self {
            Self::Volume => 21,
            Self::Sidetone => 6,
            _ => 100,
        }
    }

    fn value_label(self, lang: Language, value: u8) -> String {
        match self {
            Self::Volume | Self::Sidetone => format!("{value}/{}", self.max()),
            Self::Brightness => format!("{value}%"),
            _ => self
                .choices()
                .iter()
                .find(|entry| entry.0 == value)
                .map_or_else(
                    || format!("{value}"),
                    |entry| lang.text(entry.1, entry.2).to_owned(),
                ),
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    lang: Language,
    values: &AstroSettings,
    drafts: &mut AstroDrafts,
    editable: bool,
    section: AstroSection,
    anchor: &mut Option<SettingsAnchor>,
) -> Option<AstroEdit> {
    match section {
        AstroSection::Listening => {
            settings_card(ui, |ui| {
                scalar(
                    ui,
                    lang,
                    Scalar::Volume,
                    values.volume,
                    &mut drafts.volume,
                    editable,
                    anchor,
                );
                let label = lang.text(
                    "Headset game and voice balance",
                    "Balance de juego y voz del auricular",
                );
                if let Some(balance) = values.balance {
                    ui.separator();
                    SettingsAnchor::HeadsetBalance.scroll_to(anchor, ui.strong(label));
                    ui.weak(lang.text(
                        "Adjust the balance with the Game and Voice buttons on the right earcup.",
                        "Ajusta el balance con los botones Juego y Voz del auricular derecho.",
                    ));
                    let [game, voice] = game_voice_levels(balance);
                    ui.columns(2, |columns| {
                        for (column, label, level) in [
                            (0, lang.text("Game", "Juego"), game),
                            (1, lang.text("Voice", "Voz"), voice),
                        ] {
                            columns[column].label(format!("{label} · {level}%"));
                            columns[column].add(egui::ProgressBar::new(f32::from(level) / 100.0));
                        }
                    });
                } else {
                    SettingsAnchor::HeadsetBalance.scroll_to(anchor, unavailable(ui, lang, label));
                }
            });
            drafts.windows_audio.show_direction(
                ui,
                lang,
                &values.windows_endpoints,
                false,
                editable,
            )
        }
        AstroSection::Microphone => microphone(ui, lang, values, drafts, editable, anchor),
        AstroSection::Equalizer => {
            equalizer_section(ui, lang, values, drafts, editable);
            None
        }
        AstroSection::StreamPort => {
            if let Some(current) = values.stream_mix {
                stream(ui, lang, current, &mut drafts.stream, editable);
            } else if drafts.stream.is_some() {
                drafts.show_stream_draft_without_reading(ui, lang);
            } else {
                settings_card(ui, |ui| {
                    unavailable(
                        ui,
                        lang,
                        lang.text(
                            "StreamPort channel values",
                            "Los valores de los canales StreamPort",
                        ),
                    );
                });
            }
            None
        }
        AstroSection::Base => settings_card(ui, |ui| {
            scalar(
                ui,
                lang,
                Scalar::Brightness,
                values.brightness,
                &mut drafts.brightness,
                editable,
                anchor,
            );
            scalar(
                ui,
                lang,
                Scalar::Sleep,
                values.sleep_timeout,
                &mut drafts.sleep_timeout,
                editable,
                anchor,
            );
            scalar(
                ui,
                lang,
                Scalar::Alerts,
                values.alert_sounds,
                &mut drafts.alert_sounds,
                editable,
                anchor,
            );
            None
        }),
        AstroSection::WindowsAudio => {
            if values.windows_endpoints.is_empty() {
                settings_card(ui, |ui| {
                    unavailable(
                        ui,
                        lang,
                        lang.text(
                            "Windows audio endpoints",
                            "Los dispositivos de audio de Windows",
                        ),
                    );
                });
            }
            drafts
                .windows_audio
                .show(ui, lang, &values.windows_endpoints, editable, anchor)
        }
    }
}

fn microphone(
    ui: &mut egui::Ui,
    lang: Language,
    values: &AstroSettings,
    drafts: &mut AstroDrafts,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) -> Option<AstroEdit> {
    settings_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(lang.text("Microphone boom arm", "Brazo del micrófono"));
            match values.boom_raised {
                Some(true) => ui.label(lang.text(
                    "Raised · muted on headset",
                    "Levantado · silencio en el auricular",
                )),
                Some(false) => ui.label(lang.text("Lowered", "Bajado")),
                None => ui.weak(lang.text("Position unavailable", "Posición no disponible")),
            };
        });
    });
    let recording =
        drafts
            .windows_audio
            .show_direction(ui, lang, &values.windows_endpoints, true, editable);
    if !values
        .windows_endpoints
        .iter()
        .any(|endpoint| endpoint.microphone)
    {
        ui.add_space(12.0);
        settings_card(ui, |ui| {
            unavailable(
                ui,
                lang,
                lang.text("Windows recording", "Grabación de Windows"),
            );
        });
    }
    ui.add_space(12.0);
    settings_card(ui, |ui| {
        ui.heading(lang.text(
            "Headset microphone settings",
            "Ajustes del micrófono del auricular",
        ));
        scalar(
            ui,
            lang,
            Scalar::Sidetone,
            values.sidetone,
            &mut drafts.sidetone,
            editable,
            anchor,
        );
        scalar(
            ui,
            lang,
            Scalar::NoiseGate,
            values.noise_gate,
            &mut drafts.noise_gate,
            editable,
            anchor,
        );
    });
    recording
}

fn unavailable(ui: &mut egui::Ui, lang: Language, setting: &str) -> egui::Response {
    ui.weak(format!(
        "{setting} · {}",
        lang.text("No current reading", "Sin lectura actual")
    ))
}

fn equalizer_section(
    ui: &mut egui::Ui,
    lang: Language,
    values: &AstroSettings,
    drafts: &mut AstroDrafts,
    editable: bool,
) {
    settings_card(ui, |ui| {
        let headphone = values.headphone_eq;
        let microphone = values.microphone_eq;
        let available = [
            headphone.is_some()
                || values.headphone_eq_slots.iter().any(Option::is_some)
                || drafts.headphone_eq.change.is_some(),
            microphone.is_some()
                || values.microphone_eq_slots.iter().any(Option::is_some)
                || drafts.microphone_eq.change.is_some(),
        ];
        let default_target = if available[1] && !available[0] {
            EqTarget::Microphone
        } else {
            EqTarget::Headphones
        };
        if drafts.selected_eq_target.is_none() && available.contains(&true) {
            drafts.selected_eq_target = Some(default_target);
        }
        let target = drafts.selected_eq_target.unwrap_or(default_target);
        ui.horizontal_wrapped(|ui| {
            for (target_option, label) in [
                (
                    EqTarget::Headphones,
                    target_label(EqTarget::Headphones, lang, &drafts.headphone_eq, headphone),
                ),
                (
                    EqTarget::Microphone,
                    target_label(
                        EqTarget::Microphone,
                        lang,
                        &drafts.microphone_eq,
                        microphone,
                    ),
                ),
            ] {
                if ui
                    .selectable_label(target == target_option, label)
                    .clicked()
                {
                    drafts.selected_eq_target = Some(target_option);
                }
            }
        });
        let target = drafts.selected_eq_target.unwrap_or(default_target);
        let (current, slots, draft) = match target {
            EqTarget::Headphones => (
                headphone,
                &values.headphone_eq_slots,
                &mut drafts.headphone_eq,
            ),
            EqTarget::Microphone => (
                microphone,
                &values.microphone_eq_slots,
                &mut drafts.microphone_eq,
            ),
        };
        let Some(current) = current else {
            draft.pending_preset = None;
            let name = match target {
                EqTarget::Headphones => lang.text(
                    "Headphone equalizer data",
                    "Los datos del ecualizador de auriculares",
                ),
                EqTarget::Microphone => lang.text(
                    "Microphone equalizer data",
                    "Los datos del ecualizador del micrófono",
                ),
            };
            unavailable(ui, lang, name);
            ui.push_id(target, |ui| {
                base_eq_controls(ui, lang, slots, draft, None, false);
                draft.presets.show(ui, lang, target, None, false);
            });
            if let Some(pending) = draft.change {
                let mut curve = pending.value;
                ui.push_id(target, |ui| {
                    band_gain_plot(
                        ui,
                        lang,
                        &mut curve,
                        (&pending.expected, equalizer_reference_label(lang, false)),
                        &mut draft.plot,
                        false,
                        None,
                    );
                });
            }
            return;
        };
        ui.push_id(target, |ui| {
            equalizer(ui, lang, current, slots, draft, editable, target);
        });
    })
}

fn target_label(
    target: EqTarget,
    lang: Language,
    draft: &EqDraft,
    current: Option<[AstroEqBand; 10]>,
) -> String {
    let name = target.name(lang);
    if draft
        .change
        .is_some_and(|pending| current.is_none_or(|current| pending.value != current))
    {
        format!("{name} · {}", lang.text("Draft", "Borrador"))
    } else {
        name.to_owned()
    }
}

fn scalar(
    ui: &mut egui::Ui,
    lang: Language,
    setting: Scalar,
    current: Option<u8>,
    draft: &mut Option<Draft<u8>>,
    editable: bool,
    anchor: &mut Option<SettingsAnchor>,
) {
    ui.push_id(setting as u8, |ui| {
        let target = SettingsAnchor::AstroScalar(setting);
        let Some(current) = current else {
            target.scroll_to(anchor, unavailable(ui, lang, setting.label(lang)));
            return;
        };
        reconcile(draft, current);
        let mut value = draft.map_or(current, |draft| draft.value);
        let before = value;
        let active = editable && draft.is_none_or(|draft| draft.expected == current);
        let label = ui.strong(setting.label(lang));
        let label_id = label.id;
        target.scroll_to(anchor, label);
        ui.horizontal_wrapped(|ui| {
            let choices = setting.choices();
            if choices.is_empty() {
                ui.add_enabled(
                    active,
                    egui::Slider::new(&mut value, 0..=setting.max())
                        .custom_formatter(|value, _| setting.value_label(lang, value as u8)),
                )
                .labelled_by(label_id);
            } else {
                ui.add_enabled_ui(active, |ui| {
                    egui::ComboBox::from_id_salt("setting")
                        .selected_text(setting.value_label(lang, value))
                        .show_ui(ui, |ui| {
                            for &(code, en, es) in choices {
                                ui.selectable_value(&mut value, code, lang.text(en, es));
                            }
                        })
                        .response
                        .labelled_by(label_id);
                });
            }
            ui.weak(format!(
                "{} {}",
                lang.text("On device", "En el dispositivo"),
                setting.value_label(lang, current),
            ));
            if value != before {
                *draft = (value != current).then_some(Draft {
                    expected: current,
                    value,
                });
                ui.ctx().request_repaint();
            }
            if draft.is_some_and(|pending| pending.expected != current) {
                ui.weak(lang.text("Changed on device", "Cambió en el dispositivo"));
            }
        });
    });
}

type ScalarDraftField<'a> = (Scalar, &'a mut Option<Draft<u8>>, Option<u8>);

fn scalar_group_actions<const N: usize>(
    ui: &mut egui::Ui,
    lang: Language,
    editable: bool,
    saving: bool,
    apply_label: &str,
    review_open: &mut bool,
    mut fields: [ScalarDraftField<'_>; N],
) -> Option<[Option<(u8, u8)>; N]> {
    let changes = std::array::from_fn(|index| {
        let (_, draft, _) = &fields[index];
        draft.map(|draft| (draft.expected, draft.value))
    });
    let count = changes.iter().flatten().count();
    if count == 0 {
        *review_open = false;
        return None;
    }
    let missing = fields
        .iter()
        .any(|(_, draft, current)| draft.is_some() && current.is_none());
    let stale = fields
        .iter()
        .any(|(_, draft, current)| draft.is_some_and(|draft| Some(draft.expected) != *current));
    let (apply, discard) = ui
        .horizontal_wrapped(|ui| {
            ui.strong(match (lang, count) {
                (Language::English, 1) => "1 unapplied change".to_owned(),
                (Language::English, _) => format!("{count} unapplied changes"),
                (Language::Spanish, 1) => "1 cambio sin aplicar".to_owned(),
                (Language::Spanish, _) => format!("{count} cambios sin aplicar"),
            });
            if ui
                .button(lang.text("Review changes…", "Revisar cambios…"))
                .clicked()
            {
                *review_open = true;
            }
            let apply = ui
                .add_enabled(
                    editable && !saving && !stale,
                    egui::Button::new(apply_label).fill(ui.visuals().selection.bg_fill),
                )
                .clicked();
            let discard = ui
                .add_enabled(
                    !saving,
                    egui::Button::new(lang.text("Discard changes", "Descartar cambios")),
                )
                .clicked();
            if saving {
                ui.spinner();
                ui.weak(lang.text("Applying settings…", "Aplicando ajustes…"));
            } else if missing {
                ui.weak(lang.text(
                    "A current reading is needed for each pending setting.",
                    "Hace falta una lectura actual de cada ajuste pendiente.",
                ));
            } else if stale {
                ui.weak(lang.text(
                    "Review settings that changed on the device.",
                    "Revisa los ajustes que cambiaron en el dispositivo.",
                ));
            }
            (apply, discard)
        })
        .inner;
    if discard {
        for (_, draft, _) in fields {
            *draft = None;
        }
        *review_open = false;
        ui.ctx().request_repaint();
        return None;
    }
    if *review_open {
        let ctx = ui.ctx();
        let review =
            egui::Modal::new(ui.scope_id().with("headset-scalar-review")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
                ui.heading(lang.text(
                    "Review headset settings",
                    "Revisar ajustes de los auriculares",
                ));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 135.0).clamp(100.0, 350.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (setting, draft, current) in &mut fields {
                            let confirmed = current
                                .zip(**draft)
                                .map(|(value, pending)| (value, Some(pending.value)));
                            ui.push_id(*setting as u8, |ui| {
                                review_field(
                                    ui,
                                    lang,
                                    setting.label(lang),
                                    draft,
                                    confirmed,
                                    !saving,
                                    |value| setting.value_label(lang, value),
                                );
                            });
                        }
                    });
                ui.button(lang.text("Back to editing", "Volver a editar"))
                    .clicked()
            });
        *review_open = !review.inner
            && !review.should_close()
            && fields.iter().any(|(_, draft, _)| draft.is_some());
        return None;
    }
    apply.then_some(changes)
}

fn stream(
    ui: &mut egui::Ui,
    lang: Language,
    current: [AstroStreamChannel; 5],
    draft: &mut Option<Draft<[AstroStreamChannel; 5]>>,
    editable: bool,
) {
    reconcile_stream_draft(draft, current);
    let before = draft.unwrap_or(Draft {
        expected: current,
        value: current,
    });
    let mut pending = before;
    let channels = stream_channels(lang);
    settings_card(ui, |ui| {
        ui.label(lang.text(
            "Set what goes into the stream and adjust the overall output.",
            "Ajusta qué audio entra en la transmisión y el nivel de salida general.",
        ));
        ui.spacing_mut().slider_width = (ui.available_width() - 395.0).clamp(85.0, 300.0);
        egui::Grid::new("astro-stream-channels")
            .num_columns(5)
            .spacing([14.0, 12.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label(lang.text("Channel", "Canal"));
                let level = ui.label(lang.text("Level", "Nivel"));
                let mute = ui.label(lang.text("Mute", "Silenciar"));
                ui.label(lang.text("On device", "En el dispositivo"));
                ui.label("");
                ui.end_row();
                for (index, name) in channels {
                    let device = current[index];
                    let conflict = pending.expected[index] != device;
                    let active = editable && !conflict;
                    let channel = &mut pending.value[index];
                    let label = ui.strong(name);
                    ui.add_enabled(
                        active,
                        egui::Slider::new(&mut channel.level, 0..=32)
                            .trailing_fill(true)
                            .update_while_editing(false)
                            .custom_formatter(|step, _| format!("{}%", stream_percent(step as u8)))
                            .custom_parser(parse_stream_percent),
                    )
                    .labelled_by(label.id)
                    .labelled_by(level.id);
                    ui.add_enabled(editable, egui::Checkbox::without_text(&mut channel.muted))
                        .labelled_by(label.id)
                        .labelled_by(mute.id);
                    ui.label(stream_channel_value(lang, device));
                    if conflict {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            lang.text("Review", "Revisar"),
                        );
                    } else if *channel != device {
                        if ui
                            .add_enabled(
                                editable,
                                egui::Button::new(lang.text("Restore", "Restaurar")).small(),
                            )
                            .labelled_by(label.id)
                            .clicked()
                        {
                            *channel = device;
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        if pending.expected != current {
            ui.add_space(10.0);
            ui.strong(lang.text("Review changed channels", "Revisar canales modificados"));
            for (index, name) in channels {
                if pending.expected[index] == current[index] {
                    continue;
                }
                ui.push_id(("stream-conflict", index), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let label = ui.strong(name);
                        let device = stream_percent(current[index].level);
                        let draft = stream_percent(pending.value[index].level);
                        ui.label(match lang {
                            Language::English => format!("Device {device}% · Draft {draft}%"),
                            Language::Spanish => {
                                format!("Dispositivo {device}% · Borrador {draft}%")
                            }
                        });
                        if ui
                            .add_enabled(
                                editable,
                                egui::Button::new(
                                    lang.text("Use device level", "Usar nivel del dispositivo"),
                                ),
                            )
                            .labelled_by(label.id)
                            .clicked()
                        {
                            pending.value[index].level = current[index].level;
                            pending.expected[index] = current[index];
                        }
                        if ui
                            .add_enabled(
                                editable,
                                egui::Button::new(
                                    lang.text("Keep draft level", "Conservar nivel del borrador"),
                                ),
                            )
                            .labelled_by(label.id)
                            .clicked()
                        {
                            pending.expected[index] = current[index];
                        }
                    });
                });
            }
        }
    });
    if pending.expected != before.expected || pending.value != before.value {
        *draft = (pending.value != current).then_some(pending);
        ui.ctx().request_repaint();
    }
}

fn stream_channels(lang: Language) -> [(usize, &'static str); 5] {
    [
        (0, lang.text("Main output", "Salida general")),
        (2, lang.text("Game", "Juego")),
        (4, lang.text("Voice", "Voz")),
        (1, lang.text("Microphone", "Micrófono")),
        (3, "Bluetooth"),
    ]
}

fn stream_comparison(
    ui: &mut egui::Ui,
    lang: Language,
    pending: Draft<[AstroStreamChannel; 5]>,
    current: Option<[AstroStreamChannel; 5]>,
) {
    let before = current.unwrap_or(pending.expected);
    let before_label = if current.is_some() {
        lang.text("On device", "En el dispositivo")
    } else {
        lang.text("Original value", "Valor original")
    };
    for (index, name) in stream_channels(lang) {
        if before[index] == pending.value[index] {
            continue;
        }
        ui.strong(name);
        ui.columns(2, |columns| {
            columns[0].weak(before_label);
            columns[0].label(stream_channel_value(lang, before[index]));
            columns[1].weak(lang.text("Draft", "Borrador"));
            columns[1].strong(stream_channel_value(lang, pending.value[index]));
        });
        ui.separator();
    }
}

fn stream_channel_value(lang: Language, channel: AstroStreamChannel) -> String {
    let percent = stream_percent(channel.level);
    if channel.muted {
        let muted = lang.text("Muted", "Silenciado");
        format!("{percent}% · {muted}")
    } else {
        format!("{percent}%")
    }
}

fn stream_percent(step: u8) -> u8 {
    ((u16::from(step) * 100 + 16) / 32) as u8
}

fn parse_stream_percent(text: &str) -> Option<f64> {
    let percent = text.trim().trim_end_matches('%').trim().replace(',', ".");
    let percent: f64 = percent.parse().ok()?;
    (0.0..=100.0)
        .contains(&percent)
        .then(|| (percent * 32.0 / 100.0).round())
}

fn reconcile_stream_draft(
    draft: &mut Option<Draft<[AstroStreamChannel; 5]>>,
    current: [AstroStreamChannel; 5],
) {
    if let Some(pending) = draft {
        for (index, device) in current.iter().enumerate() {
            let expected = &mut pending.expected[index];
            let proposed = &mut pending.value[index];
            if expected.level == proposed.level || proposed.level == device.level {
                expected.level = device.level;
                proposed.level = device.level;
            }
            if expected.muted == proposed.muted || proposed.muted == device.muted {
                expected.muted = device.muted;
                proposed.muted = device.muted;
            }
        }
    }
    reconcile(draft, current);
}

fn base_eq_slot_label(lang: Language, index: usize, curve: Option<EqCurve>) -> String {
    let mut label = format!("{} {}", lang.text("Slot", "Ranura"), index + 1);
    if curve.is_some_and(|bands| bands.iter().all(|band| band.gain_steps == 0)) {
        label.push_str(lang.text(" · Flat", " · Plana"));
    }
    label
}

fn base_eq_controls(
    ui: &mut egui::Ui,
    lang: Language,
    slots: &[Option<EqCurve>; 4],
    draft: &mut EqDraft,
    current: Option<&EqCurve>,
    editable: bool,
) -> Option<EqCurve> {
    let mut load = None;
    if slots.iter().any(Option::is_some) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Curve from the base", "Curva de la base"));
            let prior = draft.saved_slot;
            egui::ComboBox::from_id_salt("saved-curve")
                .selected_text(draft.saved_slot.map_or_else(
                    || lang.text("Choose a slot", "Elige una ranura").to_owned(),
                    |index| base_eq_slot_label(lang, index, slots[index]),
                ))
                .show_ui(ui, |ui| {
                    for (index, curve) in slots.iter().enumerate() {
                        if curve.is_some() {
                            ui.selectable_value(
                                &mut draft.saved_slot,
                                Some(index),
                                base_eq_slot_label(lang, index, *curve),
                            );
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            if draft.saved_slot != prior {
                draft.comparison = Some(EqComparisonSource::Base);
            }
            if let Some(index) = draft.saved_slot
                && let Some(curve) = slots[index]
            {
                if current.is_some() && ui.button(lang.text("Compare", "Comparar")).clicked() {
                    draft.comparison = Some(EqComparisonSource::Base);
                }
                if ui
                    .button(lang.text("Copy to this PC…", "Copiar a este PC…"))
                    .clicked()
                {
                    draft.presets.copy_base_curve(lang, index, curve);
                }
                if let Some(current) = current {
                    let compatible = curve
                        .iter()
                        .zip(current)
                        .all(|(&band, &previous)| band.can_replace(previous));
                    let value = draft
                        .change
                        .as_ref()
                        .map_or(current, |change| &change.value);
                    if ui
                        .add_enabled(
                            editable && compatible && &curve != value,
                            egui::Button::new(
                                lang.text("Load into draft", "Cargar en el borrador"),
                            ),
                        )
                        .clicked()
                    {
                        load = Some(curve);
                    }
                    if !compatible {
                        ui.weak(lang.text(
                            "This curve uses values unavailable for editing.",
                            "Esta curva contiene valores que no se pueden editar.",
                        ));
                    }
                }
            }
        });
    }
    load
}

fn equalizer(
    ui: &mut egui::Ui,
    lang: Language,
    current: EqCurve,
    slots: &[Option<EqCurve>; 4],
    draft: &mut EqDraft,
    editable: bool,
    target: EqTarget,
) {
    draft.observe(current);
    let before = draft.change.map_or(current, |draft| draft.value);
    let active = editable && draft.change.is_none_or(|draft| draft.expected == current);
    let base_load = base_eq_controls(ui, lang, slots, draft, Some(&current), active);
    let mut local = before;
    if draft
        .presets
        .show(ui, lang, target, Some((&current, &mut local)), active)
    {
        draft.comparison = Some(EqComparisonSource::Local);
    }
    let selected = if local != before {
        draft
            .presets
            .selected_preset(target)
            .map(|preset| (preset.name.clone(), local))
    } else {
        base_load
            .zip(draft.saved_slot)
            .map(|(curve, slot)| (base_eq_slot_label(lang, slot, Some(curve)), curve))
    };
    let mut value = draft.load_preset(ui, lang, current, before, selected, active);
    let mut comparison = draft.comparison.and_then(|source| match source {
        EqComparisonSource::Base => {
            let index = draft.saved_slot?;
            slots[index].map(|bands| EqComparison {
                label: base_eq_slot_label(lang, index, Some(bands)),
                bands,
            })
        }
        EqComparisonSource::Local => {
            draft
                .presets
                .selected_preset(target)
                .map(|preset| EqComparison {
                    label: preset.name.clone(),
                    bands: preset.bands,
                })
        }
    });
    ui.horizontal_wrapped(|ui| {
        if comparison.is_some()
            && ui
                .button(lang.text("Hide comparison", "Ocultar comparación"))
                .clicked()
        {
            draft.comparison = None;
            comparison = None;
        }
        if ui
            .add_enabled(
                active && value.iter().any(|band| band.gain_steps != 0),
                egui::Button::new(
                    lang.text("Set all gains to 0 dB", "Poner todas las ganancias a 0 dB"),
                ),
            )
            .on_hover_text(lang.text(
                "Keep each band's frequency and Q.",
                "Conserva la frecuencia y el Q de cada banda.",
            ))
            .clicked()
        {
            for band in &mut value {
                band.gain_steps = 0;
            }
        }
    });
    band_gain_plot(
        ui,
        lang,
        &mut value,
        (&current, equalizer_reference_label(lang, true)),
        &mut draft.plot,
        active,
        comparison.as_ref(),
    );
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(lang.text("Band", "Banda"));
        let selected = draft.plot.selected_band;
        egui::ComboBox::from_id_salt("astro-eq-selected-band")
            .selected_text(format!(
                "{} · {} Hz",
                selected + 1,
                value[selected].frequency
            ))
            .show_ui(ui, |ui| {
                for (index, band) in value.iter().enumerate() {
                    ui.selectable_value(
                        &mut draft.plot.selected_band,
                        index,
                        format!("{} · {} Hz", index + 1, band.frequency),
                    );
                }
            })
            .response
            .labelled_by(label.id);
        let selected = draft.plot.selected_band;
        let band = &mut value[selected];
        let frequency = ui.label(lang.text("Frequency", "Frecuencia"));
        ui.add_enabled(active, frequency_field(band))
            .labelled_by(frequency.id);
        let gain = ui.label(lang.text("Gain", "Ganancia"));
        ui.add_enabled(active, gain_field(band))
            .labelled_by(gain.id);
        let quality = ui.label("Q");
        ui.add_enabled(active, quality_field(band))
            .labelled_by(quality.id);
        if ui
            .add_enabled(
                active && *band != current[selected],
                egui::Button::new(lang.text("Restore band", "Restaurar banda")),
            )
            .on_hover_text(lang.text(
                "Restore this band's current device values in the draft.",
                "Recupera en el borrador los valores actuales de esta banda en el dispositivo.",
            ))
            .clicked()
        {
            *band = current[selected];
        }
    });
    let selected = draft.plot.selected_band;
    if value[selected] != current[selected] {
        ui.weak(format!(
            "{} · {} {} · {}",
            lang.text("On device", "En el dispositivo"),
            lang.text("Band", "Banda"),
            selected + 1,
            describe_band(lang, &current[selected]),
        ));
    }
    egui::CollapsingHeader::new(lang.text("All bands", "Todas las bandas"))
        .id_salt("astro-eq-precise-fields")
        .show(ui, |ui| {
            egui::Grid::new("astro-eq-band-inputs")
                .striped(true)
                .show(ui, |ui| {
                    ui.strong(lang.text("Band", "Banda"));
                    let frequency = ui.strong(lang.text("Frequency", "Frecuencia"));
                    let gain = ui.strong(lang.text("Gain", "Ganancia"));
                    let quality = ui.strong("Q");
                    ui.end_row();
                    for (index, band) in value.iter_mut().enumerate() {
                        ui.selectable_value(
                            &mut draft.plot.selected_band,
                            index,
                            (index + 1).to_string(),
                        );
                        ui.add_enabled(active, frequency_field(band))
                            .labelled_by(frequency.id);
                        ui.add_enabled(active, gain_field(band))
                            .labelled_by(gain.id);
                        ui.add_enabled(active, quality_field(band))
                            .labelled_by(quality.id);
                        ui.end_row();
                    }
                })
        });
    if value != before {
        draft.change = (value != current).then_some(Draft {
            expected: current,
            value,
        });
        ui.ctx().request_repaint();
    }
}

fn frequency_field(band: &mut AstroEqBand) -> egui::DragValue<'_> {
    egui::DragValue::new(&mut band.frequency)
        .range(20..=20_000)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .suffix(" Hz")
}

fn gain_field(band: &mut AstroEqBand) -> egui::DragValue<'_> {
    egui::DragValue::new(&mut band.gain_steps)
        .range(EQ_MIN_GAIN..=EQ_MAX_GAIN)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .custom_formatter(|value, _| format!("{:.2} dB", value / 20.0))
        .custom_parser(|text| {
            let db = text.trim().trim_end_matches("dB").trim().replace(',', ".");
            Some((db.parse::<f64>().ok()? * 20.0).round())
        })
}

fn quality_field(band: &mut AstroEqBand) -> egui::DragValue<'_> {
    egui::DragValue::new(&mut band.q_steps)
        .range(0..=255)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .custom_formatter(|value, _| format!("{:.2}", value / 32.0))
        .custom_parser(|text| {
            Some((text.trim().replace(',', ".").parse::<f64>().ok()? * 32.0).round())
        })
}

const EQ_MIN_FREQUENCY: f32 = 20.0;
const EQ_MAX_FREQUENCY: f32 = 20_000.0;
const EQ_MIN_GAIN: i8 = -120;
const EQ_MAX_GAIN: i8 = 120;

fn eq_x(frequency: f32, rect: egui::Rect) -> f32 {
    let fraction = (frequency.max(EQ_MIN_FREQUENCY).ln() - EQ_MIN_FREQUENCY.ln())
        / (EQ_MAX_FREQUENCY.ln() - EQ_MIN_FREQUENCY.ln());
    egui::lerp(rect.left()..=rect.right(), fraction.clamp(0.0, 1.0))
}

fn eq_frequency_at(x: f32, rect: egui::Rect) -> u16 {
    let fraction = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
    egui::lerp(EQ_MIN_FREQUENCY.ln()..=EQ_MAX_FREQUENCY.ln(), fraction)
        .exp()
        .round() as u16
}

fn eq_gain_y(db: f32, rect: egui::Rect, span: f32) -> f32 {
    egui::lerp(rect.top()..=rect.bottom(), 0.5 - db / (2.0 * span))
}

fn eq_gain_at(y: f32, rect: egui::Rect, span: f32) -> i8 {
    let fraction = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
    ((1.0 - 2.0 * fraction) * span * 20.0)
        .round()
        .clamp(f32::from(EQ_MIN_GAIN), f32::from(EQ_MAX_GAIN)) as i8
}

fn band_gain_plot(
    ui: &mut egui::Ui,
    lang: Language,
    bands: &mut [AstroEqBand; 10],
    reference: (&EqCurve, &str),
    state: &mut EqPlot,
    enabled: bool,
    comparison: Option<&EqComparison>,
) {
    let (current, reference_label) = reference;
    let mut estimate = astro_eq_response::estimate(bands);
    let active_estimate = (*bands != *current)
        .then(|| astro_eq_response::estimate(current))
        .flatten();
    let comparison_matches_draft =
        comparison.is_some_and(|comparison| comparison.bands == *bands && *bands != *current);
    let comparison_matches_device =
        comparison.is_some_and(|comparison| comparison.bands == *current);
    let comparison_estimate = comparison
        .filter(|_| !comparison_matches_draft && !comparison_matches_device)
        .and_then(|comparison| astro_eq_response::estimate(&comparison.bands));
    let extent = estimate
        .iter()
        .chain(&active_estimate)
        .chain(&comparison_estimate)
        .flatten()
        .fold(0.0_f32, |peak, &(_, db)| peak.max(db.abs()));
    let span = state
        .drag
        .map_or_else(|| (extent / 6.0).ceil().max(1.0) * 6.0, |drag| drag.span);
    let axis_color = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let active_color = ui.visuals().strong_text_color().gamma_multiply(0.65);
    let curve_color = ui.visuals().selection.stroke.color;
    let comparison_color = ui.visuals().warn_fg_color;
    ui.horizontal_wrapped(|ui| {
        if estimate.is_some() {
            ui.strong(lang.text(
                "Estimated EQ response",
                "Respuesta estimada del ecualizador",
            ))
            .on_hover_text(lang.text("Peaking filters at 48 kHz.", "Filtros de pico a 48 kHz."));
            if active_estimate.is_some() {
                ui.colored_label(active_color, reference_label);
                ui.colored_label(curve_color, lang.text("Draft", "Borrador"));
            } else if comparison.is_some() {
                let label = if *bands == *current {
                    reference_label
                } else {
                    lang.text("Draft", "Borrador")
                };
                ui.colored_label(curve_color, label);
            }
        } else {
            ui.strong(lang.text("Band gains", "Ganancia por banda"));
            ui.weak(lang.text(
                "Response unavailable for these filter values.",
                "No se puede estimar la respuesta con estos valores de filtro.",
            ));
        }
        if let Some(comparison) = comparison {
            let label = lang.text("Comparison", "Comparación");
            ui.colored_label(comparison_color, format!("{label} · {}", comparison.label));
            if comparison_matches_draft {
                ui.weak(lang.text("Matches the draft", "Coincide con el borrador"));
            } else if comparison_matches_device {
                ui.weak(lang.text("Matches the device", "Coincide con el dispositivo"));
            } else if comparison_estimate.is_none() {
                ui.weak(lang.text(
                    "Response unavailable for comparison",
                    "Respuesta no disponible para comparar",
                ));
            }
        }
    });
    if enabled {
        ui.weak(lang.text(
            "Drag a point to change frequency and gain. Hold Shift to keep the frequency fixed.",
            "Arrastra un punto para cambiar frecuencia y ganancia. Mantén Mayús para fijar la frecuencia.",
        ));
    }
    let (outer, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 174.0),
        if enabled {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        },
    );
    let plot = egui::Rect::from_min_max(
        outer.min + egui::vec2(34.0, 8.0),
        outer.max - egui::vec2(34.0, 17.0),
    );
    let painter = ui.painter_at(outer);
    let text_color = ui.visuals().weak_text_color();
    for (gain, label) in [
        (-span, format!("-{span:.0} dB")),
        (0.0, "0 dB".to_owned()),
        (span, format!("+{span:.0} dB")),
    ] {
        let y = eq_gain_y(gain, plot, span);
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(1.0, axis_color),
        );
        painter.text(
            egui::pos2(outer.left(), y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(10.0),
            text_color,
        );
    }
    for (frequency, label) in [
        (20.0, "20"),
        (100.0, "100"),
        (1_000.0, "1k"),
        (10_000.0, "10k"),
        (20_000.0, "20k Hz"),
    ] {
        let x = eq_x(frequency, plot);
        painter.line_segment(
            [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.0, axis_color),
        );
        painter.text(
            egui::pos2(x, plot.bottom() + 2.0),
            egui::Align2::CENTER_TOP,
            label,
            egui::FontId::proportional(9.0),
            text_color,
        );
    }
    let band_point = |band: AstroEqBand| {
        egui::pos2(
            eq_x(f32::from(band.frequency), plot),
            eq_gain_y(f32::from(band.gain_steps) / 20.0, plot, span),
        )
    };
    let points = bands.map(band_point);
    let closest = |pointer: egui::Pos2, selected: usize| {
        if points[selected].distance_sq(pointer) <= 25.0 {
            return Some(selected);
        }
        points
            .iter()
            .enumerate()
            .filter(|(_, point)| point.distance_sq(pointer) <= 12.0_f32.powi(2))
            .min_by(|(_, a), (_, b)| a.distance_sq(pointer).total_cmp(&b.distance_sq(pointer)))
            .map(|(index, _)| index)
    };
    if response.drag_started() {
        state.drag = ui
            .input(|input| input.pointer.press_origin())
            .and_then(|origin| {
                let index = closest(origin, state.selected_band)?;
                Some(EqDrag {
                    index,
                    origin,
                    band: bands[index],
                    span,
                })
            });
        if let Some(drag) = state.drag {
            state.selected_band = drag.index;
        }
    } else if response.clicked()
        && let Some(index) = response
            .interact_pointer_pos()
            .and_then(|pointer| closest(pointer, state.selected_band))
    {
        state.selected_band = index;
    }
    if (response.dragged() || response.drag_stopped())
        && let (Some(drag), Some(pointer)) = (state.drag, response.interact_pointer_pos())
    {
        let delta = pointer - drag.origin;
        let origin = band_point(drag.band);
        let mut band = bands[drag.index];
        if !ui.input(|input| input.modifiers.shift) {
            band.frequency = if delta.x == 0.0 {
                drag.band.frequency
            } else {
                eq_frequency_at(origin.x + delta.x, plot)
            };
        }
        band.gain_steps = if delta.y == 0.0 {
            drag.band.gain_steps
        } else {
            eq_gain_at(origin.y + delta.y, plot, span)
        };
        if bands[drag.index] != band {
            bands[drag.index] = band;
            estimate = astro_eq_response::estimate(bands);
        }
    }
    if !enabled || response.drag_stopped() {
        state.drag = None;
    }
    let clipped = painter.with_clip_rect(plot);
    for (curve, color, width) in [
        (active_estimate, active_color, 1.3),
        (estimate, curve_color, 2.0),
    ] {
        if let Some(curve) = curve {
            let line = curve
                .into_iter()
                .map(|(frequency, db)| egui::pos2(eq_x(frequency, plot), eq_gain_y(db, plot, span)))
                .collect();
            clipped.add(egui::Shape::line(line, egui::Stroke::new(width, color)));
        }
    }
    if let Some(curve) = comparison_estimate {
        let line: Vec<_> = curve
            .into_iter()
            .map(|(frequency, db)| egui::pos2(eq_x(frequency, plot), eq_gain_y(db, plot, span)))
            .collect();
        clipped.extend(egui::Shape::dashed_line(
            &line,
            egui::Stroke::new(1.7, comparison_color),
            6.0,
            3.5,
        ));
    }
    let zero = eq_gain_y(0.0, plot, span);
    for (index, band) in bands.iter().enumerate() {
        let point = band_point(*band);
        let color = if index == state.selected_band {
            curve_color
        } else {
            ui.visuals().text_color()
        };
        painter.line_segment(
            [egui::pos2(point.x, zero), point],
            egui::Stroke::new(1.2, color),
        );
        painter.circle_filled(
            point,
            if index == state.selected_band {
                5.0
            } else {
                3.5
            },
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparing_a_base_or_local_curve_leaves_the_draft_until_it_is_loaded() {
        let current = [AstroEqBand {
            frequency: 1000,
            gain_steps: 0,
            q_steps: 32,
        }; 10];
        let mut previous = current;
        previous[0].gain_steps = -40;
        let mut candidate = current;
        candidate[0].gain_steps = 60;
        for local in [false, true] {
            let context = egui::Context::default();
            context.style_mut_of(context.theme(), |style| style.animation_time = 0.0);
            let library = EqPresetLibrary::with_test_headphone_preset(EqPreset {
                name: "Quiet work".into(),
                bands: candidate,
            });
            let mut draft = EqDraft {
                saved_slot: (!local).then_some(0),
                presets: PresetPicker {
                    library: Some(Ok(library)),
                    selected: Some("Quiet work".into()),
                    ..Default::default()
                },
                change: Some(Draft {
                    expected: current,
                    value: previous,
                }),
                ..Default::default()
            };
            let slots = [(!local).then_some(candidate), None, None, None];
            let mut render = |pos: Option<egui::Pos2>| {
                let events = pos.map_or_else(Vec::new, |pos| {
                    let button = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    };
                    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
                });
                let mut output = context.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(720.0, 650.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        equalizer(
                            ui,
                            Language::Spanish,
                            current,
                            &slots,
                            &mut draft,
                            true,
                            EqTarget::Headphones,
                        )
                    },
                );
                output.textures_delta.clear();
                (output, draft.change.map(|proposal| proposal.value))
            };
            let locate = |output: &egui::FullOutput, label| {
                output.shapes.iter().find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
            };
            let (initial, _) = render(None);
            if local {
                let presets = locate(&initial, "Ajustes guardados en este PC").unwrap();
                render(Some(presets));
            }
            let (picker, _) = render(None);
            let compare = locate(&picker, "Comparar").unwrap();
            let (compared, staged) = render(Some(compare));
            let legend = if local {
                "Comparación · Quiet work"
            } else {
                "Comparación · Ranura 1"
            };
            assert!(locate(&compared, legend).is_some());
            assert_eq!(staged, Some(previous));
            let hide = locate(&compared, "Ocultar comparación").unwrap();
            let (hidden, staged) = render(Some(hide));
            assert!(locate(&hidden, legend).is_none());
            assert_eq!(staged, Some(previous));
            let load = locate(&hidden, "Cargar en el borrador").unwrap();
            let (_, staged) = render(Some(load));
            assert_eq!(staged, Some(previous));
            let (confirmation, _) = render(None);
            let keep = locate(&confirmation, "Conservar el borrador actual").unwrap();
            assert_eq!(render(Some(keep)).1, Some(previous));

            let (ready, _) = render(None);
            let load = locate(&ready, "Cargar en el borrador").unwrap();
            let (_, staged) = render(Some(load));
            assert_eq!(staged, Some(previous));
            let (confirmation, _) = render(None);
            let replace = locate(&confirmation, "Sustituir borrador").unwrap();
            assert_eq!(render(Some(replace)).1, Some(candidate));
        }
    }

    #[test]
    fn equalizer_conflict_review_restarts_after_a_new_read_and_never_applies_by_itself() {
        let original = [AstroEqBand {
            frequency: 1000,
            gain_steps: 0,
            q_steps: 32,
        }; 10];
        let mut proposed = original;
        proposed[0].gain_steps = 20;
        proposed[1].gain_steps = 40;
        let mut saved = original;
        saved[0].frequency = 800;
        saved[2].gain_steps = -20;
        let mut values = AstroSettings {
            headphone_eq: Some(saved),
            microphone_eq: Some(original),
            ..Default::default()
        };
        let mut editor = AstroDrafts {
            selected_eq_target: Some(EqTarget::Headphones),
            ..Default::default()
        };
        editor.headphone_eq.change = Some(Draft {
            expected: original,
            value: proposed,
        });
        editor.microphone_eq.change = Some(Draft {
            expected: original,
            value: proposed,
        });
        let context = egui::Context::default();
        let render = |editor: &mut AstroDrafts, values: &AstroSettings, events| {
            let mut edit = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 550.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| edit = editor.eq_actions(ui, Language::Spanish, values, true, false),
            );
            output.textures_delta.clear();
            (output.shapes, edit)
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
                .unwrap_or_else(|| panic!("Missing {label}"));
            let press = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        let (footer, _) = render(&mut editor, &values, vec![]);
        let open = click(&footer, "Revisar cambios de la curva…");
        assert!(render(&mut editor, &values, open).1.is_none());
        let (review, _) = render(&mut editor, &values, vec![]);
        let keep = click(&review, "Conservar el borrador");
        assert!(render(&mut editor, &values, keep).1.is_none());
        saved[0].frequency = 750;
        values.headphone_eq = Some(saved);
        let (changed, _) = render(&mut editor, &values, vec![]);
        let update = click(&changed, "Actualizar borrador");
        assert!(render(&mut editor, &values, update).1.is_none());
        assert_eq!(editor.headphone_eq.change.unwrap().expected, original);

        let (review, _) = render(&mut editor, &values, vec![]);
        let keep = click(&review, "Usar valor del dispositivo");
        assert!(render(&mut editor, &values, keep).1.is_none());
        let (ready, _) = render(&mut editor, &values, vec![]);
        let update = click(&ready, "Actualizar borrador");
        assert!(render(&mut editor, &values, update).1.is_none());
        let draft = editor.headphone_eq.change.unwrap();
        assert_eq!(draft.expected, saved);
        assert_eq!(draft.value[0], saved[0]);
        assert_eq!(draft.value[1], proposed[1]);
        assert_eq!(draft.value[2], saved[2]);
        assert_eq!(editor.microphone_eq.change.unwrap().expected, original);

        let (resumed, _) = render(&mut editor, &values, vec![]);
        let (_, edit) = render(&mut editor, &values, click(&resumed, "Aplicar"));
        assert_eq!(
            edit,
            Some(AstroEdit::HeadphoneEq {
                expected: saved,
                value: draft.value
            })
        );
    }
    use corsair_hid::audio::{DefaultRole, Endpoint, EndpointEdit, EndpointLevel};

    #[test]
    fn eq_plot_uses_log_frequency_and_maps_gain_endpoints() {
        let rect = egui::Rect::from_min_max(egui::pos2(10.0, 5.0), egui::pos2(410.0, 105.0));
        assert!((eq_x(20.0, rect) - rect.left()).abs() < 0.01);
        assert!((eq_x(20_000.0, rect) - rect.right()).abs() < 0.01);
        let first_decade = eq_x(200.0, rect) - eq_x(20.0, rect);
        let second_decade = eq_x(2_000.0, rect) - eq_x(200.0, rect);
        assert!((first_decade - second_decade).abs() < 0.01);
        for frequency in [20, 40, 100, 1_000, 10_000, 20_000] {
            assert_eq!(
                eq_frequency_at(eq_x(f32::from(frequency), rect), rect),
                frequency
            );
        }
        for span in [6.0, 12.0, 60.0] {
            assert_eq!(eq_gain_at(eq_gain_y(-6.0, rect, span), rect, span), -120);
            assert_eq!(eq_gain_at(eq_gain_y(0.0, rect, span), rect, span), 0);
            assert_eq!(eq_gain_at(eq_gain_y(6.0, rect, span), rect, span), 120);
        }
    }

    #[test]
    fn eq_plot_only_edits_the_dragged_band_when_the_gesture_starts_on_a_point() {
        let context = egui::Context::default();
        let mut bands = std::array::from_fn(|index| AstroEqBand {
            frequency: 40 << index.min(8),
            gain_steps: 0,
            q_steps: 32,
        });
        let current = bands;
        let mut plot = EqPlot::default();
        let mut render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    band_gain_plot(
                        ui,
                        Language::English,
                        &mut bands,
                        (&current, equalizer_reference_label(Language::English, true)),
                        &mut plot,
                        true,
                        None,
                    )
                },
            );
            output.textures_delta.clear();
            (output, bands[0])
        };
        let selected = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Circle(circle) if circle.radius == 5.0 => Some(circle.center),
                    _ => None,
                })
                .expect("Missing selected band marker")
        };
        let point = selected(&render(Vec::new()).0);
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (origin, should_change) in [(point + egui::vec2(0.0, 27.0), false), (point, true)] {
            let end = origin - egui::vec2(0.0, 29.0);
            render(vec![egui::Event::PointerMoved(origin), event(origin, true)]);
            render(vec![egui::Event::PointerMoved(end)]);
            let (_, band) = render(vec![event(end, false)]);
            assert_eq!(band.gain_steps > 0, should_change);
            assert_eq!(band.frequency, current[0].frequency);
        }
        let (output, before) = render(Vec::new());
        let point = selected(&output);
        let end = point + egui::vec2(80.0, 0.0);
        render(vec![egui::Event::PointerMoved(point), event(point, true)]);
        render(vec![egui::Event::PointerMoved(end)]);
        let (_, band) = render(vec![event(end, false)]);
        assert!(band.frequency > before.frequency);
        assert_eq!(band.gain_steps, before.gain_steps);
        assert!(bands[0].gain_steps > 0);
        assert!(bands[1..].iter().all(|band| band.gain_steps == 0));
    }

    #[test]
    fn eq_footer_recovers_offline_and_applies_only_the_displayed_equalizer_draft() {
        let current = [AstroEqBand {
            frequency: 1_000,
            q_steps: 32,
            gain_steps: 0,
        }; 10];
        let mut microphone = current;
        microphone[0].frequency = 800;
        microphone[1].q_steps = 64;
        let mut headphones = current;
        headphones[0].gain_steps = -20;
        let values = AstroSettings {
            headphone_eq: Some(current),
            microphone_eq: Some(current),
            ..Default::default()
        };
        let mut drafts = AstroDrafts {
            selected_eq_target: Some(EqTarget::Microphone),
            ..Default::default()
        };
        drafts.headphone_eq.change = Some(Draft {
            expected: current,
            value: headphones,
        });
        drafts.microphone_eq.change = Some(Draft {
            expected: current,
            value: microphone,
        });
        let offline = AstroSettings::default();
        assert!(drafts.eq_pending(&offline));
        let context = egui::Context::default();
        let mut render = |reading: &AstroSettings, saving, events| {
            let mut edit = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    edit = drafts.eq_actions(ui, Language::Spanish, reading, true, saving);
                    if reading.microphone_eq.is_none() {
                        equalizer_section(ui, Language::Spanish, reading, &mut drafts, false);
                    }
                },
            );
            output.textures_delta.clear();
            (output, edit)
        };
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), event(true), event(false)]
        };
        let (output, edit) = render(&offline, false, Vec::new());
        assert!(edit.is_none());
        assert!(output.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == "Lectura original")
        }));
        let (_, edit) = render(&offline, false, click(&output, "Aplicar"));
        assert!(edit.is_none());
        let (output, _) = render(&offline, true, Vec::new());
        assert!(
            render(&offline, true, click(&output, "Descartar"))
                .1
                .is_none()
        );
        let (output, _) = render(&offline, false, Vec::new());
        let (_, edit) = render(&offline, false, click(&output, "Revisar bandas…"));
        assert!(edit.is_none());
        let (review, _) = render(&offline, false, Vec::new());
        for label in [
            "Cambios en micrófono",
            "800 Hz · 0,00 dB · Q 1,00",
            "1000 Hz · 0,00 dB · Q 2,00",
        ] {
            assert!(review.shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
            }));
        }
        let (_, edit) = render(&offline, false, click(&review, "Restaurar banda"));
        assert!(edit.is_none());
        let (review, _) = render(&offline, false, Vec::new());
        assert!(!review.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == "800 Hz · 0,00 dB · Q 1,00")
        }));
        let (_, edit) = render(&offline, false, click(&review, "Volver a editar"));
        assert!(edit.is_none());
        let (editor, _) = render(&values, false, Vec::new());
        let (_, edit) = render(&values, false, click(&editor, "Aplicar"));
        microphone[0] = current[0];
        assert_eq!(
            edit,
            Some(AstroEdit::MicrophoneEq {
                expected: current,
                value: microphone
            })
        );
        assert_eq!(drafts.headphone_eq.change.unwrap().value, headphones);
    }

    #[test]
    fn copying_a_base_curve_offline_keeps_the_active_eq_draft() {
        let current = [AstroEqBand {
            frequency: 1_000,
            q_steps: 32,
            gain_steps: 0,
        }; 10];
        let mut stored = current;
        stored[0].frequency = 160;
        stored[1].q_steps = 55;
        stored[2].gain_steps = -20;
        let mut edited = current;
        edited[3].gain_steps = 40;
        let values = AstroSettings {
            microphone_eq_slots: [Some(stored), None, None, None],
            ..Default::default()
        };
        let offline = AstroSettings::default();
        let label_position = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
        };
        let click = |output: &egui::FullOutput, label| {
            let pos = label_position(output, label).unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        for lang in Language::ALL {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("a50-eq-presets.json");
            let mut drafts = AstroDrafts {
                selected_eq_target: Some(EqTarget::Microphone),
                ..Default::default()
            };
            drafts.microphone_eq.saved_slot = Some(0);
            drafts.microphone_eq.change = Some(Draft {
                expected: current,
                value: edited,
            });
            drafts.microphone_eq.presets.library =
                Some(Ok(EqPresetLibrary::load_at(path.clone()).unwrap()));
            let context = egui::Context::default();
            context.style_mut_of(context.theme(), |style| style.animation_time = 0.0);
            let mut render = |reading: &AstroSettings, events| {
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
                        assert!(
                            show(
                                ui,
                                lang,
                                reading,
                                &mut drafts,
                                false,
                                AstroSection::Equalizer,
                                &mut None,
                            )
                            .is_none()
                        );
                    },
                );
                output.textures_delta.clear();
                output
            };
            let initial = render(&values, Vec::new());
            render(
                &values,
                click(&initial, lang.text("Copy to this PC…", "Copiar a este PC…")),
            );
            let pending = render(&offline, Vec::new());
            assert!(
                label_position(
                    &pending,
                    lang.text("Copy of base slot 1", "Copia de la ranura de la base 1"),
                )
                .is_some()
            );
            assert!(!path.exists());
            render(
                &offline,
                click(
                    &pending,
                    lang.text("Save copy on this PC", "Guardar copia en este PC"),
                ),
            );
            let confirmed = render(&offline, Vec::new());
            assert!(
                label_position(
                    &confirmed,
                    lang.text(
                        "Preset library updated.",
                        "Biblioteca de ajustes actualizada."
                    ),
                )
                .is_some()
            );
            let saved = EqPresetLibrary::load_at(path).unwrap();
            assert_eq!(
                saved.presets(EqTarget::Microphone),
                &[EqPreset {
                    name: lang.text("Base slot 1", "Ranura de la base 1").to_owned(),
                    bands: stored,
                }]
            );
            assert!(saved.presets(EqTarget::Headphones).is_empty());
            assert!(drafts.microphone_eq.presets.base_copy.is_none());
            let draft = drafts.microphone_eq.change.unwrap();
            assert_eq!(draft.expected, current);
            assert_eq!(draft.value, edited);
        }
    }

    #[test]
    fn eq_flattens_gains_and_restores_one_band_in_the_displayed_draft() {
        let current = std::array::from_fn(|index| AstroEqBand {
            frequency: (index as u16 + 1) * 100,
            gain_steps: 40,
            q_steps: 32,
        });
        let mut headphone = current;
        headphone[0].frequency = 160;
        headphone[1].q_steps = 64;
        let mut microphone = current;
        microphone[0].gain_steps = -40;
        let values = AstroSettings {
            headphone_eq: Some(current),
            microphone_eq: Some(current),
            ..Default::default()
        };
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        for lang in Language::ALL {
            let mut drafts = AstroDrafts {
                selected_eq_target: Some(EqTarget::Headphones),
                ..Default::default()
            };
            drafts.headphone_eq.change = Some(Draft {
                expected: current,
                value: headphone,
            });
            drafts.microphone_eq.change = Some(Draft {
                expected: current,
                value: microphone,
            });
            let ctx = egui::Context::default();
            let mut render = |events| {
                let mut edit = None;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(540.0, 440.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        edit = drafts.eq_actions(ui, lang, &values, true, false);
                        equalizer_section(ui, lang, &values, &mut drafts, true);
                    },
                );
                output.textures_delta.clear();
                assert_eq!(drafts.microphone_eq.change.unwrap().value, microphone);
                (output, drafts.headphone_eq.change.unwrap().value, edit)
            };

            let (initial, _, _) = render(Vec::new());
            let (_, flat, edit) = render(click(
                &initial,
                lang.text("Set all gains to 0 dB", "Poner todas las ganancias a 0 dB"),
            ));
            assert!(edit.is_none());
            assert_eq!(
                flat,
                headphone.map(|mut band| {
                    band.gain_steps = 0;
                    band
                })
            );
            let (pending, _, _) = render(Vec::new());
            let (restored, actual, edit) = render(click(
                &pending,
                lang.text("Restore band", "Restaurar banda"),
            ));
            assert!(edit.is_none());
            let mut expected = flat;
            expected[0] = current[0];
            assert_eq!(actual, expected);
            let (_, _, edit) = render(click(&restored, lang.text("Apply", "Aplicar")));
            assert_eq!(
                edit,
                Some(AstroEdit::HeadphoneEq {
                    expected: current,
                    value: expected
                })
            );
        }
    }

    #[test]
    fn stream_draft_tracks_device_changes_outside_edited_fields() {
        let current = [AstroStreamChannel {
            level: 16,
            muted: false,
        }; 5];
        let mut value = current;
        value[1].level = 24;
        let mut draft = Some(Draft {
            expected: current,
            value,
        });

        let mut refreshed = current;
        refreshed[1].muted = true;
        refreshed[2].level = 12;
        reconcile_stream_draft(&mut draft, refreshed);
        let pending = draft.unwrap();
        assert_eq!(pending.expected, refreshed);
        assert_eq!(pending.value[1].level, 24);
        assert!(pending.value[1].muted);
        assert_eq!(pending.value[2], refreshed[2]);

        refreshed[1].level = 20;
        reconcile_stream_draft(&mut draft, refreshed);
        let pending = draft.unwrap();
        assert_ne!(pending.expected, refreshed);
        assert_eq!(pending.expected[1].level, 16);
        assert_eq!(pending.value[1].level, 24);

        refreshed[1].level = 24;
        reconcile_stream_draft(&mut draft, refreshed);
        assert!(draft.is_none());
    }

    #[test]
    fn stream_conflict_review_preserves_other_pending_fields_until_apply() {
        let initial = [AstroStreamChannel {
            level: 16,
            muted: false,
        }; 5];
        let mut current = initial;
        current[1].level = 20;
        current[2].level = 12;
        for keep in [false, true] {
            let mut draft = initial;
            draft[1] = AstroStreamChannel {
                level: 24,
                muted: true,
            };
            draft[4].level = 8;
            let mut drafts = AstroDrafts {
                stream: Some(Draft {
                    expected: initial,
                    value: draft,
                }),
                ..Default::default()
            };
            let context = egui::Context::default();
            let lang = Language::Spanish;
            let size = egui::vec2(720.0, 475.0);
            let mut render = |pos: Option<egui::Pos2>| {
                let events = pos.map_or_else(Vec::new, |pos| {
                    let button = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    };
                    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
                });
                let mut action = None;
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        stream(ui, lang, current, &mut drafts.stream, true);
                        action = drafts.stream_actions(ui, lang, Some(current), true, false);
                    },
                );
                output.textures_delta.clear();
                (output, action, drafts.stream)
            };
            let locate = |output: &egui::FullOutput, label| {
                output
                    .shapes
                    .iter()
                    .find_map(|clip| match &clip.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.pos + text.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .expect(label)
            };
            let (blocked, _, _) = render(None);
            assert!(render(Some(locate(&blocked, "Aplicar mezcla"))).1.is_none());
            let (blocked, _, _) = render(None);
            let (_, action, pending) = render(Some(locate(&blocked, "Restaurar")));
            assert!(action.is_none());
            assert_eq!(pending.unwrap().value[4], current[4]);
            assert_eq!(pending.unwrap().expected[1], initial[1]);
            let button = if keep {
                "Conservar nivel del borrador"
            } else {
                "Usar nivel del dispositivo"
            };
            let (review, _, _) = render(None);
            let (_, action, pending) = render(Some(locate(&review, button)));
            assert!(action.is_none());
            let mut proposed = current;
            if keep {
                proposed[1].level = 24;
            }
            proposed[1].muted = true;
            assert_eq!(pending.unwrap().expected, current);
            assert_eq!(pending.unwrap().value, proposed);
            let (ready, _, _) = render(None);
            let (_, action, _) = render(Some(locate(&ready, "Aplicar mezcla")));
            assert_eq!(
                action,
                Some(AstroEdit::StreamMix {
                    expected: current,
                    value: proposed
                })
            );
        }
    }

    #[test]
    fn base_draft_can_be_reviewed_offline_and_reconciled_field_by_field() {
        let mut drafts = AstroDrafts {
            brightness: Some(Draft {
                expected: 50,
                value: 75,
            }),
            sleep_timeout: Some(Draft {
                expected: 15,
                value: 30,
            }),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let lang = Language::Spanish;
        let section = AstroSection::Base;
        let mut render = |values: &AstroSettings, saving, events| {
            let mut edit = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    edit = drafts.grouped_scalar_actions(ui, lang, values, true, saving, section);
                    show(ui, lang, values, &mut drafts, !saving, section, &mut None);
                },
            );
            output.textures_delta.clear();
            (output.shapes, edit, drafts.has_hardware_draft(section))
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
                .unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let apply = "Aplicar a la base";
        let review = "Revisar cambios…";
        let close_review = "Volver a editar";
        let mut values = AstroSettings::default();
        let (offline, _, _) = render(&values, false, vec![]);
        assert!(render(&values, false, click(&offline, apply)).1.is_none());
        let (saving, _, _) = render(&values, true, vec![]);
        assert!(render(&values, true, click(&saving, "Descartar cambios")).2);
        let (offline, _, _) = render(&values, false, vec![]);
        render(&values, false, click(&offline, review));
        let (offline_review, _, _) = render(&values, false, vec![]);
        for label in ["Valor original", "50%", "75%", "15 min", "30 min"] {
            assert!(
                offline_review.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                }),
                "Missing {label}"
            );
        }

        values.brightness = Some(60);
        let (partial, _, _) = render(&values, false, vec![]);
        assert!(
            render(
                &values,
                false,
                click(&partial, "Conservar el valor del borrador")
            )
            .1
            .is_none()
        );
        let (partial, _, _) = render(&values, false, vec![]);
        render(&values, false, click(&partial, close_review));
        let (partial, _, _) = render(&values, false, vec![]);
        assert!(render(&values, false, click(&partial, apply)).1.is_none());
        values.sleep_timeout = Some(15);
        let (ready, _, _) = render(&values, false, vec![]);
        assert_eq!(
            render(&values, false, click(&ready, apply)).1,
            Some(AstroEdit::Base {
                brightness: Some((60, 75)),
                sleep: Some((15, 30)),
                alerts: None,
            }),
        );
        values.sleep_timeout = None;
        let (partial, _, _) = render(&values, false, vec![]);
        render(&values, false, click(&partial, review));
        let (partial, _, _) = render(&values, false, vec![]);
        let sleep_row = partial
            .iter()
            .position(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == "30 min")
            })
            .expect("Missing sleep draft value");
        assert!(render(&values, false, click(&partial[sleep_row..], "Restaurar")).2);
        let (partial, _, _) = render(&values, false, vec![]);
        render(&values, false, click(&partial, close_review));
        let (ready, _, _) = render(&values, false, vec![]);
        assert_eq!(
            render(&values, false, click(&ready, apply)).1,
            Some(AstroEdit::Base {
                brightness: Some((60, 75)),
                sleep: None,
                alerts: None,
            }),
        );
        let (ready, _, _) = render(&values, false, vec![]);
        assert!(!render(&values, false, click(&ready, "Descartar cambios")).2);
        let (empty, edit, _) = render(&values, false, vec![]);
        assert!(edit.is_none());
        assert!(!empty.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == apply)
        }));
    }

    #[test]
    fn headset_volume_draft_survives_lost_and_changed_readings() {
        let mut drafts = AstroDrafts {
            volume: Some(Draft {
                expected: 12,
                value: 15,
            }),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let lang = Language::Spanish;
        let mut render = |reading, saving, events| {
            let mut edit = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| edit = drafts.volume_actions(ui, lang, reading, true, saving),
            );
            output.textures_delta.clear();
            (output.shapes, edit, drafts.volume)
        };
        let position = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let click = |shapes: &[egui::epaint::ClippedShape], label| {
            let pos = position(shapes, label);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let apply = "Aplicar volumen al auricular";
        let (offline, _, _) = render(None, false, vec![]);
        position(&offline, "Valor original 12/21");
        position(&offline, "Borrador 15/21");
        assert!(render(None, false, click(&offline, apply)).1.is_none());

        let (changed, _, _) = render(Some(10), false, vec![]);
        assert!(render(Some(10), false, click(&changed, apply)).1.is_none());
        let (changed, _, _) = render(Some(10), false, vec![]);
        let (_, edit, pending) = render(Some(10), false, click(&changed, "Conservar borrador"));
        assert!(edit.is_none());
        assert_eq!(
            pending.map(|draft| (draft.expected, draft.value)),
            Some((10, 15))
        );

        let (ready, _, _) = render(Some(10), false, vec![]);
        assert_eq!(
            render(Some(10), false, click(&ready, apply)).1,
            Some(AstroEdit::Volume {
                expected: 10,
                value: 15
            }),
        );
        let (applying, _, _) = render(Some(10), true, vec![]);
        assert!(
            render(Some(10), true, click(&applying, "Descartar"))
                .2
                .is_some()
        );
        assert!(render(Some(15), false, vec![]).2.is_none());
    }

    #[test]
    fn stream_draft_stays_reviewable_without_a_reading_and_reconciles_on_return() {
        let current = [AstroStreamChannel {
            level: 16,
            muted: false,
        }; 5];
        let mut proposed = current;
        proposed[2].level = 20;
        proposed[4].muted = true;
        for language in Language::ALL {
            let mut drafts = AstroDrafts {
                stream: Some(Draft {
                    expected: current,
                    value: proposed,
                }),
                ..Default::default()
            };
            let context = egui::Context::default();
            let click = |shapes: &[egui::epaint::ClippedShape], label: &str| {
                let pos = shapes
                    .iter()
                    .find_map(|clip| match &clip.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.pos + text.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"));
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                vec![egui::Event::PointerMoved(pos), button(true), button(false)]
            };
            let mut render = |reading, saving, events| {
                let mut edit = None;
                let mut output = context.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        assert!(drafts.stream_pending(reading));
                        if reading.is_none() {
                            drafts.show_stream_draft_without_reading(ui, language);
                        }
                        edit = drafts.stream_actions(ui, language, reading, true, saving);
                    },
                );
                output.textures_delta.clear();
                (output.shapes, edit, drafts.stream)
            };
            let (offline, _, _) = render(None, false, vec![]);
            for label in [
                language.text("Game", "Juego"),
                language.text("Voice", "Voz"),
                language.text("Original value", "Valor original"),
                language.text("50% · Muted", "50% · Silenciado"),
                "63%",
            ] {
                assert!(offline.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                }));
            }
            let apply = language.text("Apply mix", "Aplicar mezcla");
            let discard = language.text("Discard", "Descartar");
            assert!(render(None, false, click(&offline, apply)).1.is_none());
            assert!(render(None, true, click(&offline, discard)).2.is_some());
            let review_button = language.text("Review mix…", "Revisar mezcla…");
            let (offline, _, _) = render(None, false, vec![]);
            let (_, edit, _) = render(None, false, click(&offline, review_button));
            assert!(edit.is_none());
            let (review, _, _) = render(None, false, vec![]);
            for label in [
                language.text("Review StreamPort mix", "Revisar mezcla de StreamPort"),
                language.text("Original value", "Valor original"),
                language.text("50% · Muted", "50% · Silenciado"),
            ] {
                assert!(review.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                }));
            }
            let back = language.text("Back to mixer", "Volver al mezclador");
            assert!(render(None, false, click(&review, back)).1.is_none());

            let mut reconnected = current;
            reconnected[3].level = 8;
            let (ready, _, _) = render(Some(reconnected), false, vec![]);
            let (_, edit, _) = render(Some(reconnected), false, click(&ready, apply));
            let mut value = proposed;
            value[3] = reconnected[3];
            assert_eq!(
                edit,
                Some(AstroEdit::StreamMix {
                    expected: reconnected,
                    value
                })
            );

            let (offline, _, _) = render(None, false, vec![]);
            let (_, edit, draft) = render(None, false, click(&offline, discard));
            assert!(edit.is_none() && draft.is_none());
        }
    }

    #[test]
    fn every_stream_level_round_trips_as_a_percentage() {
        for level in 0..=32 {
            let display = format!("{}%", stream_percent(level));
            assert_eq!(parse_stream_percent(&display), Some(f64::from(level)));
        }
        assert_eq!(parse_stream_percent("62,5 %"), Some(20.0));
        assert_eq!(parse_stream_percent("101%"), None);
        assert_eq!(parse_stream_percent("-1"), None);
        assert_eq!(parse_stream_percent("NaN"), None);
    }

    #[test]
    fn a50_sections_render_only_the_selected_content_without_emitting_edits() {
        let values = AstroSettings {
            volume: Some(12),
            balance: Some(6),
            sidetone: Some(4),
            brightness: Some(50),
            noise_gate: Some(1),
            sleep_timeout: Some(15),
            alert_sounds: Some(1),
            stream_mix: Some(
                [AstroStreamChannel {
                    level: 16,
                    muted: false,
                }; 5],
            ),
            headphone_eq: Some(std::array::from_fn(|index| AstroEqBand {
                frequency: 40 + index as u16 * 100,
                q_steps: 32,
                gain_steps: 0,
            })),
            microphone_eq: Some(std::array::from_fn(|index| AstroEqBand {
                frequency: 40 + index as u16 * 100,
                q_steps: 32,
                gain_steps: 0,
            })),
            ..Default::default()
        };
        for language in [Language::English, Language::Spanish] {
            let mut drafts = AstroDrafts::default();
            let cases = [
                (
                    AstroSection::Listening,
                    language.text("Headset volume", "Volumen de auriculares"),
                ),
                (
                    AstroSection::Microphone,
                    language.text("Sidetone", "Retorno del micrófono"),
                ),
                (
                    AstroSection::Equalizer,
                    language.text("Headphones", "Auriculares"),
                ),
                (
                    AstroSection::StreamPort,
                    language.text("Main output", "Salida general"),
                ),
                (
                    AstroSection::Base,
                    language.text("Automatic sleep", "Suspensión automática"),
                ),
                (
                    AstroSection::WindowsAudio,
                    language.text(
                        "Windows audio endpoints",
                        "Los dispositivos de audio de Windows",
                    ),
                ),
            ];
            for (section, expected_label) in cases {
                let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                    assert!(
                        show(ui, language, &values, &mut drafts, true, section, &mut None)
                            .is_none()
                    );
                });
                output.textures_delta.clear();
                let labels: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|clip| match &clip.shape {
                        egui::Shape::Text(text) => Some(text.galley.text()),
                        _ => None,
                    })
                    .collect();
                assert!(
                    labels.iter().any(|label| label.contains(expected_label)),
                    "Missing {expected_label} in {:?}",
                    section.name(language)
                );
                let other = match section {
                    AstroSection::Listening => {
                        Some(language.text("Sidetone", "Retorno del micrófono"))
                    }
                    AstroSection::Microphone => {
                        Some(language.text("Headset volume", "Volumen de auriculares"))
                    }
                    AstroSection::Equalizer => {
                        Some(language.text("Base brightness", "Brillo de la base"))
                    }
                    AstroSection::StreamPort => {
                        Some(language.text("Base brightness", "Brillo de la base"))
                    }
                    AstroSection::Base => Some(language.text("Output", "Salida")),
                    AstroSection::WindowsAudio => Some(language.text("Output", "Salida")),
                }
                .unwrap();
                assert!(
                    !labels.contains(&other),
                    "Unexpected {other} in {:?}",
                    section.name(language)
                );
            }
        }
    }

    #[test]
    fn equalizer_keeps_its_target_and_draft_during_a_partial_read() {
        let band = AstroEqBand {
            frequency: 1_000,
            gain_steps: 0,
            q_steps: 32,
        };
        let initial = [band; 10];
        let edited = [AstroEqBand {
            gain_steps: 20,
            ..band
        }; 10];
        let mut values = AstroSettings::default();
        let mut drafts = AstroDrafts::default();
        let context = egui::Context::default();
        let frame = |values: &AstroSettings, drafts: &mut AstroDrafts| {
            let mut output = context.run_ui(Default::default(), |ui| {
                equalizer_section(ui, Language::English, values, drafts, true);
            });
            output.textures_delta.clear();
        };

        frame(&values, &mut drafts);
        assert_eq!(drafts.selected_eq_target, None);
        values.microphone_eq = Some(initial);
        frame(&values, &mut drafts);
        assert_eq!(drafts.selected_eq_target, Some(EqTarget::Microphone));
        drafts.microphone_eq.change = Some(Draft {
            expected: initial,
            value: edited,
        });

        values.microphone_eq = None;
        values.headphone_eq = Some(initial);
        frame(&values, &mut drafts);
        assert_eq!(drafts.selected_eq_target, Some(EqTarget::Microphone));
        assert_eq!(drafts.microphone_eq.change.unwrap().value, edited);
        assert!(drafts.headphone_eq.change.is_none());
        assert!(drafts.pending_equalizers().eq([EqTarget::Microphone]));

        values.microphone_eq = Some(initial);
        frame(&values, &mut drafts);
        assert_eq!(drafts.microphone_eq.change.unwrap().value, edited);
    }

    #[test]
    fn headset_search_anchor_is_consumed_only_by_its_control() {
        let context = egui::Context::default();
        let target = SettingsAnchor::AstroScalar(Scalar::NoiseGate);
        for language in Language::ALL {
            let mut drafts = AstroDrafts::default();
            let mut anchor = Some(target);
            let mut render = |section, values: &AstroSettings| {
                let mut output = context.run_ui(Default::default(), |ui| {
                    show(
                        ui,
                        language,
                        values,
                        &mut drafts,
                        true,
                        section,
                        &mut anchor,
                    );
                });
                output.textures_delta.clear();
                (output.shapes, anchor)
            };
            let (_, pending) = render(
                AstroSection::Base,
                &AstroSettings {
                    brightness: Some(50),
                    sleep_timeout: Some(15),
                    ..Default::default()
                },
            );
            assert!(pending == Some(target));
            let (shapes, pending) = render(
                AstroSection::Microphone,
                &AstroSettings {
                    sidetone: Some(3),
                    noise_gate: Some(1),
                    ..Default::default()
                },
            );
            assert!(pending.is_none());
            assert!(shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == Scalar::NoiseGate.label(language))
            }));
        }
    }

    #[test]
    fn windows_audio_separates_playback_from_recording_in_both_languages() {
        let endpoint = |name: &str, capture, microphone, default_roles| Endpoint {
            id: name.to_owned(),
            name: name.to_owned(),
            capture,
            microphone,
            format: None,
            volume_percent: Some(50),
            level: Some(EndpointLevel {
                scalar_bits: 0.5_f32.to_bits(),
                step: 50,
                step_count: 101,
            }),
            muted: Some(false),
            default_roles,
        };
        let endpoints = [
            endpoint("A50 Game", false, false, vec![DefaultRole::Multimedia]),
            endpoint("A50 Voice", false, false, vec![DefaultRole::Communications]),
            endpoint("A50 Mic", true, true, vec![DefaultRole::Communications]),
            endpoint("A50 Stream Out", true, false, vec![]),
        ];
        for language in [Language::English, Language::Spanish] {
            let mut drafts = WindowsAudioDrafts::default();
            let mut anchor = Some(SettingsAnchor::WindowsRecording);
            let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                assert!(
                    drafts
                        .show(ui, language, &endpoints, true, &mut anchor)
                        .is_none()
                );
            });
            assert!(anchor.is_none());
            output.textures_delta.clear();
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            for label in [
                language.text("Playback", "Reproducción"),
                language.text("Recording", "Grabación"),
                language.text("Default audio", "Audio predeterminado"),
                language.text("Default communications", "Comunicaciones predeterminadas"),
                "A50 Game",
                "A50 Voice",
                "A50 Mic",
                "A50 Stream Out",
            ] {
                assert!(labels.contains(&label), "Missing {label}");
            }

            let values = AstroSettings {
                volume: Some(12),
                balance: Some(6),
                boom_raised: Some(true),
                windows_endpoints: endpoints.to_vec(),
                ..Default::default()
            };
            let mut drafts = AstroDrafts::default();
            let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                assert!(
                    show(
                        ui,
                        language,
                        &values,
                        &mut drafts,
                        true,
                        AstroSection::Listening,
                        &mut None,
                    )
                    .is_none()
                );
            });
            output.textures_delta.clear();
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            for label in [
                language.text(
                    "Headset game and voice balance",
                    "Balance de juego y voz del auricular",
                ),
                language.text("Windows playback", "Reproducción de Windows"),
                "A50 Game",
                "A50 Voice",
            ] {
                assert!(labels.contains(&label), "Missing {label}");
            }
            assert!(!labels.contains(&"A50 Mic"));

            let context = egui::Context::default();
            let mut microphone = None;
            let mut render_mic = |events| {
                let mut output = context.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        microphone = show(
                            ui,
                            language,
                            &values,
                            &mut drafts,
                            true,
                            AstroSection::Microphone,
                            &mut None,
                        )
                    },
                );
                output.textures_delta.clear();
                (output.shapes, microphone.take())
            };
            let (shapes, edit) = render_mic(Vec::new());
            assert!(edit.is_none());
            let find = |label| {
                shapes.iter().find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
            };
            for label in [
                language.text("Windows recording", "Grabación de Windows"),
                language.text("Input level", "Nivel de entrada"),
                language.text(
                    "Raised · muted on headset",
                    "Levantado · silencio en el auricular",
                ),
                "A50 Mic",
            ] {
                assert!(find(label).is_some(), "Missing {label}");
            }
            assert!(find("A50 Game").is_none());
            assert!(find("A50 Voice").is_none());
            assert!(find("A50 Stream Out").is_none());
            let pos = find(language.text("Mute in Windows", "Silenciar en Windows")).unwrap();
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let (pending, edit) = render_mic(vec![
                egui::Event::PointerMoved(pos),
                press(true),
                press(false),
            ]);
            assert!(edit.is_none());
            let pos = pending
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text)
                        if text.galley.text() == language.text("Apply", "Aplicar") =>
                    {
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
            let (_, edit) = render_mic(vec![
                egui::Event::PointerMoved(pos),
                press(true),
                press(false),
            ]);
            assert_eq!(
                edit,
                Some(AstroEdit::WindowsEndpoint {
                    id: "A50 Mic".into(),
                    capture: true,
                    change: EndpointEdit::Mute {
                        expected: false,
                        level: endpoints[2].level.unwrap(),
                        value: true,
                    },
                })
            );
        }
    }
}

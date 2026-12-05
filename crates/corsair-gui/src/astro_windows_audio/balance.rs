use super::ChannelDraft;
use crate::language::Language;
use corsair_hid::audio::{Endpoint, EndpointLevel};
use eframe::egui;
use std::collections::BTreeMap;

pub(super) fn show(
    ui: &mut egui::Ui,
    lang: Language,
    endpoints: &[&Endpoint],
    drafts: &mut BTreeMap<String, ChannelDraft>,
    editable: bool,
) -> Option<egui::Response> {
    let pair = playback_pair(endpoints)?;
    let confirmed = pair.map(|output| output.level.percent());
    let mut levels = pair.map(|output| {
        drafts
            .get(&output.endpoint.id)
            .and_then(|draft| draft.volume)
            .map_or_else(|| output.level.percent(), |(_, percent)| percent)
    });
    let stale = pair.iter().any(|output| {
        drafts
            .get(&output.endpoint.id)
            .is_some_and(|draft| draft.stale(output.level, output.muted))
    });
    let peak = levels[0].max(levels[1]);
    let limit = i16::from(peak);
    let mut balance = i16::from(levels[1]) - i16::from(levels[0]);
    let editable = editable && !stale && peak > 0;
    let heading = ui.push_id("a50-windows-playback-balance", |ui| {
        let heading = ui.strong(lang.text(
            "Windows game and voice balance",
            "Balance de juego y voz de Windows",
        ));
        let changed = ui
            .horizontal_wrapped(|ui| {
                ui.label(lang.text("Game", "Juego"));
                let moved = ui
                    .add_enabled(
                        editable,
                        egui::Slider::new(&mut balance, -limit..=limit).show_value(false),
                    )
                    .labelled_by(heading.id)
                    .on_hover_text(lang.text(
                        "The higher playback level sets the maximum for both outputs.",
                        "El nivel de reproducción más alto marca el máximo de ambas salidas.",
                    ))
                    .changed();
                ui.label(lang.text("Voice", "Voz"));
                let centered = ui
                    .add_enabled(
                        editable && balance != 0,
                        egui::Button::new(lang.text("Center", "Centrar")),
                    )
                    .clicked();
                if centered {
                    balance = 0;
                }
                moved || centered
            })
            .inner;
        if changed {
            levels = balanced_levels(peak, balance);
            for (output, percent) in pair.into_iter().zip(levels) {
                let draft = drafts
                    .entry(output.endpoint.id.clone())
                    .or_insert_with(|| ChannelDraft::new(output.endpoint));
                draft.stage_volume(output.level, percent);
                if draft.is_empty() {
                    drafts.remove(&output.endpoint.id);
                }
            }
            ui.ctx().request_repaint();
        }
        let [game, voice] = levels;
        ui.weak(format!(
            "{} {game}% · {} {voice}%",
            lang.text("Game", "Juego"),
            lang.text("Voice", "Voz"),
        ));
        if levels != confirmed {
            let [game, voice] = confirmed;
            ui.weak(format!(
                "{} · {} {game}% · {} {voice}%",
                lang.text("Current Windows levels", "Niveles actuales de Windows"),
                lang.text("Game", "Juego"),
                lang.text("Voice", "Voz"),
            ));
        }
        if stale {
            ui.weak(lang.text(
                "Review the changed channel before adjusting the balance.",
                "Revisa el canal que cambió antes de ajustar el balance.",
            ));
        } else if peak == 0 {
            ui.weak(lang.text(
                "Raise a playback level to adjust the balance.",
                "Sube un nivel de reproducción para ajustar el balance.",
            ));
        }
        ui.separator();
        heading
    });
    Some(heading.inner)
}

#[derive(Clone, Copy)]
struct PlaybackOutput<'a> {
    endpoint: &'a Endpoint,
    level: EndpointLevel,
    muted: bool,
}

fn playback_pair<'a>(endpoints: &[&'a Endpoint]) -> Option<[PlaybackOutput<'a>; 2]> {
    let output = |role: &str| {
        let mut matches = endpoints.iter().copied().filter(|endpoint| {
            if endpoint.capture {
                return false;
            }
            let words: Vec<_> = endpoint
                .name
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect();
            words.windows(2).any(|words| {
                words[0].eq_ignore_ascii_case("a50") && words[1].eq_ignore_ascii_case(role)
            })
        });
        let endpoint = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(PlaybackOutput {
            endpoint,
            level: endpoint.level?,
            muted: endpoint.muted?,
        })
    };
    let [game, voice] = [output("game")?, output("voice")?];
    (game.endpoint.id != voice.endpoint.id).then_some([game, voice])
}

fn balanced_levels(peak: u8, balance: i16) -> [u8; 2] {
    [peak - balance.max(0) as u8, peak - (-balance).max(0) as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balance_keeps_the_louder_level_and_adjusts_only_the_other_side() {
        assert_eq!(balanced_levels(80, 0), [80, 80]);
        assert_eq!(balanced_levels(80, -35), [80, 45]);
        assert_eq!(balanced_levels(80, 35), [45, 80]);
        assert_eq!(balanced_levels(80, -80), [80, 0]);
        assert_eq!(balanced_levels(80, 80), [0, 80]);
    }
}

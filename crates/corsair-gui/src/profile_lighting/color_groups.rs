use crate::{color_control, language::Language};
use corsair_devices::{StaticLightingLayer, iso_lighting_key_id};
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};

use super::static_key_colors;

pub(super) fn tools(
    ui: &mut egui::Ui,
    lang: Language,
    visible: &[StaticLightingLayer],
    paintable: &BTreeSet<u16>,
    selection: &mut BTreeSet<u16>,
    brush: &mut [u8; 3],
) {
    let colors = static_key_colors(visible);
    let mut groups = BTreeMap::<[u8; 3], BTreeSet<u16>>::new();
    for &usage in paintable {
        if let Some(color) = iso_lighting_key_id(usage).and_then(|id| colors.get(&id)) {
            groups.entry(*color).or_default().insert(usage);
        }
    }
    let base = visible.last().map(|layer| layer.rgb);
    ui.horizontal_wrapped(|ui| {
        ui.menu_button(
            lang.text("Select by color…", "Seleccionar por color…"),
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        if let Some(color) = base
                            && let Some(keys) = groups.get(&color)
                        {
                            let label = lang.text("Base color", "Color general");
                            color_option(ui, lang, color, label, keys, selection);
                        }
                        for (&color, keys) in &groups {
                            if Some(color) != base {
                                color_option(
                                    ui,
                                    lang,
                                    color,
                                    &color_control::format_hex(color),
                                    keys,
                                    selection,
                                );
                            }
                        }
                    });
            },
        );
        let sample = groups
            .iter()
            .find(|(_, keys)| !selection.is_empty() && selection.is_subset(keys))
            .map(|(&color, _)| color);
        if ui
            .add_enabled(
                sample.is_some(),
                egui::Button::new(lang.text("Copy color to brush", "Usar el color para pintar")),
            )
            .on_disabled_hover_text(lang.text(
                "Select one or more keys that share the same color.",
                "Selecciona una o varias teclas que tengan el mismo color.",
            ))
            .clicked()
            && let Some(sample) = sample
        {
            *brush = sample;
            ui.ctx().request_repaint();
        }
    });
}

fn color_option(
    ui: &mut egui::Ui,
    lang: Language,
    color: [u8; 3],
    label: &str,
    keys: &BTreeSet<u16>,
    selection: &mut BTreeSet<u16>,
) {
    let count = keys.len();
    let label = match (lang, count) {
        (Language::English, 1) => format!("{label} · 1 key"),
        (Language::Spanish, 1) => format!("{label} · 1 tecla"),
        (Language::English, _) => format!("{label} · {count} keys"),
        (Language::Spanish, _) => format!("{label} · {count} teclas"),
    };
    let clicked = ui
        .horizontal(|ui| {
            let (swatch, response) =
                ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::click());
            let [red, green, blue] = color;
            ui.painter()
                .rect_filled(swatch, 3, egui::Color32::from_rgb(red, green, blue));
            ui.painter().rect_stroke(
                swatch,
                3,
                ui.visuals().widgets.inactive.bg_stroke,
                egui::StrokeKind::Inside,
            );
            ui.selectable_label(selection == keys, label)
                .on_hover_text(color_control::format_hex(color))
                .clicked()
                || response.clicked()
        })
        .inner;
    if clicked {
        selection.clone_from(keys);
        ui.close();
        ui.ctx().request_repaint();
    }
}

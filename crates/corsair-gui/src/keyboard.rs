use crate::language::Language;
use corsair_devices::KeyTravel;
use corsair_profiles::{Layout, RGB_GAME_BUTTON, RGB_MEDIA_BUTTON, RgbPreview};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::collections::{BTreeMap, BTreeSet};

type Key = (u16, &'static str, f32);

pub(super) fn search_field(ui: &mut egui::Ui, lang: Language, text: &mut String) -> String {
    let label = lang.text("Search by name", "Buscar por nombre");
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(label)
            .desired_width(220.0),
    )
    .on_hover_text(label);
    search_text(text)
}

pub(super) fn search_text(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .replace(['á', 'à', 'ä'], "a")
        .replace(['é', 'è', 'ë'], "e")
        .replace(['í', 'ì', 'ï'], "i")
        .replace(['ó', 'ò', 'ö'], "o")
        .replace(['ú', 'ù', 'ü'], "u")
}

const FUNCTION: &[(f32, Key)] = &[
    (0.0, (0x29, "Esc", 1.0)),
    (2.0, (0x3a, "F1", 1.0)),
    (3.0, (0x3b, "F2", 1.0)),
    (4.0, (0x3c, "F3", 1.0)),
    (5.0, (0x3d, "F4", 1.0)),
    (6.5, (0x3e, "F5", 1.0)),
    (7.5, (0x3f, "F6", 1.0)),
    (8.5, (0x40, "F7", 1.0)),
    (9.5, (0x41, "F8", 1.0)),
    (11.0, (0x42, "F9", 1.0)),
    (12.0, (0x43, "F10", 1.0)),
    (13.0, (0x44, "F11", 1.0)),
    (14.0, (0x45, "F12", 1.0)),
];
const NUMBERS: &[Key] = &[
    (0x1e, "1", 1.0),
    (0x1f, "2", 1.0),
    (0x20, "3", 1.0),
    (0x21, "4", 1.0),
    (0x22, "5", 1.0),
    (0x23, "6", 1.0),
    (0x24, "7", 1.0),
    (0x25, "8", 1.0),
    (0x26, "9", 1.0),
    (0x27, "0", 1.0),
];
const Q_ROW: &[Key] = &[
    (0x2b, "Tab", 1.5),
    (0x14, "Q", 1.0),
    (0x1a, "W", 1.0),
    (0x08, "E", 1.0),
    (0x15, "R", 1.0),
    (0x17, "T", 1.0),
    (0x1c, "Y", 1.0),
    (0x18, "U", 1.0),
    (0x0c, "I", 1.0),
    (0x12, "O", 1.0),
    (0x13, "P", 1.0),
];
const A_ROW: &[Key] = &[
    (0x39, "Bloq Mayús", 1.75),
    (0x04, "A", 1.0),
    (0x16, "S", 1.0),
    (0x07, "D", 1.0),
    (0x09, "F", 1.0),
    (0x0a, "G", 1.0),
    (0x0b, "H", 1.0),
    (0x0d, "J", 1.0),
    (0x0e, "K", 1.0),
    (0x0f, "L", 1.0),
];
const Z_ROW: &[Key] = &[
    (0x1d, "Z", 1.0),
    (0x1b, "X", 1.0),
    (0x06, "C", 1.0),
    (0x19, "V", 1.0),
    (0x05, "B", 1.0),
    (0x11, "N", 1.0),
    (0x10, "M", 1.0),
    (0x36, ",", 1.0),
    (0x37, ".", 1.0),
];

fn each_key(layout: Layout, mut paint: impl FnMut(f32, f32, Key, bool)) {
    let spanish = layout == Layout::IsoEs;
    let jis = layout == Layout::Jis;
    for &(column, key) in FUNCTION {
        paint(column, 0.0, key, false);
    }
    let branches = [
        (15.5, 1.25, (0x49, "Ins", 1.0)),
        (16.5, 1.25, (0x4a, "Inicio", 1.0)),
        (17.5, 1.25, (0x4b, "Re Pág", 1.0)),
        (15.5, 2.25, (0x4c, "Supr", 1.0)),
        (16.5, 2.25, (0x4d, "Fin", 1.0)),
        (17.5, 2.25, (0x4e, "Av Pág", 1.0)),
        (16.5, 4.25, (0x52, "Up", 1.0)),
        (15.5, 5.25, (0x50, "Left", 1.0)),
        (16.5, 5.25, (0x51, "Down", 1.0)),
        (17.5, 5.25, (0x4f, "Right", 1.0)),
    ];
    for (x, y, key) in branches {
        paint(x, y, key, false);
    }
    if spanish || jis {
        paint(13.5, 2.25, (0x28, "Enter", 1.5), true);
    }
    let mut row = |y, keys: &[Key]| {
        let mut x = 0.0;
        for &key in keys {
            paint(x, y, key, false);
            x += key.2;
        }
    };

    let mut keys: Vec<Key> = vec![(
        0x35,
        if spanish {
            "º"
        } else if jis {
            "半角"
        } else {
            "`"
        },
        1.0,
    )];
    keys.extend_from_slice(NUMBERS);
    keys.push((0x2d, if spanish { "'" } else { "-" }, 1.0));
    keys.push((
        0x2e,
        if spanish {
            "¡"
        } else if jis {
            "^"
        } else {
            "="
        },
        1.0,
    ));
    if jis {
        keys.push((0x89, "¥", 1.0));
    }
    keys.push((0x2a, "Retroceso", if jis { 1.0 } else { 2.0 }));
    row(1.25, &keys);

    keys.clear();
    keys.extend_from_slice(Q_ROW);
    keys.extend_from_slice(if spanish {
        &[(0x2f, "`", 1.0), (0x30, "+", 1.0)]
    } else if jis {
        &[(0x2f, "@", 1.0), (0x30, "[", 1.0)]
    } else {
        &[(0x2f, "[", 1.0), (0x30, "]", 1.0), (0x31, "\\", 1.5)]
    });
    row(2.25, &keys);

    keys.clear();
    keys.extend_from_slice(A_ROW);
    keys.extend_from_slice(if spanish {
        &[(0x33, "Ñ", 1.0), (0x34, "´", 1.0), (0x32, "Ç", 1.0)]
    } else if jis {
        &[(0x33, ";", 1.0), (0x34, ":", 1.0), (0x32, "]", 1.0)]
    } else {
        &[(0x33, ";", 1.0), (0x34, "'", 1.0), (0x28, "Enter", 2.25)]
    });
    row(3.25, &keys);

    keys.clear();
    keys.push((0xe1, "Mayús", if spanish { 1.25 } else { 2.25 }));
    if spanish {
        keys.push((0x64, "<", 1.0));
    }
    keys.extend_from_slice(Z_ROW);
    keys.push((0x38, if spanish { "-" } else { "/" }, 1.0));
    if jis {
        keys.push((0x87, "ろ", 1.0));
    }
    keys.push((0xe5, "Mayús", if jis { 1.75 } else { 2.75 }));
    row(4.25, &keys);

    if jis {
        row(
            5.25,
            &[
                (0xe0, "Ctrl", 1.25),
                (0xe3, "Win", 1.25),
                (0xe2, "Alt", 1.25),
                (0x8b, "無変換", 1.25),
                (0x2c, "Espacio", 3.25),
                (0x8a, "変換", 1.25),
                (0x88, "かな", 1.25),
                (0xe6, "Alt", 1.0),
                (0x409, "Fn", 1.0),
                (0x65, "Menú", 1.0),
                (0xe4, "Ctrl", 1.25),
            ],
        );
    } else {
        row(
            5.25,
            &[
                (0xe0, "Ctrl", 1.25),
                (0xe3, "Win", 1.25),
                (0xe2, "Alt", 1.25),
                (0x2c, "Espacio", 6.25),
                (0xe6, if spanish { "Alt Gr" } else { "Alt" }, 1.25),
                (0x409, "Fn", 1.25),
                (0x65, "Menú", 1.25),
                (0xe4, "Ctrl", 1.25),
            ],
        );
    }
}

fn caption(lang: Language, usage: u16, label: &'static str) -> &'static str {
    match usage {
        0x2a => lang.text("Backspace", "Retroceso"),
        0x2c => lang.text("Space", "Espacio"),
        0x39 => lang.text("Caps Lock", "Bloq Mayús"),
        0x4a => lang.text("Home", "Inicio"),
        0x4b => lang.text("Pg Up", "Re Pág"),
        0x4c => lang.text("Del", "Supr"),
        0x4d => lang.text("End", "Fin"),
        0x4e => lang.text("Pg Dn", "Av Pág"),
        0x4f => lang.text("Right arrow", "Flecha derecha"),
        0x50 => lang.text("Left arrow", "Flecha izquierda"),
        0x51 => lang.text("Down arrow", "Flecha abajo"),
        0x52 => lang.text("Up arrow", "Flecha arriba"),
        0x65 => lang.text("Menu", "Menú"),
        0xe1 | 0xe5 => lang.text("Shift", "Mayús"),
        _ => label,
    }
}

/// Use the same keys and coordinates as the diagram for named lists.
pub fn named_keys(layout: Layout, lang: Language) -> Vec<(u16, &'static str)> {
    let mut keys = Vec::new();
    each_key(layout, |x, y, (usage, label, _), _| {
        let label = match usage {
            0xe0 => lang.text("Left Ctrl", "Ctrl izq."),
            0xe1 => lang.text("Left Shift", "Mayús izq."),
            0xe2 => lang.text("Left Alt", "Alt izq."),
            0xe4 => lang.text("Right Ctrl", "Ctrl der."),
            0xe5 => lang.text("Right Shift", "Mayús der."),
            _ => caption(lang, usage, label),
        };
        keys.push((y, x, usage, label));
    });
    keys.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    keys.into_iter()
        .map(|(_, _, usage, label)| (usage, label))
        .collect()
}

pub(super) fn rgb_preview_keys(layout: Layout, lang: Language) -> BTreeSet<u16> {
    named_keys(layout, lang)
        .into_iter()
        .map(|(usage, _)| usage)
        .chain([RGB_GAME_BUTTON, RGB_MEDIA_BUTTON])
        .collect()
}

fn selection_groups(
    lang: Language,
    available: &BTreeSet<u16>,
) -> impl Iterator<Item = (&'static str, BTreeSet<u16>)> {
    let groups: [(&str, &[u16]); 6] = [
        ("WASD", &[0x1a, 0x04, 0x16, 0x07]),
        (
            lang.text("Digits 1–0", "Números 1–0"),
            &[0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27],
        ),
        (
            lang.text("Arrow keys", "Flechas"),
            &[0x4f, 0x50, 0x51, 0x52],
        ),
        (
            lang.text("Function keys", "Teclas de función"),
            &[
                0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45,
            ],
        ),
        (
            lang.text("Navigation keys", "Teclas de navegación"),
            &[0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e],
        ),
        (
            lang.text("Game and Media", "Juego y Media"),
            &[RGB_GAME_BUTTON, RGB_MEDIA_BUTTON],
        ),
    ];
    groups.into_iter().filter_map(|(name, usages)| {
        let keys: BTreeSet<_> = usages
            .iter()
            .copied()
            .filter(|usage| available.contains(usage))
            .collect();
        (!keys.is_empty()).then_some((name, keys))
    })
}

pub(super) fn selection_menu(
    ui: &mut egui::Ui,
    lang: Language,
    selection: &mut BTreeSet<u16>,
    available: &BTreeSet<u16>,
    all_label: &str,
) {
    if available.is_empty() {
        return;
    }
    ui.menu_button(lang.text("Select keys…", "Seleccionar teclas…"), |ui| {
        let all_label = format!("{all_label} ({})", available.len());
        if ui
            .selectable_label(selection == available, all_label)
            .clicked()
        {
            selection.clone_from(available);
            ui.close();
        }
        ui.separator();
        for (name, keys) in selection_groups(lang, available) {
            let label = format!("{name} ({})", keys.len());
            if ui.selectable_label(*selection == keys, label).clicked() {
                *selection = keys;
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(lang.text(
        "Replace the selection with the available keys in a group.",
        "Sustituye la selección por las teclas disponibles de un grupo.",
    ));
}

pub(super) fn clear_selection(ui: &mut egui::Ui, lang: Language, selection: &mut BTreeSet<u16>) {
    if ui
        .add_enabled(
            !selection.is_empty(),
            egui::Button::new(lang.text("Clear selection", "Limpiar selección")),
        )
        .clicked()
    {
        selection.clear();
    }
}

pub(super) fn selected_travel(
    ui: &mut egui::Ui,
    layout: Layout,
    lang: Language,
    selection: &BTreeSet<u16>,
    travel: &BTreeMap<u16, KeyTravel>,
) {
    if selection.is_empty() || travel.is_empty() {
        return;
    }
    let readings = |ui: &mut egui::Ui| {
        ui.horizontal_wrapped(|ui| {
            for (usage, label) in named_keys(layout, lang)
                .into_iter()
                .filter(|(usage, _)| selection.contains(usage))
            {
                if let Some(sample) = travel.get(&usage) {
                    ui.label(format!("{label} · {}", lang.distance(sample.tenths_mm)));
                } else {
                    ui.weak(format!(
                        "{label} · {}",
                        lang.text("no sensor", "sin sensor")
                    ));
                }
            }
        });
    };
    ui.add_space(10.0);
    if selection.len() <= 4 {
        readings(ui);
    } else {
        egui::CollapsingHeader::new(format!(
            "{} ({})",
            lang.text("Selected key travel", "Recorrido de la selección"),
            selection.len(),
        ))
        .id_salt("actuation-selection-travel")
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("actuation-selection-travel-readings")
                .max_height(105.0)
                .auto_shrink([false, true])
                .show(ui, readings);
        });
    }
}

pub struct Presses<'a> {
    pub held: &'a BTreeSet<u16>,
    pub highlighted: &'a BTreeSet<u16>,
    pub game_mode: Option<bool>,
    pub game_transition: bool,
    pub media: bool,
    pub dial: bool,
}

pub enum View<'a> {
    Monitor {
        travel: &'a BTreeMap<u16, KeyTravel>,
        presses: Presses<'a>,
        multi_select: bool,
    },
    Rgb {
        preview: &'a RgbPreview,
        paintable: Option<&'a BTreeSet<u16>>,
        multi_select: bool,
    },
    Pick {
        available: &'a BTreeSet<u16>,
        marked: &'a BTreeSet<u16>,
        mark_label: &'a str,
        pending: Option<&'a BTreeSet<u16>>,
    },
    Select {
        available: &'a BTreeSet<u16>,
        marked: &'a BTreeSet<u16>,
        multi_select: bool,
        mark_label: &'a str,
    },
}

pub fn show(
    ui: &mut egui::Ui,
    layout: Layout,
    selection: &mut BTreeSet<u16>,
    view: View<'_>,
    accent: Color32,
    lang: Language,
) {
    let multi_select = matches!(
        &view,
        View::Monitor {
            multi_select: true,
            ..
        } | View::Rgb {
            multi_select: true,
            ..
        } | View::Select {
            multi_select: true,
            ..
        }
    );
    let single_pick = matches!(&view, View::Pick { .. });
    let mark_label = match &view {
        View::Pick { mark_label, .. } | View::Select { mark_label, .. } => mark_label,
        _ => "",
    };
    let pending = match &view {
        View::Pick { pending, .. } => *pending,
        _ => None,
    };
    let (travel, presses, lighting, pickable, assigned) = match view {
        View::Monitor {
            travel, presses, ..
        } => (Some(travel), Some(presses), None, None, None),
        View::Rgb {
            preview, paintable, ..
        } => (None, None, Some(preview), paintable, None),
        View::Pick {
            available, marked, ..
        } => (None, None, None, Some(available), Some(marked)),
        View::Select {
            available, marked, ..
        } => (None, None, None, Some(available), Some(marked)),
    };
    let unit = (ui.available_width() / 18.5).clamp(22.0, 54.0);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let size = Vec2::new(18.5 * unit, 6.25 * unit);
        let (surface, _) = ui.allocate_exact_size(size, Sense::hover());
        let visuals = ui.visuals();
        let (press_fill, press_border, press_text) = if visuals.dark_mode {
            (
                Color32::from_rgb(112, 62, 16),
                Color32::from_rgb(255, 190, 96),
                Color32::from_rgb(255, 245, 225),
            )
        } else {
            (
                Color32::from_rgb(255, 210, 146),
                Color32::from_rgb(156, 69, 14),
                Color32::from_rgb(55, 27, 8),
            )
        };
        let (game_fill, game_border, game_text) = if visuals.dark_mode {
            (
                Color32::from_rgb(23, 80, 52),
                Color32::from_rgb(112, 221, 154),
                Color32::from_rgb(224, 255, 234),
            )
        } else {
            (
                Color32::from_rgb(200, 239, 211),
                Color32::from_rgb(30, 114, 64),
                Color32::from_rgb(14, 63, 35),
            )
        };
        let game_mode = presses.as_ref().and_then(|presses| presses.game_mode);
        let game_tooltip = match game_mode {
            Some(true) => lang.text("Game Mode on", "Modo Juego activado"),
            Some(false) => lang.text("Game Mode off", "Modo Juego desactivado"),
            None => lang.text("Game Mode", "Modo Juego"),
        };
        for (column, label, diameter, usage, active, tooltip) in [
            (
                16.0,
                lang.text("Game", "Juego"),
                0.68,
                Some(RGB_GAME_BUTTON),
                game_mode == Some(true),
                game_tooltip,
            ),
            (
                17.0,
                "Media",
                0.68,
                Some(RGB_MEDIA_BUTTON),
                presses.as_ref().is_some_and(|presses| presses.media),
                lang.text("Play or pause", "Reproducir o pausar"),
            ),
            (
                18.0,
                "Dial",
                0.90,
                None,
                presses.as_ref().is_some_and(|presses| presses.dial),
                lang.text("Dial volume controls", "Controles de volumen del dial"),
            ),
        ] {
            let center = surface.min + Vec2::new(column * unit, 0.5 * unit);
            let radius = unit * diameter * 0.5;
            let rgb = lighting.zip(usage);
            let selectable =
                rgb.is_some_and(|(_, usage)| pickable.is_none_or(|keys| keys.contains(&usage)));
            let response = ui.interact(
                Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
                ui.scope_id().with(("control", label)),
                if selectable {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if let Some((_, usage)) = rgb
                && selectable
                && response.clicked()
            {
                select(ui, selection, usage, multi_select);
            }
            let is_game = usage == Some(RGB_GAME_BUTTON);
            let (fill, mut stroke, text) = if let Some((lighting, usage)) = rgb {
                let (fill, text) = rgb_colors(lighting.preview_color(usage));
                let stroke = if selection.contains(&usage) {
                    Stroke::new(2.0, text)
                } else {
                    visuals.widgets.inactive.bg_stroke
                };
                (fill, stroke, text)
            } else if active && is_game {
                (game_fill, Stroke::new(1.5, game_border), game_text)
            } else if active {
                (press_fill, Stroke::new(2.0, press_border), press_text)
            } else {
                (
                    visuals.widgets.inactive.bg_fill,
                    visuals.widgets.inactive.bg_stroke,
                    visuals.text_color(),
                )
            };
            if is_game
                && presses
                    .as_ref()
                    .is_some_and(|presses| presses.game_transition)
            {
                stroke = Stroke::new(3.0, press_border);
            }
            ui.painter().circle(center, radius, fill, stroke);
            ui.painter().text(
                center,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional((unit * 0.21).clamp(6.0, 11.0)),
                text,
            );
            response.on_hover_text(if lighting.is_some() && usage.is_none() {
                lang.text("Dial without lighting", "Dial sin iluminación")
            } else if rgb.is_some() && !selectable {
                lang.text("Uses the base color", "Usa el color general")
            } else {
                tooltip
            });
        }
        each_key(layout, |x, y, (usage, label, width), iso_enter| {
            let label = caption(lang, usage, label);
            let top = Pos2::new(surface.min.x + x * unit, surface.min.y + y * unit);
            let box_at = |origin, width| {
                Rect::from_min_size(origin, Vec2::new(width * unit, unit)).shrink(2.0)
            };
            let top_rect = box_at(top, width);
            let lower = iso_enter.then(|| box_at(top + Vec2::new(0.25 * unit, unit), width - 0.25));
            let id = ui.scope_id().with(("key", usage));
            let selectable = pickable.is_none_or(|keys| keys.contains(&usage));
            let sense = if selectable {
                Sense::click()
            } else {
                Sense::hover()
            };
            let top_response = ui.interact(top_rect, id, sense);
            let lower_response = lower.map(|rect| ui.interact(rect, id.with("lower"), sense));
            let hovered = top_response.hovered()
                || lower_response.as_ref().is_some_and(egui::Response::hovered);
            if top_response.clicked()
                || lower_response.as_ref().is_some_and(egui::Response::clicked)
            {
                if single_pick {
                    selection.clear();
                    selection.insert(usage);
                } else {
                    select(ui, selection, usage, multi_select);
                }
            }

            let selected = selection.contains(&usage);
            if selectable {
                top_response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
                });
            }
            let is_pressed = presses
                .as_ref()
                .is_some_and(|presses| presses.held.contains(&usage));
            let is_highlighted = presses
                .as_ref()
                .is_some_and(|presses| presses.highlighted.contains(&usage));
            let visuals = ui.visuals();
            let key_rgb = lighting.map(|lighting| rgb_colors(lighting.preview_color(usage)));
            let fill = if is_highlighted {
                press_fill
            } else if let Some((fill, _)) = key_rgb {
                fill
            } else if selected {
                visuals.selection.bg_fill
            } else if hovered && selectable {
                visuals.widgets.hovered.bg_fill
            } else {
                visuals.widgets.inactive.bg_fill
            };
            let border = if is_highlighted {
                press_border
            } else if selected {
                accent
            } else {
                visuals.widgets.inactive.bg_stroke.color
            };
            let radius = CornerRadius::same(5);
            let stroke = Stroke::new(if is_highlighted || selected { 2.0 } else { 1.0 }, border);
            let sample = travel.and_then(|travel| travel.get(&usage));
            let depth = sample.map_or(0, |sample| sample.tenths_mm);
            // ISO Enter has two hit regions and one uninterrupted, L-shaped cap.
            if let Some(lower) = lower {
                let points = vec![
                    top_rect.left_top(),
                    top_rect.right_top(),
                    lower.right_bottom(),
                    lower.left_bottom(),
                    Pos2::new(lower.left(), top_rect.bottom() + 2.0),
                    Pos2::new(top_rect.left(), top_rect.bottom() + 2.0),
                    top_rect.left_top(),
                ];
                ui.painter().rect_filled(top_rect, 0, fill);
                ui.painter()
                    .rect_filled(lower.with_min_y(top_rect.bottom()), 0, fill);
                ui.painter().add(egui::Shape::line(points, stroke));
            } else {
                ui.painter()
                    .rect(top_rect, radius, fill, stroke, StrokeKind::Inside);
            }
            let text_color = if is_highlighted {
                press_text
            } else if let Some((_, text)) = key_rgb {
                text
            } else if !selectable {
                visuals.weak_text_color()
            } else {
                visuals.text_color()
            };
            key_legend(ui.painter(), top_rect, usage, label, text_color);
            let has_assignment = assigned.is_some_and(|keys| keys.contains(&usage));
            let has_draft = pending.is_some_and(|keys| keys.contains(&usage));
            if has_assignment {
                ui.painter().circle_filled(
                    top_rect.right_top() + Vec2::new(-4.0, 4.0),
                    2.0,
                    accent,
                );
            }
            if has_draft {
                let corner = top_rect.right_bottom() + Vec2::new(-4.0, -4.0);
                ui.painter().rect_filled(
                    Rect::from_center_size(corner, Vec2::splat(4.0)),
                    0,
                    visuals.warn_fg_color,
                );
            }
            if depth != 0 {
                let rect = lower.unwrap_or(top_rect).shrink(4.0);
                let start = rect.left_bottom();
                ui.painter().line_segment(
                    [
                        start,
                        start + Vec2::new(rect.width() * f32::from(depth) / 40.0, 0.0),
                    ],
                    Stroke::new(3.0, accent),
                );
            }
            let mut tooltip = if pickable.is_some() {
                label.to_owned()
            } else {
                sample.map_or_else(
                    || format!("{label} · HID 0x{usage:02X}"),
                    |sample| format!("{label} · {:.1} mm", f32::from(sample.tenths_mm) / 10.0),
                )
            };
            if has_assignment {
                tooltip.push_str(" · ");
                tooltip.push_str(mark_label);
            }
            if has_draft {
                tooltip.push_str(lang.text(" · Draft action", " · Acción en borrador"));
            }
            if lighting.is_some() && !selectable {
                tooltip.push_str(lang.text(" · Uses the base color", " · Usa el color general"));
            }
            if is_pressed {
                tooltip.push_str(lang.text(" · Pressed", " · Pulsada"));
            }
            top_response.on_hover_text(tooltip.clone());
            if let Some(response) = lower_response {
                response.on_hover_text(tooltip);
            }
        });
    });
}

fn select(ui: &egui::Ui, selection: &mut BTreeSet<u16>, usage: u16, multi_select: bool) {
    let multi = multi_select || ui.input(|input| input.modifiers.shift || input.modifiers.command);
    let was_selected = selection.contains(&usage) && (multi || selection.len() == 1);
    if !multi {
        selection.clear();
    }
    if was_selected {
        selection.remove(&usage);
    } else {
        selection.insert(usage);
    }
}

fn rgb_colors([r, g, b]: [u8; 3]) -> (Color32, Color32) {
    let luminance = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
    let text = if luminance >= 140_000 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    (Color32::from_rgb(r, g, b), text)
}

fn key_legend(painter: &egui::Painter, rect: Rect, usage: u16, label: &str, color: Color32) {
    let direction = match usage {
        0x4f => Vec2::X,
        0x50 => -Vec2::X,
        0x51 => Vec2::Y,
        0x52 => -Vec2::Y,
        _ => {
            let text_size = if label.chars().count() > 5 { 9.0 } else { 11.0 };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(text_size),
                color,
            );
            return;
        }
    };
    let size = (rect.height() * 0.19).clamp(3.0, 8.0);
    let center = rect.center();
    let tip = center + direction * size;
    let flank = Vec2::new(-direction.y, direction.x) * (size * 0.67);
    let shoulder = tip - direction * (size * 0.75);
    let stroke = Stroke::new(1.7, color);
    painter.line_segment([center - direction * size, tip], stroke);
    painter.add(egui::Shape::line(
        vec![shoulder + flank, tip, shoulder - flank],
        stroke,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_position(output: &egui::FullOutput, label: &str) -> Option<Pos2> {
        output.shapes.iter().find_map(|clip| match &clip.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    }

    fn click(pos: Pos2) -> Vec<egui::Event> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), button(true), button(false)]
    }

    #[test]
    fn selecting_a_group_replaces_the_selection_with_supported_keys() {
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let available = BTreeSet::from([0x04, 0x07, 0x08, 0x1a, 0x1e]);
        let mut selection = BTreeSet::from([0x08]);
        let mut render = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    selection_menu(
                        ui,
                        Language::Spanish,
                        &mut selection,
                        &available,
                        "Todas las teclas magnéticas",
                    );
                },
            );
            output.textures_delta.clear();
            (output, selection.clone())
        };
        let (initial, _) = render(Vec::new());
        let menu = text_position(&initial, "Seleccionar teclas…").unwrap();
        render(click(menu));
        let (open, selected) = render(Vec::new());
        assert_eq!(selected, BTreeSet::from([0x08]));
        assert!(text_position(&open, "Todas las teclas magnéticas (5)").is_some());
        assert!(text_position(&open, "Números 1–0 (1)").is_some());
        assert!(text_position(&open, "Flechas (4)").is_none());
        let wasd = text_position(&open, "WASD (3)").unwrap();
        assert_eq!(render(click(wasd)).1, BTreeSet::from([0x04, 0x07, 0x1a]));
    }

    #[test]
    fn local_rgb_groups_include_the_lit_buttons_and_layout_keys() {
        let ansi = rgb_preview_keys(Layout::Ansi, Language::English);
        let iso = rgb_preview_keys(Layout::IsoEs, Language::English);
        assert!(!ansi.contains(&0x64));
        assert!(iso.contains(&0x64));
        let buttons = selection_groups(Language::English, &iso)
            .find_map(|(name, keys)| (name == "Game and Media").then_some(keys));
        assert_eq!(
            buttons,
            Some(BTreeSet::from([RGB_GAME_BUTTON, RGB_MEDIA_BUTTON]))
        );
    }

    #[test]
    fn assignment_picker_can_mark_saved_and_pending_actions_on_the_same_key() {
        let ctx = egui::Context::default();
        let key = BTreeSet::from([0x04]);
        let accent = Color32::BLUE;
        let warning = ctx.style_of(ctx.theme()).visuals.warn_fg_color;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            show(
                ui,
                Layout::IsoEs,
                &mut BTreeSet::new(),
                View::Pick {
                    available: &key,
                    marked: &key,
                    mark_label: "Saved assignment",
                    pending: Some(&key),
                },
                accent,
                Language::English,
            );
        });
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(
            |clip| matches!(&clip.shape, egui::Shape::Circle(circle) if circle.fill == accent)
        ));
        assert!(
            output
                .shapes
                .iter()
                .any(|clip| matches!(&clip.shape, egui::Shape::Rect(rect) if rect.fill == warning))
        );
    }

    #[test]
    fn actuation_monitor_adds_and_removes_keys_without_held_modifiers() {
        let ctx = egui::Context::default();
        let mut selection = BTreeSet::new();
        let mut render = |events, multi_select| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    show(
                        ui,
                        Layout::IsoEs,
                        &mut selection,
                        View::Monitor {
                            travel: &BTreeMap::new(),
                            presses: Presses {
                                held: &BTreeSet::new(),
                                highlighted: &BTreeSet::new(),
                                game_mode: None,
                                game_transition: false,
                                media: false,
                                dial: false,
                            },
                            multi_select,
                        },
                        Color32::BLUE,
                        Language::Spanish,
                    );
                },
            );
            output.textures_delta.clear();
            (output, selection.clone())
        };
        let (initial, _) = render(Vec::new(), true);
        let w = text_position(&initial, "W").unwrap();
        let a = text_position(&initial, "A").unwrap();
        let s = text_position(&initial, "S").unwrap();
        assert_eq!(render(click(w), true).1, BTreeSet::from([0x1a]));
        assert_eq!(render(click(a), true).1, BTreeSet::from([0x04, 0x1a]));
        assert_eq!(render(click(s), true).1, BTreeSet::from([0x04, 0x16, 0x1a]));
        assert_eq!(render(click(a), true).1, BTreeSet::from([0x16, 0x1a]));
        assert_eq!(render(click(a), false).1, BTreeSet::from([0x04]));
    }

    #[test]
    fn large_travel_selection_uses_a_collapsed_list_until_opened() {
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let travel = BTreeMap::from([(
            0x1a,
            KeyTravel {
                usage: 0x1a,
                raw_adc: 0,
                tenths_mm: 11,
            },
        )]);
        let render = |keys, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    selected_travel(ui, Layout::IsoEs, Language::Spanish, &keys, &travel);
                },
            );
            output.textures_delta.clear();
            output
        };
        let group = BTreeSet::from([0x04, 0x07, 0x09, 0x16, 0x1a]);
        let collapsed = render(group.clone(), Vec::new());
        assert!(text_position(&collapsed, "W · 1,1 mm").is_none());
        let disclosure = text_position(&collapsed, "Recorrido de la selección (5)").unwrap();
        render(group.clone(), click(disclosure));
        let expanded = render(group, Vec::new());
        assert!(text_position(&expanded, "W · 1,1 mm").is_some());
        let single = render(BTreeSet::from([0x1a]), Vec::new());
        assert!(text_position(&single, "W · 1,1 mm").is_some());
    }
}

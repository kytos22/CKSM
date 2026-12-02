use crate::language::Language;
use corsair_devices::KeyTravel;
use corsair_profiles::Layout;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::collections::{BTreeMap, BTreeSet};

type Key = (u16, &'static str, f32);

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
        (16.5, 4.25, (0x52, "↑", 1.0)),
        (15.5, 5.25, (0x50, "←", 1.0)),
        (16.5, 5.25, (0x51, "↓", 1.0)),
        (17.5, 5.25, (0x4f, "→", 1.0)),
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

pub struct Presses<'a> {
    pub held: &'a BTreeSet<u16>,
    pub highlighted: &'a BTreeSet<u16>,
    pub game_mode: Option<bool>,
    pub game_transition: bool,
    pub media: bool,
    pub dial: bool,
}

pub fn show(
    ui: &mut egui::Ui,
    layout: Layout,
    selection: &mut BTreeSet<u16>,
    travel: &BTreeMap<u16, KeyTravel>,
    presses: Presses<'_>,
    accent: Color32,
    lang: Language,
) {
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
        let game_tooltip = match presses.game_mode {
            Some(true) => lang.text("Game Mode on", "Modo Juego activado"),
            Some(false) => lang.text("Game Mode off", "Modo Juego desactivado"),
            None => lang.text("Game Mode", "Modo Juego"),
        };
        for (column, label, diameter, is_game, active, tooltip) in [
            (
                16.0,
                lang.text("Game", "Juego"),
                0.68,
                true,
                presses.game_mode == Some(true),
                game_tooltip,
            ),
            (
                17.0,
                "Media",
                0.68,
                false,
                presses.media,
                lang.text("Play or pause", "Reproducir o pausar"),
            ),
            (
                18.0,
                "Dial",
                0.90,
                false,
                presses.dial,
                lang.text("Dial volume controls", "Controles de volumen del dial"),
            ),
        ] {
            let center = surface.min + Vec2::new(column * unit, 0.5 * unit);
            let radius = unit * diameter * 0.5;
            let (fill, mut stroke, text) = if active && is_game {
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
            if is_game && presses.game_transition {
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
            ui.interact(
                Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
                ui.scope_id().with(("control", label)),
                Sense::hover(),
            )
            .on_hover_text(tooltip);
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
            let top_response = ui.interact(top_rect, id, Sense::click());
            let lower_response =
                lower.map(|rect| ui.interact(rect, id.with("lower"), Sense::click()));
            let hovered = top_response.hovered()
                || lower_response.as_ref().is_some_and(egui::Response::hovered);
            if top_response.clicked()
                || lower_response.as_ref().is_some_and(egui::Response::clicked)
            {
                let multi = ui.input(|input| input.modifiers.shift || input.modifiers.command);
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

            let selected = selection.contains(&usage);
            let is_pressed = presses.held.contains(&usage);
            let is_highlighted = presses.highlighted.contains(&usage);
            let visuals = ui.visuals();
            let fill = if is_highlighted {
                press_fill
            } else if selected {
                visuals.selection.bg_fill
            } else if hovered {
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
            let stroke = Stroke::new(if is_highlighted { 2.0 } else { 1.0 }, border);
            let depth = travel.get(&usage).map_or(0, |sample| sample.tenths_mm);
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
            let text_size = if label.chars().count() > 5 { 9.0 } else { 11.0 };
            ui.painter().text(
                top_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(text_size),
                if is_highlighted {
                    press_text
                } else {
                    visuals.text_color()
                },
            );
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
            let mut tooltip = travel.get(&usage).map_or_else(
                || format!("{label} · HID 0x{usage:02X}"),
                |sample| format!("{label} · {:.1} mm", f32::from(sample.tenths_mm) / 10.0),
            );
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

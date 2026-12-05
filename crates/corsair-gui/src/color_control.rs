use crate::language::Language;
use eframe::egui;

#[derive(Clone)]
struct HexInput {
    text: String,
    color: [u8; 3],
}

pub(super) fn srgb(
    ui: &mut egui::Ui,
    lang: Language,
    label: egui::Id,
    color: &mut [u8; 3],
) -> bool {
    let before = *color;
    ui.horizontal(|ui| {
        ui.color_edit_button_srgb(color).labelled_by(label);
        let id = label.with("hex-color");
        let focused = ui.memory(|memory| memory.has_focus(id));
        let previous = ui.data_mut(|data| data.get_temp::<HexInput>(id));
        let mut text = previous
            .filter(|input| focused && input.color == *color)
            .map_or_else(|| format_hex(*color), |input| input.text);
        let color_hint = lang.text(
            "Enter a hex color such as #D4298E.",
            "Escribe un color hexadecimal como #D4298E.",
        );
        let text_color = if parse_hex(&text).is_some() {
            ui.visuals().text_color()
        } else {
            ui.visuals().error_fg_color
        };
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut text)
                    .id(id)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(68.0)
                    .char_limit(16)
                    .text_color(text_color),
            )
            .labelled_by(label)
            .on_hover_text(color_hint);
        if response.changed()
            && let Some(parsed) = parse_hex(&text)
        {
            *color = parsed;
        }
        let focused = response.has_focus();
        ui.data_mut(|data| {
            if focused {
                data.insert_temp(
                    id,
                    HexInput {
                        text,
                        color: *color,
                    },
                );
            } else {
                data.remove::<HexInput>(id);
            }
        });
    });
    *color != before
}

pub(super) fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.as_bytes().iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_pasted_hex_and_keeps_the_last_valid_color_after_an_invalid_code() {
        let ctx = egui::Context::default();
        let mut value = [255; 3];
        let mut render = |events, focus| {
            let mut changed = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let label = ui.label("RGB");
                    if focus {
                        ui.memory_mut(|memory| memory.request_focus(label.id.with("hex-color")));
                    }
                    changed = srgb(ui, Language::Spanish, label.id, &mut value);
                },
            );
            output.textures_delta.clear();
            (value, changed)
        };
        let all = || egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        render(Vec::new(), true);
        assert_eq!(
            render(vec![all(), egui::Event::Paste("#d4298e".into())], false),
            ([212, 41, 142], true)
        );
        assert_eq!(
            render(vec![all(), egui::Event::Paste("#D429XY".into())], false),
            ([212, 41, 142], false)
        );
        assert_eq!(
            render(vec![all(), egui::Event::Paste("1269D4".into())], false),
            ([18, 105, 212], true)
        );
        assert!(parse_hex("é1234").is_none());
        assert!(parse_hex("+D4298").is_none());
    }
}

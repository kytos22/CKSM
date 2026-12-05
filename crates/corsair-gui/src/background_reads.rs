use eframe::egui;
use std::time::Duration;

const INPUT_IDLE: Duration = Duration::from_millis(450);

fn input_deadline_id() -> egui::Id {
    egui::Id::unique("device-refresh-input-deadline")
}

pub(super) fn observe_input(ctx: &egui::Context) {
    let deadline = ctx.input(|input| {
        let interacting = input.pointer.any_down()
            || input.raw.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::PointerButton { .. }
                        | egui::Event::Key { pressed: true, .. }
                        | egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::MouseWheel { .. }
                )
            });
        interacting.then_some(input.time + INPUT_IDLE.as_secs_f64())
    });
    if let Some(deadline) = deadline {
        ctx.data_mut(|data| data.insert_temp(input_deadline_id(), deadline));
    }
}

pub(super) fn allowed(ctx: &egui::Context, periodic: bool) -> bool {
    let (now, minimized) =
        ctx.input(|input| (input.time, input.viewport().minimized.unwrap_or(false)));
    if minimized {
        return false;
    }
    if egui::Popup::is_any_open(ctx) {
        ctx.request_repaint_after(Duration::from_millis(250));
        return false;
    }
    if !periodic {
        return true;
    }
    let active_text_edit = ctx
        .memory(|memory| memory.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
    if active_text_edit {
        ctx.request_repaint_after(INPUT_IDLE);
        return false;
    }
    if let Some(deadline) = ctx.data_mut(|data| data.get_temp::<f64>(input_deadline_id()))
        && deadline > now
    {
        ctx.request_repaint_after(Duration::from_secs_f64(deadline - now));
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_reads_wait_until_input_stops_but_first_reads_remain_available() {
        let ctx = egui::Context::default();
        let render = |time, events| {
            let mut can_read = (false, false);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |_| {
                    observe_input(&ctx);
                    can_read = (allowed(&ctx, false), allowed(&ctx, true));
                },
            );
            output.textures_delta.clear();
            can_read
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(100.0, 100.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(render(1.0, Vec::new()), (true, true));
        assert_eq!(render(2.0, vec![button(true)]), (true, false));
        assert_eq!(render(3.0, Vec::new()), (true, false));
        assert_eq!(render(3.1, vec![button(false)]), (true, false));
        assert_eq!(render(3.3, Vec::new()), (true, false));
        assert_eq!(render(3.6, Vec::new()), (true, true));
        assert_eq!(
            render(4.0, vec![egui::Event::Text("A".into())]),
            (true, false)
        );
        assert_eq!(render(4.3, Vec::new()), (true, false));
        assert_eq!(
            render(
                4.5,
                vec![egui::Event::PointerMoved(egui::pos2(120.0, 120.0))]
            ),
            (true, true)
        );
    }

    #[test]
    fn focused_text_editor_defers_a_repeat_read_even_between_keystrokes() {
        let ctx = egui::Context::default();
        let mut name = "Draft".to_owned();
        let mut render = |time, editing| {
            let mut can_read = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    let field = ui.text_edit_singleline(&mut name);
                    if editing {
                        field.request_focus();
                    } else {
                        field.surrender_focus();
                    }
                    observe_input(&ctx);
                    can_read = allowed(&ctx, true);
                },
            );
            output.textures_delta.clear();
            can_read
        };
        assert!(!render(1.0, true));
        assert!(!render(8.0, true));
        assert!(render(9.0, false));
    }
}

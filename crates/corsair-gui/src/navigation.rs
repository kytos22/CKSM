use crate::{App, Page, language::Language, settings_search::SEARCH_SHORTCUT};
use eframe::egui;

const SIDEBAR_WIDTH: f32 = 172.0;
const COMPACT_WIDTH: f32 = 900.0;
const ROW_HEIGHT: f32 = 34.0;

pub(super) fn compact(width: f32) -> bool {
    width < COMPACT_WIDTH
}

struct Entry {
    page: Page,
    draft: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open(Page),
    Search,
    Drafts,
}

fn side_page(ui: &mut egui::Ui, lang: Language, current: Page, entry: &Entry) -> bool {
    ui.spacing_mut().button_padding.x = 13.0;
    let name = entry.page.name(lang);
    let response = ui.add_sized(
        [ui.available_width(), ROW_HEIGHT],
        egui::Button::selectable(current == entry.page, name)
            .frame_when_inactive(false)
            .truncate(),
    );
    if let Some(hint) = &entry.draft {
        ui.painter().circle_filled(
            response.rect.right_center() - egui::vec2(7.0, 0.0),
            3.0,
            ui.visuals().warn_fg_color,
        );
        response
            .clone()
            .accessible_name(format!("{name} · {hint}"))
            .on_hover_text(hint);
    }
    response.clicked()
}

fn section_picker(
    ui: &mut egui::Ui,
    lang: Language,
    current: Page,
    pages: &[Entry],
) -> Option<Action> {
    let mut selected = current;
    egui::ComboBox::from_id_salt("compact-sections")
        .width(176.0)
        .height(330.0)
        .truncate()
        .selected_text(current.name(lang))
        .show_ui(ui, |ui| {
            for entry in pages {
                let name = entry.page.name(lang);
                let label = if entry.draft.is_some() {
                    format!("{name} · {}", lang.text("draft", "borrador"))
                } else {
                    name.to_owned()
                };
                let response = ui.selectable_value(&mut selected, entry.page, label);
                if let Some(hint) = &entry.draft {
                    response.on_hover_text(hint);
                }
            }
        })
        .response
        .accessible_name(lang.text("Section", "Sección"))
        .on_hover_text(lang.text("Choose a section", "Elegir una sección"));
    (selected != current).then_some(Action::Open(selected))
}

fn search_button(ui: &mut egui::Ui, lang: Language, width: f32) -> Option<Action> {
    ui.add_sized(
        [width, 31.0],
        egui::Button::new(lang.text("Find a setting…", "Buscar ajustes…")),
    )
    .on_hover_text(ui.ctx().format_shortcut(&SEARCH_SHORTCUT))
    .clicked()
    .then_some(Action::Search)
}

fn drafts_button(ui: &mut egui::Ui, lang: Language, width: f32, pending: bool) -> Option<Action> {
    ui.add_sized(
        [width, 31.0],
        egui::Button::selectable(
            pending,
            lang.text("Unapplied changes", "Cambios sin aplicar"),
        ),
    )
    .clicked()
    .then_some(Action::Drafts)
}

fn compact_controls(
    ui: &mut egui::Ui,
    lang: Language,
    current: Page,
    pages: &[Entry],
    has_drafts: bool,
    active_profile: impl FnOnce(&mut egui::Ui),
) -> Option<Action> {
    ui.horizontal(|ui| {
        let section = section_picker(ui, lang, current, pages);
        let search = search_button(ui, lang, 118.0);
        let review = drafts_button(ui, lang, 142.0, has_drafts);
        ui.with_layout(
            egui::Layout::right_to_left(egui::Align::Center),
            active_profile,
        );
        section.or(search).or(review)
    })
    .inner
}

fn sidebar_controls(
    ui: &mut egui::Ui,
    lang: Language,
    current: Page,
    pages: &[Entry],
    has_drafts: bool,
) -> Option<Action> {
    let mut action = None;
    if pages.len() > 1 {
        action = egui::Panel::bottom("sidebar-drafts")
            .resizable(false)
            .frame(egui::Frame::new())
            .show(ui, |ui| {
                drafts_button(ui, lang, ui.available_width(), has_drafts)
            })
            .inner;
    }
    if side_page(ui, lang, current, &pages[0]) {
        action = Some(Action::Open(Page::Home));
    }
    if pages.len() > 1 {
        action = search_button(ui, lang, ui.available_width()).or(action);
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
    }
    egui::ScrollArea::vertical()
        .id_salt("device-sections")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for entry in &pages[1..] {
                if entry.page == Page::Diagnostics {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);
                }
                if side_page(ui, lang, current, entry) {
                    action = Some(Action::Open(entry.page));
                }
            }
        });
    action
}

impl App {
    pub(super) fn navigation(&mut self, ui: &mut egui::Ui, compact: bool) {
        let registered = self.is_registered(self.home_device);
        let pages = if registered {
            Page::for_device(self.home_device)
        } else {
            &[Page::Home]
        };
        let pages: Vec<_> = pages
            .iter()
            .map(|&page| Entry {
                page,
                draft: self.page_draft_hint(page),
            })
            .collect();
        let lang = self.language;
        let has_drafts = registered && self.has_pending_drafts();
        let current = self.page;
        let frame = egui::Frame::new().fill(ui.visuals().window_fill);
        let action = if compact {
            if !registered {
                return;
            }
            egui::Panel::top("compact-navigation")
                .resizable(false)
                .frame(frame.inner_margin(egui::Margin::symmetric(12, 6)))
                .show(ui, |ui| {
                    compact_controls(ui, lang, current, &pages, has_drafts, |ui| {
                        if self.has_active_profile_selector() {
                            self.onboard_profile_selector(ui, true);
                        }
                    })
                })
                .inner
        } else {
            egui::Panel::left("nav")
                .resizable(false)
                .exact_size(SIDEBAR_WIDTH)
                .frame(frame.inner_margin(10))
                .show(ui, |ui| {
                    sidebar_controls(ui, lang, current, &pages, has_drafts)
                })
                .inner
        };
        match action {
            Some(Action::Open(page)) => self.select_page(page),
            Some(Action::Search) => self.settings_search.open(),
            Some(Action::Drafts) => self.open_drafts(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AstroSection, HomeDevice};

    fn text_position(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<egui::Pos2> {
        shapes.iter().find_map(|clip| match &clip.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
    }

    fn click(pos: egui::Pos2) -> Vec<egui::Event> {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), press(true), press(false)]
    }

    #[test]
    fn desktop_sections_and_review_button_stay_in_place_when_a_draft_appears() {
        let ctx = egui::Context::default();
        let lang = Language::Spanish;
        let current = Page::HeadsetAudio(AstroSection::Microphone);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 680.0));
        let render = |pending, events| {
            let pages: Vec<_> = Page::for_device(HomeDevice::Headset)
                .iter()
                .map(|&page| Entry {
                    page,
                    draft: (pending && page == current).then(|| "Cambios sin aplicar".into()),
                })
                .collect();
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = egui::Panel::left("test-sidebar")
                        .exact_size(SIDEBAR_WIDTH)
                        .show(ui, |ui| {
                            sidebar_controls(ui, lang, current, &pages, pending)
                        })
                        .inner;
                },
            );
            output.textures_delta.clear();
            (output.shapes, action)
        };
        render(false, Vec::new());
        let (clean, _) = render(false, Vec::new());
        let (edited, _) = render(true, Vec::new());
        for label in [
            "Buscar ajustes…",
            "Micrófono",
            "Audio de Windows",
            "Cambios sin aplicar",
        ] {
            let initial = text_position(&clean, label).unwrap();
            assert_eq!(Some(initial), text_position(&edited, label));
        }
        let review = text_position(&edited, "Cambios sin aplicar").unwrap();
        assert!(review.y > 600.0);
        assert!(render(true, click(review)).1 == Some(Action::Drafts));
    }

    #[test]
    fn compact_navigation_at_the_minimum_width_keeps_all_shortcuts_in_one_row() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 475.0));
        assert!(compact(bounds.width()));
        assert!(!compact(1100.0));
        for lang in Language::ALL {
            for (device, current) in [
                (HomeDevice::Keyboard, Page::Rgb),
                (HomeDevice::Mouse, Page::MousePerformance),
                (
                    HomeDevice::Headset,
                    Page::HeadsetAudio(AstroSection::Microphone),
                ),
            ] {
                let context = egui::Context::default();
                let pages: Vec<_> = Page::for_device(device)
                    .iter()
                    .map(|&page| Entry { page, draft: None })
                    .collect();
                let profile_title = lang.text("Active profile", "Perfil activo");
                let mut strip = egui::Rect::NOTHING;
                let mut profile_button = None;
                let mut body_width = 0.0;
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        strip = egui::Panel::top("test-compact")
                            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)))
                            .show(ui, |ui| {
                                compact_controls(ui, lang, current, &pages, true, |ui| {
                                    if device != HomeDevice::Headset {
                                        let width = crate::home::stacked_profile_width(ui);
                                        ui.vertical(|ui| {
                                            ui.label(profile_title);
                                            let response = egui::ComboBox::from_id_salt(
                                                "test-profile",
                                            )
                                            .width(width)
                                            .truncate()
                                            .selected_text(lang.text(
                                                "Slot 5 · K70 PRO RGB TKL Default Profile 5",
                                                "Ranura 5 · K70 PRO RGB TKL Default Profile 5",
                                            ))
                                            .show_ui(ui, |_| {})
                                            .response;
                                            profile_button = Some(response.rect);
                                        });
                                    }
                                })
                            })
                            .response
                            .rect;
                        egui::CentralPanel::default()
                            .show(ui, |ui| body_width = ui.available_width());
                    },
                );
                output.textures_delta.clear();
                let locate = |label| text_position(&output.shapes, label).unwrap();
                let section = locate(current.name(lang));
                let search = locate(lang.text("Find a setting…", "Buscar ajustes…"));
                let drafts = locate(lang.text("Unapplied changes", "Cambios sin aplicar"));
                assert!(strip.height() <= 60.0);
                assert!(body_width >= 690.0);
                assert!(section.x < search.x && search.x < drafts.x && drafts.x < bounds.right());
                assert!((section.y - search.y).abs() <= 8.0 && (search.y - drafts.y).abs() <= 8.0);
                if device != HomeDevice::Headset {
                    let profile = locate(profile_title);
                    assert!(profile.x > drafts.x && strip.contains(profile));
                    let button = profile_button.unwrap();
                    assert!(button.left() > drafts.x && button.right() <= bounds.right());
                    assert!(button.width() > 185.0);
                }
            }
        }
    }

    #[test]
    fn compact_picker_opens_the_selected_device_section_and_its_draft_shortcut() {
        let context = egui::Context::default();
        let lang = Language::Spanish;
        let pages = [
            Entry {
                page: Page::Home,
                draft: None,
            },
            Entry {
                page: Page::Rgb,
                draft: Some("Cambios sin aplicar · Ranura 5".into()),
            },
        ];
        let render = |events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = compact_controls(ui, lang, Page::Home, &pages, true, |_| {});
                },
            );
            output.textures_delta.clear();
            (output.shapes, action)
        };
        let (initial, _) = render(vec![]);
        let picker = text_position(&initial, "Dispositivos").unwrap();
        render(click(picker));
        let (menu, _) = render(vec![]);
        let edit = text_position(&menu, "Iluminación RGB · borrador").unwrap();
        let (_, action) = render(click(edit));
        assert!(action == Some(Action::Open(Page::Rgb)));
        let (closed, _) = render(vec![]);
        let drafts = text_position(&closed, "Cambios sin aplicar").unwrap();
        assert!(render(click(drafts)).1 == Some(Action::Drafts));
    }
}

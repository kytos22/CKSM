use crate::{
    App, AstroSection, HomeDevice, Page, astro_editor_controls::Scalar, astro_eq_presets::EqTarget,
    keyboard, language::Language, mouse_profile_editor::MouseSection,
};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsAnchor {
    PageTop,
    SecondaryActuation,
    BasePolling,
    GamePolling,
    GameOverrides,
    GameLighting,
    GameFlashTap,
    GameActuation,
    KeyboardBrightness,
    KeyboardLighting,
    ProfileSlotSettings,
    ProfileName,
    ProfileDial,
    ProfileIndicators,
    ProfileWinLock,
    MouseDpiStages,
    MouseActiveDpi,
    MouseProfileName,
    AstroScalar(Scalar),
    HeadsetBalance,
    WindowsBalance,
    WindowsPlayback,
    WindowsRecording,
}

impl SettingsAnchor {
    fn take(self, pending: &mut Option<Self>) -> bool {
        if *pending == Some(self) {
            *pending = None;
            true
        } else {
            false
        }
    }

    pub(super) fn scroll_to(self, pending: &mut Option<Self>, response: egui::Response) {
        if self.take(pending) {
            response.scroll_to_me(Some(egui::Align::TOP));
        }
    }
}

pub(super) const SEARCH_SHORTCUT: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::K);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Page(Page),
    Section(Page, SettingsAnchor),
    Mouse(MouseSection),
    MouseOnboard(MouseSection, SettingsAnchor),
    HeadsetEq(EqTarget),
}

impl Destination {
    fn page(self) -> Page {
        match self {
            Self::Page(page) | Self::Section(page, _) => page,
            Self::Mouse(_) | Self::MouseOnboard(..) => Page::MousePerformance,
            Self::HeadsetEq(_) => Page::HeadsetAudio(AstroSection::Equalizer),
        }
    }
}

struct Setting {
    destination: Destination,
    title: [&'static str; 2],
    terms: &'static str,
}

impl Setting {
    const fn new(
        destination: Destination,
        en: &'static str,
        es: &'static str,
        terms: &'static str,
    ) -> Self {
        Self {
            destination,
            title: [en, es],
            terms,
        }
    }

    fn title(&self, lang: Language) -> &'static str {
        lang.text(self.title[0], self.title[1])
    }
}

use AstroSection::{Base, Listening, Microphone, StreamPort, WindowsAudio};
use Destination::{HeadsetEq, Mouse, MouseOnboard, Page as Open, Section};
use SettingsAnchor::{
    AstroScalar, BasePolling, GameActuation, GameFlashTap, GameLighting, GameOverrides,
    GamePolling, KeyboardBrightness, KeyboardLighting, ProfileDial, ProfileIndicators, ProfileName,
    ProfileWinLock, SecondaryActuation,
};

const KEYBOARD: &[Setting] = &[
    Setting::new(
        Open(Page::Actuation),
        "Primary actuation",
        "Actuación principal",
        "press point punto pulsación travel recorrido sensibilidad",
    ),
    Setting::new(
        Section(Page::Actuation, SecondaryActuation),
        "Secondary actuation and reset",
        "Actuación secundaria y rearme",
        "dual press release threshold primary principal primario secundario doble pulsación soltar umbral",
    ),
    Setting::new(
        Open(Page::Rapid),
        "Rapid Trigger",
        "Rapid Trigger",
        "sensitivity press release continuous sensibilidad pulsar soltar continuo",
    ),
    Setting::new(
        Open(Page::FlashTap),
        "FlashTap",
        "FlashTap",
        "socd priority prioridad first last neutral teclas",
    ),
    Setting::new(
        Section(Page::Rgb, KeyboardBrightness),
        "Keyboard brightness",
        "Brillo del teclado",
        "rgb iluminación intensidad luminosidad backlight",
    ),
    Setting::new(
        Section(Page::Rgb, KeyboardLighting),
        "Onboard RGB effects",
        "Efectos RGB guardados",
        "lighting color per-key color hex effect speed direction iluminación color por tecla efecto velocidad dirección animación backups copias layers capas magenta estático",
    ),
    Setting::new(
        Section(Page::Performance, BasePolling),
        "Base polling and Win Lock",
        "Sondeo base y bloqueo Win",
        "polling rate frecuencia tasa reporte estándar normal windows shortcuts atajos",
    ),
    Setting::new(
        Section(Page::Performance, GamePolling),
        "Game Mode polling",
        "Sondeo de Modo Juego",
        "gaming tasa frequency frecuencia hz separate rate propia",
    ),
    Setting::new(
        Section(Page::Performance, GameOverrides),
        "Game Mode overrides",
        "Ajustes de Modo Juego",
        "flash tap flashtap animation animación rgb color brillo brightness shortcuts bloqueo win",
    ),
    Setting::new(
        Section(Page::Performance, GameLighting),
        "Game Mode lighting",
        "Iluminación de Modo Juego",
        "fixed color brightness led rgb overlay color fijo brillo intensidad luz capa superpuesta modo juego",
    ),
    Setting::new(
        Section(Page::Performance, GameFlashTap),
        "Game Mode FlashTap",
        "FlashTap de Modo Juego",
        "socd priority last first neutral lighting color indicator prioridad último primero neutro color indicador",
    ),
    Setting::new(
        Section(Page::Performance, GameActuation),
        "Game Mode actuation",
        "Actuación de Modo Juego",
        "rapid trigger reset rearme secondary secundaria gaming",
    ),
    Setting::new(
        Open(Page::Mapping),
        "Key assignments",
        "Asignaciones de teclas",
        "action acción remap reasignar primary secondary principal secundaria media multimedia atajo",
    ),
    Setting::new(
        Open(Page::Profiles),
        "Onboard profiles",
        "Perfiles integrados",
        "slot onboard profile settings ranura perfil guardado interno activo activar ajustes",
    ),
    Setting::new(
        Section(Page::Profiles, ProfileName),
        "Profile name",
        "Nombre del perfil",
        "rename renombrar cambiar título etiqueta ranura slot onboard",
    ),
    Setting::new(
        Section(Page::Profiles, ProfileDial),
        "Control dial",
        "Dial de control",
        "knob wheel mode fn f12 volume volumen rueda modo orden color acción action dial indicator indicador",
    ),
    Setting::new(
        Section(Page::Profiles, ProfileIndicators),
        "Indicator colors",
        "Colores de los indicadores",
        "indicator profile indicators caps lock num lock leds color rgb indicador perfil mayúsculas bloq mayús luz",
    ),
    Setting::new(
        Section(Page::Profiles, ProfileWinLock),
        "Win Lock shortcuts",
        "Atajos del bloqueo Win",
        "alt tab alt f4 shift mayús tecla windows bloqueo configurar perfil shortcut mask máscara combinación",
    ),
];

const MOUSE: &[Setting] = &[
    Setting::new(
        Mouse(MouseSection::Sensitivity),
        "DPI and lift-off distance",
        "DPI y distancia de despegue",
        "sensitivity tracking sensor axis x y horizontal vertical sensibilidad eje lod",
    ),
    Setting::new(
        MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseDpiStages),
        "DPI Shift and default DPI stage",
        "DPI Shift y nivel inicial",
        "dpi stages alternate profile onboard stored cambio nivel alternativo niveles de dpi perfil integrado dpi predeterminado",
    ),
    Setting::new(
        MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseActiveDpi),
        "DPI in use",
        "DPI en uso",
        "active live current sensitivity use saved stage activo actual sensibilidad usar nivel guardado",
    ),
    Setting::new(
        MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseProfileName),
        "Mouse profile name",
        "Nombre del perfil del ratón",
        "rename renombrar title título label etiqueta slot ranura onboard integrado",
    ),
    Setting::new(
        Mouse(MouseSection::Polling),
        "Mouse polling rate",
        "Frecuencia de sondeo del ratón",
        "hz report rate lightspeed cable usb polling tasa reporte",
    ),
    Setting::new(
        Mouse(MouseSection::Tracking),
        "Angle snapping and Bunny Hopping",
        "Rectificación de trayectoria y Bunny Hopping",
        "tracking scroll wheel desplazamiento rueda corrección ángulo",
    ),
    Setting::new(
        Mouse(MouseSection::Power),
        "Power and sleep",
        "Energía y reposo",
        "idle timer standby sleep power off apagado suspensión inactividad temporizador",
    ),
    Setting::new(
        Open(Page::MouseButtons),
        "Button assignments",
        "Asignaciones de botones",
        "g-shift remap keyboard shortcut disabled reasignar atajo clic desactivado",
    ),
    Setting::new(
        Open(Page::MouseDeviceSettings),
        "Switches and surface",
        "Interruptores y superficie",
        "lightforce optical hybrid cristal vidrio glass switch óptico híbrido",
    ),
    Setting::new(
        Open(Page::MouseProfiles),
        "Onboard profiles and backups",
        "Perfiles integrados y copias",
        "enable disable restore recovery memory activar desactivar restaurar ranura memoria",
    ),
];

const HEADSET: &[Setting] = &[
    Setting::new(
        Section(Page::HeadsetAudio(Listening), AstroScalar(Scalar::Volume)),
        "Headset volume",
        "Volumen de auriculares",
        "listening output hardware wheel escucha salida rueda volumen físico",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(Listening),
            SettingsAnchor::HeadsetBalance,
        ),
        "Headset game and voice balance",
        "Balance de juego y voz del auricular",
        "hardware chat mix mixing earcup headset físico mezcla botones derecho",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(Microphone),
            AstroScalar(Scalar::NoiseGate),
        ),
        "Noise gate",
        "Puerta de ruido",
        "microphone mic headset suppression tournament night home supresión micrófono torneo noche casa",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(Microphone),
            AstroScalar(Scalar::Sidetone),
        ),
        "Sidetone",
        "Retorno del micrófono",
        "headset microphone mic monitoring feedback hear myself auricular monitorización escuchar propia voz",
    ),
    Setting::new(
        Open(Page::HeadsetAudio(Microphone)),
        "Microphone and noise gate",
        "Micrófono y puerta de ruido",
        "sidetone mic monitoring noise suppression boom mute input retorno monitorización brazo silencio entrada",
    ),
    Setting::new(
        HeadsetEq(EqTarget::Headphones),
        "Headphone equalizer",
        "Ecualizador de auriculares",
        "headphones listening playback presets band gain frequency eq q quality banda frecuencia ganancia curva filtros factor calidad escucha ecualización",
    ),
    Setting::new(
        HeadsetEq(EqTarget::Microphone),
        "Microphone equalizer",
        "Ecualizador del micrófono",
        "mic presets band gain frequency eq q quality banda frecuencia ganancia curva filtros factor calidad",
    ),
    Setting::new(
        Open(Page::HeadsetAudio(StreamPort)),
        "StreamPort mixer",
        "Mezclador StreamPort",
        "stream out output level gain source streams game voice bluetooth microphone mute salida nivel ganancia fuente micrófono silenciar",
    ),
    Setting::new(
        Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Brightness)),
        "Base brightness",
        "Brillo de la base",
        "station dock led luminosidad intensidad luz",
    ),
    Setting::new(
        Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Sleep)),
        "Automatic sleep",
        "Suspensión automática",
        "base power timer idle timeout standby inactividad reposo temporizador apagado",
    ),
    Setting::new(
        Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Alerts)),
        "Alert sounds",
        "Avisos sonoros",
        "base beep sounds alerts tonos sonidos alertas pitido",
    ),
    Setting::new(
        Open(Page::HeadsetAudio(WindowsAudio)),
        "Windows audio levels",
        "Volumen de audio de Windows",
        "endpoint playback recording capture windows mute grabación reproducción captura silencio",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(WindowsAudio),
            SettingsAnchor::WindowsBalance,
        ),
        "Windows game and voice balance",
        "Balance de juego y voz de Windows",
        "chat mix audio balance mixture mixing mezcla chat",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(WindowsAudio),
            SettingsAnchor::WindowsPlayback,
        ),
        "Windows playback",
        "Reproducción de Windows",
        "game voice balance volume output windows mute juego voz salida mezcla volumen silencio",
    ),
    Setting::new(
        Section(
            Page::HeadsetAudio(WindowsAudio),
            SettingsAnchor::WindowsRecording,
        ),
        "Windows recording",
        "Grabación de Windows",
        "stream out microphone input capture level gain windows mute micrófono entrada captura nivel ganancia silencio",
    ),
];

fn settings_for(device: HomeDevice) -> &'static [Setting] {
    match device {
        HomeDevice::Keyboard => KEYBOARD,
        HomeDevice::Mouse => MOUSE,
        HomeDevice::Headset => HEADSET,
    }
}

#[derive(Clone, Copy)]
struct SearchDevice {
    device: HomeDevice,
    name: &'static str,
    connected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SearchTarget {
    device: HomeDevice,
    destination: Destination,
}

struct Match {
    device: SearchDevice,
    setting: &'static Setting,
}

impl Match {
    fn target(&self) -> SearchTarget {
        SearchTarget {
            device: self.device.device,
            destination: self.setting.destination,
        }
    }

    fn label(&self, lang: Language) -> String {
        let destination = self.setting.destination.page().name(lang);
        let status = if self.device.connected {
            ""
        } else {
            lang.text(" · Unavailable", " · No disponible")
        };
        format!(
            "{}\n{} · {destination}{status}",
            self.setting.title(lang),
            self.device.name
        )
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn matches_word(word: &str, term: &str) -> bool {
    word == term || term.chars().count() > 1 && word.starts_with(term)
}

fn results(
    devices: &[SearchDevice],
    current: HomeDevice,
    lang: Language,
    query: &str,
) -> Vec<Match> {
    let query = keyboard::search_text(query);
    let terms: Vec<_> = words(&query)
        .filter(|word| {
            !matches!(
                *word,
                "a" | "an"
                    | "and"
                    | "change"
                    | "edit"
                    | "for"
                    | "how"
                    | "in"
                    | "of"
                    | "the"
                    | "to"
                    | "with"
                    | "ajustar"
                    | "cambiar"
                    | "como"
                    | "de"
                    | "del"
                    | "editar"
                    | "el"
                    | "en"
                    | "la"
                    | "las"
                    | "los"
                    | "para"
                    | "un"
                    | "una"
                    | "y"
            )
        })
        .collect();
    let mut matches = Vec::new();
    for &device in devices {
        let aliases = match device.device {
            HomeDevice::Keyboard => "keyboard teclado corsair k70",
            HomeDevice::Mouse => "mouse ratón raton logitech superlight",
            HomeDevice::Headset => "headset headphones auriculares cascos astro a50 logitech",
        };
        for setting in settings_for(device.device) {
            let title = keyboard::search_text(setting.title(lang));
            let title_words: Vec<_> = words(&title).collect();
            let full = keyboard::search_text(&format!(
                "{} {} {} {} {} {} {aliases}",
                setting.title[0],
                setting.title[1],
                setting.destination.page().name(Language::English),
                setting.destination.page().name(Language::Spanish),
                setting.terms,
                device.name,
            ));
            let full_words: Vec<_> = words(&full).collect();
            if !terms
                .iter()
                .all(|term| full_words.iter().any(|word| matches_word(word, term)))
            {
                continue;
            }
            let title_terms = terms
                .iter()
                .filter(|term| title_words.iter().any(|word| matches_word(word, term)))
                .count();
            let exact_terms = terms
                .iter()
                .filter(|term| title_words.contains(term))
                .count();
            let rank = (
                title_words == terms,
                exact_terms,
                title_terms,
                device.device == current,
                device.connected,
            );
            matches.push((Match { device, setting }, rank));
        }
    }
    matches.sort_by_key(|(_, rank)| std::cmp::Reverse(*rank));
    matches.into_iter().map(|(result, _)| result).collect()
}

#[derive(Default)]
pub(super) struct SettingsSearch {
    open: bool,
    focus: bool,
    query: String,
    selected: usize,
}

impl SettingsSearch {
    pub(super) fn open(&mut self) {
        self.open = true;
        self.focus = true;
        self.query.clear();
        self.selected = 0;
    }

    fn show(
        &mut self,
        ctx: &egui::Context,
        lang: Language,
        devices: &[SearchDevice],
        current: HomeDevice,
    ) -> Option<SearchTarget> {
        if !self.open {
            return None;
        }
        let modal = egui::Modal::new(egui::Id::unique("find-device-settings")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
            let heading = ui.heading(lang.text("Find a setting", "Buscar ajustes"));
            ui.add_space(6.0);
            let query_id = ui.make_persistent_id("settings-query");
            let (enter, next, previous) = if ui.memory(|memory| memory.has_focus(query_id)) {
                ui.input_mut(|input| {
                    (
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    )
                })
            } else {
                (false, false, false)
            };
            let search = ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id(query_id)
                        .hint_text(lang.text(
                            "Search by setting or device",
                            "Busca por ajuste o dispositivo",
                        ))
                        .desired_width(ui.available_width())
                        .char_limit(96),
                )
                .labelled_by(heading.id);
            if std::mem::take(&mut self.focus) {
                search.request_focus();
            }
            let matches = results(devices, current, lang, &self.query);
            let reset_results = search.changed();
            if reset_results {
                self.selected = 0;
            }
            if next {
                self.selected = self.selected.saturating_add(1);
            } else if previous {
                self.selected = self.selected.saturating_sub(1);
            }
            self.selected = self.selected.min(matches.len().saturating_sub(1));
            if enter && let Some(item) = matches.get(self.selected) {
                return (Some(item.target()), false);
            }
            let mut selected = None;
            ui.add_space(6.0);
            let list_height = (ctx.content_rect().height() - 200.0).clamp(100.0, 350.0);
            egui::ScrollArea::vertical()
                .max_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if matches.is_empty() {
                        ui.weak(lang.text("No matching settings", "No hay ajustes que coincidan"));
                    }
                    for (index, item) in matches.iter().enumerate() {
                        let label = item.label(lang);
                        let response = ui
                            .add_sized(
                                [ui.available_width(), 43.0],
                                egui::Button::selectable(index == self.selected, "")
                                    .left_text(&label)
                                    .wrap(),
                            )
                            .accessible_name(label.replace('\n', " · "));
                        if index == self.selected && (next || previous || reset_results) {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        if response.clicked() {
                            selected = Some(item.target());
                        }
                    }
                });
            ui.add_space(6.0);
            let close = ui.button(lang.text("Close", "Cerrar")).clicked();
            (selected, close)
        });
        let (destination, close) = modal.inner;
        if destination.is_some() || close || modal.should_close() {
            self.open = false;
        }
        destination
    }

    pub(super) fn close(&mut self) {
        self.open = false;
    }
}

impl App {
    pub(super) fn poll_settings_shortcut(&mut self, ctx: &egui::Context) {
        if self.add_device_open
            || self.draft_dialog.is_open()
            || self.settings_search.open
            || self.file_action.is_some()
            || ctx.memory(|memory| memory.top_modal_layer().is_some())
            || egui::Popup::is_any_open(ctx)
            || !HomeDevice::ALL
                .into_iter()
                .any(|device| self.is_registered(device))
        {
            return;
        }
        if ctx.input_mut(|input| input.consume_shortcut(&SEARCH_SHORTCUT)) {
            self.settings_search.open();
        }
    }

    pub(super) fn settings_search_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_search.open {
            return;
        }
        let devices: Vec<_> = HomeDevice::ALL
            .into_iter()
            .filter(|&device| self.is_registered(device))
            .map(|device| SearchDevice {
                device,
                name: self.device_name(device),
                connected: device.kind().map_or_else(
                    || self.control_present(),
                    |kind| self.peripherals.connected(kind),
                ),
            })
            .collect();
        if devices.is_empty() {
            self.settings_search.close();
            return;
        }
        if let Some(target) =
            self.settings_search
                .show(ctx, self.language, &devices, self.home_device)
        {
            self.select_device(target.device);
            let destination = target.destination;
            self.select_page(destination.page());
            self.settings_anchor = Some(match destination {
                Destination::Page(_) => SettingsAnchor::PageTop,
                Destination::Section(_, anchor) => anchor,
                Destination::Mouse(section) => {
                    self.peripheral_editors.open_mouse_section(section);
                    SettingsAnchor::PageTop
                }
                Destination::MouseOnboard(section, anchor) => {
                    if anchor == SettingsAnchor::MouseActiveDpi {
                        self.select_mouse_edit_profile(None);
                    }
                    self.peripheral_editors.open_mouse_section(section);
                    self.peripheral_editors
                        .open_mouse_draft(crate::peripheral_editor::MouseDraftContext::Onboard);
                    anchor
                }
                Destination::HeadsetEq(target) => {
                    self.peripheral_editors.open_headset_equalizer(target);
                    SettingsAnchor::PageTop
                }
            });
            ctx.request_repaint();
        }
    }

    pub(super) fn take_settings_anchor(&mut self, anchor: SettingsAnchor) -> bool {
        anchor.take(&mut self.settings_anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYBOARD_DEVICE: SearchDevice = SearchDevice {
        device: HomeDevice::Keyboard,
        name: "K70 PRO TKL",
        connected: true,
    };
    const MOUSE_DEVICE: SearchDevice = SearchDevice {
        device: HomeDevice::Mouse,
        name: "PRO X SUPERLIGHT 2",
        connected: true,
    };
    const HEADSET_DEVICE: SearchDevice = SearchDevice {
        device: HomeDevice::Headset,
        name: "ASTRO A50 (Gen 5)",
        connected: false,
    };

    #[test]
    fn search_ranks_localized_settings_within_the_registered_devices() {
        for (device, lang, query, expected) in [
            (
                KEYBOARD_DEVICE,
                Language::Spanish,
                "sondeo modo juego",
                Section(Page::Performance, GamePolling),
            ),
            (
                KEYBOARD_DEVICE,
                Language::English,
                "secondary reset",
                Section(Page::Actuation, SecondaryActuation),
            ),
            (
                MOUSE_DEVICE,
                Language::Spanish,
                "despegue",
                Mouse(MouseSection::Sensitivity),
            ),
            (
                MOUSE_DEVICE,
                Language::Spanish,
                "DPI Shift",
                MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseDpiStages),
            ),
            (
                MOUSE_DEVICE,
                Language::English,
                "idle timer",
                Mouse(MouseSection::Power),
            ),
            (
                HEADSET_DEVICE,
                Language::Spanish,
                "ruido microfono",
                Open(Page::HeadsetAudio(Microphone)),
            ),
            (
                HEADSET_DEVICE,
                Language::English,
                "windows volume",
                Open(Page::HeadsetAudio(WindowsAudio)),
            ),
            (
                HEADSET_DEVICE,
                Language::Spanish,
                "balance juego voz auricular",
                Section(
                    Page::HeadsetAudio(Listening),
                    SettingsAnchor::HeadsetBalance,
                ),
            ),
            (
                HEADSET_DEVICE,
                Language::Spanish,
                "balance juego voz windows",
                Section(
                    Page::HeadsetAudio(WindowsAudio),
                    SettingsAnchor::WindowsBalance,
                ),
            ),
            (
                HEADSET_DEVICE,
                Language::Spanish,
                "avisos sonoros",
                Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Alerts)),
            ),
        ] {
            let found = results(&[device], device.device, lang, query);
            assert!(
                found
                    .first()
                    .is_some_and(|matches| matches.target().destination == expected),
                "{query}"
            );
            assert!(found.iter().all(|matches| {
                Page::for_device(device.device).contains(&matches.target().destination.page())
            }));
        }
        assert!(
            results(
                &[HEADSET_DEVICE],
                HomeDevice::Headset,
                Language::Spanish,
                "rf cuántica"
            )
            .is_empty()
        );
        assert!(
            results(
                &[KEYBOARD_DEVICE],
                HomeDevice::Keyboard,
                Language::English,
                "StreamPort"
            )
            .is_empty()
        );
    }

    #[test]
    fn cross_device_search_matches_model_names_and_can_target_an_unavailable_peripheral() {
        let all = [KEYBOARD_DEVICE, MOUSE_DEVICE, HEADSET_DEVICE];
        let current = HomeDevice::Keyboard;
        let lang = Language::Spanish;
        let blank = results(&all, HomeDevice::Mouse, lang, "");
        assert!(
            blank
                .first()
                .is_some_and(|item| item.target().device == HomeDevice::Mouse)
        );
        for (query, expected_device, destination) in [
            (
                "a50 ecualizador micrófono",
                HomeDevice::Headset,
                HeadsetEq(EqTarget::Microphone),
            ),
            (
                "sondeo superlight",
                HomeDevice::Mouse,
                Mouse(MouseSection::Polling),
            ),
            (
                "k70 animación rgb",
                HomeDevice::Keyboard,
                Section(Page::Rgb, KeyboardLighting),
            ),
            (
                "brillo del teclado k70",
                HomeDevice::Keyboard,
                Section(Page::Rgb, KeyboardBrightness),
            ),
        ] {
            let found = results(&all, current, lang, query);
            let first = found.first().unwrap_or_else(|| panic!("Missing {query}"));
            assert!(
                first.target().device == expected_device
                    && first.target().destination == destination,
                "{query}"
            );
            if expected_device == HomeDevice::Headset {
                assert!(
                    first
                        .label(lang)
                        .ends_with("ASTRO A50 (Gen 5) · Ecualización · No disponible")
                );
            }
        }
    }

    #[test]
    fn natural_phrases_and_shortcuts_lead_to_the_intended_control() {
        let all = [KEYBOARD_DEVICE, MOUSE_DEVICE, HEADSET_DEVICE];
        for (lang, query, expected) in [
            (
                Language::Spanish,
                "cómo cambiar el brillo de la base A50",
                Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Brightness)),
            ),
            (
                Language::Spanish,
                "cambiar el nombre del perfil K70",
                Section(Page::Profiles, ProfileName),
            ),
            (
                Language::Spanish,
                "color del dial (Fn + F12)",
                Section(Page::Profiles, ProfileDial),
            ),
            (
                Language::Spanish,
                "color de Bloq. Mayús",
                Section(Page::Profiles, ProfileIndicators),
            ),
            (
                Language::English,
                "K70 Alt+F4",
                Section(Page::Profiles, ProfileWinLock),
            ),
            (
                Language::English,
                "change the base polling rate",
                Section(Page::Performance, BasePolling),
            ),
            (
                Language::English,
                "A50 noise-gate",
                Section(
                    Page::HeadsetAudio(Microphone),
                    AstroScalar(Scalar::NoiseGate),
                ),
            ),
            (
                Language::Spanish,
                "puerta de ruido A50",
                Section(
                    Page::HeadsetAudio(Microphone),
                    AstroScalar(Scalar::NoiseGate),
                ),
            ),
            (
                Language::English,
                "A50 sidetone",
                Section(
                    Page::HeadsetAudio(Microphone),
                    AstroScalar(Scalar::Sidetone),
                ),
            ),
            (
                Language::Spanish,
                "avisos sonoros A50",
                Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Alerts)),
            ),
            (
                Language::English,
                "A50 automatic sleep",
                Section(Page::HeadsetAudio(Base), AstroScalar(Scalar::Sleep)),
            ),
            (
                Language::Spanish,
                "balance juego y voz de Windows",
                Section(
                    Page::HeadsetAudio(WindowsAudio),
                    SettingsAnchor::WindowsBalance,
                ),
            ),
            (
                Language::Spanish,
                "rearme secundario K70",
                Section(Page::Actuation, SecondaryActuation),
            ),
            (
                Language::English,
                "Superlight Bunny Hopping",
                Mouse(MouseSection::Tracking),
            ),
            (
                Language::Spanish,
                "renombrar un perfil del Superlight",
                MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseProfileName),
            ),
            (
                Language::English,
                "use saved DPI stage",
                MouseOnboard(MouseSection::Sensitivity, SettingsAnchor::MouseActiveDpi),
            ),
            (
                Language::Spanish,
                "prioridad FlashTap modo juego",
                Section(Page::Performance, GameFlashTap),
            ),
            (
                Language::Spanish,
                "color fijo modo juego",
                Section(Page::Performance, GameLighting),
            ),
            (
                Language::Spanish,
                "grabación de Stream Out en Windows",
                Section(
                    Page::HeadsetAudio(WindowsAudio),
                    SettingsAnchor::WindowsRecording,
                ),
            ),
            (
                Language::English,
                "Q factor for the A50 mic",
                HeadsetEq(EqTarget::Microphone),
            ),
            (
                Language::Spanish,
                "Superlight, DPI X/Y",
                Mouse(MouseSection::Sensitivity),
            ),
        ] {
            let found = results(&all, HomeDevice::Keyboard, lang, query);
            assert!(
                found
                    .first()
                    .is_some_and(|item| item.target().destination == expected),
                "{query}: {:?}",
                found.first().map(|item| item.label(lang))
            );
        }
    }

    #[test]
    fn dialog_accepts_a_typed_query_and_opens_the_first_matching_section() {
        let ctx = egui::Context::default();
        let mut search = SettingsSearch {
            open: true,
            focus: true,
            ..Default::default()
        };
        let mut render = |events| {
            let mut selected = None;
            let mut rendered = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 475.0),
                    )),
                    events,
                    ..Default::default()
                },
                |_| {
                    selected = search.show(
                        &ctx,
                        Language::Spanish,
                        &[KEYBOARD_DEVICE, MOUSE_DEVICE, HEADSET_DEVICE],
                        HomeDevice::Keyboard,
                    );
                },
            );
            rendered.textures_delta.clear();
            (rendered, selected)
        };
        render(Vec::new());
        let (unfiltered, _) = render(Vec::new());
        let (filtered, selected) = render(vec![egui::Event::Text("despegue".into())]);
        assert!(selected.is_none());
        let (settled, _) = render(Vec::new());
        let heading_position = |output: &egui::FullOutput| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == "Buscar ajustes" => Some(text.pos),
                _ => None,
            })
        };
        assert_eq!(heading_position(&unfiltered), heading_position(&settled));
        assert!(heading_position(&settled).is_some());
        assert!(filtered.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text)
                if text.galley.text() == "DPI y distancia de despegue\nPRO X SUPERLIGHT 2 · Rendimiento")
        }));
        let (_, selected) = render(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(
            selected.is_some_and(|target| target.device == HomeDevice::Mouse
                && target.destination == Mouse(MouseSection::Sensitivity))
        );
        assert!(render(Vec::new()).1.is_none());
    }

    #[test]
    fn arrow_keys_select_an_exact_equalizer_before_opening_it() {
        let ctx = egui::Context::default();
        let mut search = SettingsSearch::default();
        search.open();
        let mut render = |events| {
            let mut selected = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |_| {
                    selected = search.show(
                        &ctx,
                        Language::English,
                        &[HEADSET_DEVICE],
                        HomeDevice::Keyboard,
                    )
                },
            );
            output.textures_delta.clear();
            selected
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![]);
        render(vec![egui::Event::Text("equalizer".into())]);
        assert!(render(vec![key(egui::Key::ArrowDown)]).is_none());
        assert!(
            render(vec![key(egui::Key::Enter)])
                .is_some_and(|target| target.device == HomeDevice::Headset
                    && target.destination == HeadsetEq(EqTarget::Microphone))
        );
    }
}

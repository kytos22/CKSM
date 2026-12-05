use crate::{
    App, AstroSection, Page, astro_editor_controls,
    draft_review::review_field,
    language::Language,
    mouse_profile_editor::{MouseSection, ProfileDrafts, active_dpi},
    mouse_profile_recovery::ProfileRecovery,
    performance_ui::settings_card,
    peripherals::{
        DeviceKind, EditableSettings, Inventory, LightforceMode, MouseDeviceModes, MouseDpiRange,
        MouseEdit, MouseLiftOff, MouseProfileRecoverySnapshot, MouseSensor, MouseSensorValue,
        MouseSettings, MouseSoftwareChange, PeripheralEdit, RegisteredPeripheral,
        RegisteredSettings, SettingsScope, SurfaceMode,
    },
    settings_search::SettingsAnchor,
    worker::Command,
};
use eframe::egui;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct PeripheralEditors {
    settings: BTreeMap<DeviceKind, RegisteredSettings>,
    read_errors: BTreeMap<DeviceKind, String>,
    feedback: BTreeMap<DeviceKind, Result<(), String>>,
    awaiting_readback: BTreeSet<DeviceKind>,
    pending_macro_write: Option<(RegisteredPeripheral, u16)>,
    mouse: MouseDrafts,
    astro: astro_editor_controls::AstroDrafts,
}

impl PeripheralEditors {
    pub(super) fn open_headset_equalizer(&mut self, target: crate::astro_eq_presets::EqTarget) {
        self.astro.select_equalizer(target);
    }

    pub(super) fn open_mouse_section(&mut self, section: MouseSection) {
        self.mouse.performance = section;
    }

    pub(super) fn open_mouse_draft(&mut self, context: MouseDraftContext) {
        self.mouse.draft_context = Some(context);
    }

    pub(super) fn leave_mouse_draft(&mut self) {
        self.mouse.draft_context = None;
        for draft in &mut self.mouse.software {
            draft.review_open = false;
        }
    }

    pub(super) fn reconcile_devices(&mut self, previous: &Inventory, current: &Inventory) {
        for kind in [DeviceKind::Mouse, DeviceKind::Headset] {
            if previous.registered(kind) != current.registered(kind) {
                self.clear_reading(kind);
                self.feedback.remove(&kind);
                match kind {
                    DeviceKind::Mouse => {
                        self.mouse = MouseDrafts::default();
                        self.pending_macro_write = None;
                    }
                    DeviceKind::Headset => {
                        self.astro = astro_editor_controls::AstroDrafts::default()
                    }
                }
            } else if !current.connected(kind) {
                self.clear_reading(kind);
            }
        }
    }

    pub(super) fn read_result(
        &mut self,
        scope: SettingsScope,
        device: Option<&RegisteredPeripheral>,
        result: Result<RegisteredSettings, String>,
    ) {
        let kind = scope.kind();
        match result {
            Ok(settings) if Some(&settings.device) == device && settings.scope == scope => {
                match &settings.values {
                    EditableSettings::Headset(values) => self.astro.reconcile_readings(values),
                    EditableSettings::Mouse(values) => self.mouse.reconcile_readings(values),
                }
                self.settings.insert(kind, settings);
                self.read_errors.remove(&kind);
                self.awaiting_readback.remove(&kind);
            }
            Ok(_) => {}
            Err(error) => {
                self.awaiting_readback.insert(kind);
                self.read_errors.insert(kind, error);
            }
        }
    }

    pub(super) fn enter_headset_section(&mut self) {
        self.read_errors.remove(&DeviceKind::Headset);
        self.feedback.remove(&DeviceKind::Headset);
    }

    pub(super) fn pending_for_page(&self, page: Page) -> (bool, Vec<u16>) {
        match page {
            Page::HeadsetAudio(section) => (self.astro.has_pending(section), Vec::new()),
            Page::MouseDeviceSettings => (self.mouse.device_modes.is_some(), Vec::new()),
            Page::MousePerformance => (
                self.mouse
                    .software
                    .iter()
                    .any(|drafts| drafts.pending_count() > 0),
                self.mouse.profiles.slots_with_drafts(false),
            ),
            Page::MouseButtons => (false, self.mouse.profiles.slots_with_drafts(true)),
            _ => (false, Vec::new()),
        }
    }

    pub(super) fn mouse_software_drafts(&self) -> impl Iterator<Item = (MouseSection, bool)> + '_ {
        [true, false].into_iter().flat_map(move |wireless| {
            MouseSection::PERFORMANCE
                .into_iter()
                .filter(move |&section| {
                    self.mouse.software[usize::from(wireless)].has_section(section)
                })
                .map(move |section| (section, wireless))
        })
    }

    pub(super) fn mouse_onboard_drafts(&self) -> &ProfileDrafts {
        &self.mouse.profiles
    }

    pub(super) fn headset_drafts(&self) -> &astro_editor_controls::AstroDrafts {
        &self.astro
    }

    pub(super) fn edit_result(&mut self, kind: DeviceKind, result: Result<(), String>) {
        self.require_readback(kind);
        self.feedback.insert(kind, result);
    }

    pub(super) fn macro_write_finished(&mut self, device: &RegisteredPeripheral, verified: bool) {
        if self
            .pending_macro_write
            .as_ref()
            .is_some_and(|(expected, _)| expected == device)
            && let Some((_, slot)) = self.pending_macro_write.take()
            && verified
        {
            self.mouse.profiles.write_confirmed(slot);
        }
    }

    pub(super) fn refresh_mouse_profile(&mut self) {
        self.clear_reading(DeviceKind::Mouse);
        self.feedback.remove(&DeviceKind::Mouse);
    }

    pub(super) fn mouse_active_profile_changed(&mut self) {
        self.require_readback(DeviceKind::Mouse);
        self.feedback.remove(&DeviceKind::Mouse);
    }

    fn clear_reading(&mut self, kind: DeviceKind) {
        self.settings.remove(&kind);
        self.read_errors.remove(&kind);
        self.awaiting_readback.remove(&kind);
    }

    fn require_readback(&mut self, kind: DeviceKind) {
        self.read_errors.remove(&kind);
        self.awaiting_readback.insert(kind);
    }

    fn reading_allows_edit(&self, kind: DeviceKind) -> bool {
        !self.awaiting_readback.contains(&kind) && !self.read_errors.contains_key(&kind)
    }

    fn activity(
        &self,
        kind: DeviceKind,
        applying: bool,
        reading: bool,
        has_values: bool,
    ) -> EditorActivity {
        if applying {
            return EditorActivity::Applying;
        }
        if self.read_errors.contains_key(&kind) && !reading {
            return EditorActivity::Failed { has_values };
        }
        if self.awaiting_readback.contains(&kind) || (reading && !has_values) {
            return EditorActivity::ReadingBack { has_values };
        }
        EditorActivity::Idle
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorActivity {
    Idle,
    Applying,
    ReadingBack { has_values: bool },
    Failed { has_values: bool },
}

impl EditorActivity {
    fn show(self, ui: &mut egui::Ui, lang: Language) {
        let label = match self {
            Self::Idle | Self::Failed { has_values: false } => return,
            Self::Applying => lang.text("Applying settings…", "Aplicando ajustes…"),
            Self::ReadingBack { has_values: true } => lang.text(
                "Updating settings · last confirmed values",
                "Actualizando ajustes · últimos valores confirmados",
            ),
            Self::ReadingBack { has_values: false } => {
                lang.text("Reading settings…", "Leyendo ajustes…")
            }
            Self::Failed { has_values: true } => lang.text(
                "Showing last confirmed values",
                "Mostrando los últimos valores confirmados",
            ),
        };
        if matches!(self, Self::Applying | Self::ReadingBack { .. }) {
            ui.spinner();
        }
        ui.weak(label);
    }
}

impl App {
    fn peripheral_settings_editable(&self, kind: DeviceKind) -> bool {
        self.peripherals.connected(kind)
            && self.peripheral_pending.is_none()
            && self.peripheral_editors.reading_allows_edit(kind)
    }

    fn peripheral_editor_activity(&self, kind: DeviceKind) -> EditorActivity {
        let scope = self.settings_scope();
        let has_values = self
            .peripheral_editors
            .settings
            .get(&kind)
            .is_some_and(|settings| {
                Some(settings.scope) == scope
                    && self.peripherals.registered(kind) == Some(&settings.device)
            });
        self.peripheral_editors.activity(
            kind,
            self.peripheral_pending == Some(kind),
            scope.is_some() && self.editor_read_pending == scope,
            has_values,
        )
    }

    pub(super) fn mouse_profile_selector(&mut self, ui: &mut egui::Ui) {
        let Some(profiles) = self.mouse_profiles.as_ref() else {
            return;
        };
        if !self.peripherals.supports_mouse_profile_editing() {
            return;
        }
        let mut slots: Vec<_> = profiles
            .user_slots()
            .chain(
                self.mouse_profile_memory
                    .as_ref()
                    .filter(|_| self.mouse_profile_memory_confirmed)
                    .and_then(|memory| memory.user.as_deref())
                    .into_iter()
                    .flatten()
                    .filter(|slot| slot.settings.is_some())
                    .map(|slot| slot.sector),
            )
            .collect();
        slots.sort_unstable();
        slots.dedup();
        if slots.is_empty() && self.mouse_edit_sector.is_none() {
            return;
        }
        let lang = self.language;
        let slot_name = |slot| {
            let name = self.mouse_profile_label(slot);
            if self.peripheral_editors.mouse.profiles.has_draft(slot) {
                format!("{} · {name}", lang.text("Draft", "Borrador"))
            } else {
                name
            }
        };
        let selected_text = self.mouse_edit_sector.map_or_else(
            || {
                format!(
                    "{} · {}",
                    lang.text("Following", "Siguiendo"),
                    slot_name(profiles.active)
                )
            },
            slot_name,
        );
        let mut target = self.mouse_edit_sector;
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Profile to edit", "Perfil que editar"));
            ui.add_enabled_ui(
                self.peripherals.connected(DeviceKind::Mouse) && self.peripheral_pending.is_none(),
                |ui| {
                    egui::ComboBox::from_id_salt("mouse-edit-profile")
                        .width(230.0)
                        .truncate()
                        .selected_text(&selected_text)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut target,
                                None,
                                lang.text("Follow active profile", "Seguir el perfil activo"),
                            );
                            for slot in slots {
                                ui.selectable_value(&mut target, Some(slot), slot_name(slot));
                            }
                        })
                        .response
                        .labelled_by(label.id)
                        .on_hover_text(format!(
                            "{selected_text}\n{}",
                            lang.text(
                                "Choose the slot that will receive your changes.",
                                "Elige la ranura que recibirá los cambios.",
                            )
                        ));
                },
            );
        });
        if target != self.mouse_edit_sector {
            self.select_mouse_edit_profile(target);
            ui.ctx().request_repaint();
        }
    }

    fn mouse_editor_profile_actions(&mut self, ui: &mut egui::Ui) {
        let Some((profiles, slot)) = self.mouse_profiles.as_ref().zip(self.mouse_edit_sector)
        else {
            return;
        };
        if slot == profiles.active
            || !matches!(self.page, Page::MousePerformance | Page::MouseButtons)
        {
            return;
        }
        let lang = self.language;
        let can_follow = self.page == Page::MousePerformance
            && self.peripheral_editors.mouse.performance == MouseSection::Sensitivity
            && profiles.user_slots().any(|slot| slot == profiles.active);
        let can_choose =
            self.peripherals.connected(DeviceKind::Mouse) && self.peripheral_pending.is_none();
        let unavailable = !profiles.available.contains(&slot);
        if !can_follow && !unavailable {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if can_follow
                && ui
                    .add_enabled(
                        can_choose,
                        egui::Button::new(
                            lang.text("Follow active profile", "Seguir el perfil activo"),
                        ),
                    )
                    .clicked()
            {
                self.select_mouse_edit_profile(None);
                ui.ctx().request_repaint();
            } else if unavailable
                && ui
                    .add_enabled(
                        can_choose && self.verified_mouse_slot(slot).is_some(),
                        egui::Button::new(format!(
                            "{} {slot}",
                            lang.text("Enable slot", "Habilitar ranura")
                        )),
                    )
                    .on_hover_text(lang.text(
                        "Adds this slot to Active profile and keeps the current profile in use.",
                        "Añade esta ranura a Perfil activo y mantiene el perfil en uso.",
                    ))
                    .clicked()
            {
                self.change_mouse_slot_availability(slot);
            }
        });
    }

    pub(super) fn verified_mouse_slot(&self, slot: u16) -> Option<&MouseProfileRecoverySnapshot> {
        let kind = DeviceKind::Mouse;
        let settings = self.peripheral_editors.settings.get(&kind)?;
        if !matches!(
            settings.scope,
            SettingsScope::Mouse(Some(target)) | SettingsScope::MouseButtons(Some(target))
                if target == slot
        ) || self.peripherals.registered(kind) != Some(&settings.device)
            || !self.peripheral_settings_editable(kind)
        {
            return None;
        }
        let EditableSettings::Mouse(values) = &settings.values else {
            return None;
        };
        let profile = values.profile_recovery.as_ref()?;
        (profile.sector == slot && profile.values.is_some()).then_some(profile)
    }

    pub(super) fn change_mouse_slot_availability(&mut self, slot: u16) {
        let kind = DeviceKind::Mouse;
        let Some(profiles) = self
            .mouse_profiles
            .as_ref()
            .filter(|profiles| profiles.active != slot)
        else {
            return;
        };
        let Some((expected, device)) = self
            .verified_mouse_slot(slot)
            .zip(self.peripherals.registered(kind))
        else {
            return;
        };
        let edit = MouseEdit::SetProfileEnabled {
            expected_active: profiles.active,
            expected: Box::new(expected.clone()),
            enabled: !profiles.available.contains(&slot),
        };
        self.submit_peripheral_edit(
            kind,
            Command::ApplyPeripheralEdit(device.clone(), PeripheralEdit::Mouse(edit)),
        );
    }

    pub(super) fn select_mouse_edit_profile(&mut self, target: Option<u16>) {
        if target != self.mouse_edit_sector {
            self.mouse_edit_sector = target;
            self.peripheral_editors.refresh_mouse_profile();
            self.next_device_read = None;
        }
    }

    pub(super) fn mouse_profile_recovery(&mut self, ui: &mut egui::Ui) {
        let kind = DeviceKind::Mouse;
        if !self.peripherals.connected(kind) {
            return;
        }
        let lang = self.language;
        if let Some(result) = self.peripheral_editors.feedback.get(&kind) {
            match result {
                Ok(()) => ui.label(lang.text(
                    "Change applied and verified.",
                    "Cambio aplicado y verificado.",
                )),
                Err(error) => ui.colored_label(ui.visuals().error_fg_color, error),
            };
        }
        if let Some(error) = self.peripheral_editors.read_errors.get(&kind) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let activity = self.peripheral_editor_activity(kind);
        if activity != EditorActivity::Idle {
            ui.horizontal_wrapped(|ui| activity.show(ui, lang));
        }
        let Some(snapshot) = self.peripheral_editors.settings.get(&kind) else {
            return;
        };
        if self.peripherals.registered(kind) != Some(&snapshot.device)
            || self.settings_scope() != Some(snapshot.scope)
        {
            return;
        }
        let EditableSettings::Mouse(settings) = &snapshot.values else {
            return;
        };
        let Some(profile) = &settings.profile_recovery else {
            if !settings.onboard {
                ui.weak(lang.text(
                    "Switch to onboard mode to view the selected profile's backups.",
                    "Activa el modo integrado para ver las copias del perfil seleccionado.",
                ));
                ui.add_space(12.0);
            }
            return;
        };
        let editable = self.peripheral_settings_editable(kind);
        let edit = self
            .peripheral_editors
            .mouse
            .recovery
            .show(ui, lang, profile, editable);
        ui.add_space(12.0);
        if let Some(edit) = edit {
            let command =
                Command::ApplyPeripheralEdit(snapshot.device.clone(), PeripheralEdit::Mouse(edit));
            self.submit_peripheral_edit(kind, command);
        }
    }

    pub(super) fn mouse_settings_footer(&mut self, ui: &mut egui::Ui) {
        let kind = DeviceKind::Mouse;
        let Some(device) = self.peripherals.registered(kind) else {
            return;
        };
        let connected = self.peripherals.connected(kind);
        let scope = self.settings_scope();
        let settings = self
            .peripheral_editors
            .settings
            .get(&kind)
            .filter(|settings| {
                connected && &settings.device == device && Some(settings.scope) == scope
            })
            .and_then(|settings| match &settings.values {
                EditableSettings::Mouse(values) => Some(values),
                _ => None,
            });
        let can_save = self.peripheral_settings_editable(kind);
        let target = self.mouse_profile_to_edit();
        let drafts = &mut self.peripheral_editors.mouse;
        let wants_software = matches!(drafts.draft_context, Some(MouseDraftContext::Software(_)));
        let profile = settings
            .and_then(|settings| settings.onboard_profile.as_deref())
            .filter(|profile| !wants_software && drafts.profiles.pending(profile));
        let software = (self.page == Page::MousePerformance)
            .then(|| drafts.software_target(settings))
            .flatten();
        let pending = self.peripheral_pending == Some(kind);
        let unavailable = if !pending
            && !wants_software
            && profile.is_none()
            && (settings.is_none()
                || matches!(drafts.draft_context, Some(MouseDraftContext::Onboard)))
        {
            target.filter(|&sector| drafts.profiles.has_draft(sector))
        } else {
            None
        };
        if profile.is_none() && software.is_none() && unavailable.is_none() {
            return;
        }
        let edit = egui::Panel::bottom("mouse-settings-actions")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                if let Some(profile) = profile {
                    drafts
                        .profiles
                        .actions(ui, self.language, profile, can_save, pending)
                } else if let Some(wireless) = software {
                    drafts.software[usize::from(wireless)].actions(
                        ui,
                        self.language,
                        wireless,
                        settings,
                        can_save,
                        pending,
                    )
                } else if let Some(sector) = unavailable {
                    drafts
                        .profiles
                        .unavailable_actions(ui, self.language, sector);
                    None
                } else {
                    None
                }
            })
            .inner;
        if let Some(edit) = edit {
            let command = Command::ApplyPeripheralEdit(device.clone(), PeripheralEdit::Mouse(edit));
            self.submit_peripheral_edit(kind, command);
        }
    }

    pub(super) fn headset_draft_footer(&mut self, ui: &mut egui::Ui, section: AstroSection) {
        let kind = DeviceKind::Headset;
        let Some(device) = self.peripherals.registered(kind) else {
            return;
        };
        let connected = self.peripherals.connected(kind);
        let values = self
            .peripheral_editors
            .settings
            .get(&kind)
            .filter(|settings| {
                connected
                    && &settings.device == device
                    && settings.scope == SettingsScope::Headset(section)
            })
            .and_then(|settings| match &settings.values {
                EditableSettings::Headset(values) => Some(values),
                _ => None,
            });
        let editable = self.peripheral_settings_editable(kind);
        let saving = self.peripheral_pending == Some(kind);
        let stream_mix = values.and_then(|values| values.stream_mix);
        let drafts = &mut self.peripheral_editors.astro;
        let pending = match section {
            AstroSection::StreamPort => drafts.stream_pending(stream_mix),
            AstroSection::Equalizer => drafts.eq_pending(values.unwrap_or(&Default::default())),
            _ => drafts.has_pending(section),
        };
        if !pending {
            return;
        }
        let edit = egui::Panel::bottom(("astro-draft-actions", section))
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().window_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                let fallback = Default::default();
                let readings = values.unwrap_or(&fallback);
                let hardware = match section {
                    AstroSection::Listening => {
                        drafts.volume_actions(ui, self.language, readings.volume, editable, saving)
                    }
                    AstroSection::StreamPort => {
                        drafts.stream_actions(ui, self.language, stream_mix, editable, saving)
                    }
                    AstroSection::Equalizer => {
                        drafts.eq_actions(ui, self.language, readings, editable, saving)
                    }
                    AstroSection::Base | AstroSection::Microphone => drafts.grouped_scalar_actions(
                        ui,
                        self.language,
                        readings,
                        editable,
                        saving,
                        section,
                    ),
                    AstroSection::WindowsAudio => None,
                };
                if !drafts.has_windows_draft(section) {
                    return hardware;
                }
                if drafts.has_hardware_draft(section) {
                    ui.separator();
                }
                let capture = match section {
                    AstroSection::Listening => Some(false),
                    AstroSection::Microphone => Some(true),
                    _ => None,
                };
                let windows = drafts.windows_actions(
                    ui,
                    self.language,
                    readings,
                    editable && values.is_some(),
                    saving,
                    capture,
                );
                hardware.or(windows)
            })
            .inner;
        if let Some(edit) = edit {
            let command =
                Command::ApplyPeripheralEdit(device.clone(), PeripheralEdit::Headset(edit));
            self.submit_peripheral_edit(kind, command);
        }
    }

    fn submit_peripheral_edit(&mut self, kind: DeviceKind, command: Command) {
        let macro_write = match &command {
            Command::ApplyPeripheralEdit(
                device,
                PeripheralEdit::Mouse(MouseEdit::Onboard { expected, target }),
            ) if target
                .buttons
                .as_ref()
                .is_some_and(|buttons| buttons.draft_macros().next().is_some()) =>
            {
                Some((device.clone(), expected.sector))
            }
            _ => None,
        };
        if self.command(command) {
            self.peripheral_pending = Some(kind);
            self.peripheral_editors.feedback.remove(&kind);
            if macro_write.is_some() {
                self.peripheral_editors.pending_macro_write = macro_write;
            }
        }
    }

    fn mouse_macro_storage_check(&mut self, ui: &mut egui::Ui) {
        let Some(device) = self.peripherals.registered(DeviceKind::Mouse).cloned() else {
            return;
        };
        let lang = self.language;
        ui.add_space(12.0);
        settings_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(lang.text("Onboard macro memory", "Memoria de macros integradas"));
                if ui
                    .add_enabled(
                        self.peripherals.connected(DeviceKind::Mouse)
                            && !self.card_refresh_pending
                            && !self.mouse_macro_storage_pending
                            && self.peripheral_pending.is_none(),
                        egui::Button::new(lang.text("Check memory", "Comprobar memoria")),
                    )
                    .clicked()
                    && self.command(Command::ReadMouseMacroStorage(device))
                {
                    self.mouse_macro_storage_pending = true;
                    self.mouse_macro_storage = None;
                }
                if self.mouse_macro_storage_pending {
                    ui.spinner();
                    ui.weak(lang.text("Checking sectors…", "Comprobando sectores…"));
                }
            });
            match self.mouse_macro_storage.as_ref() {
                Some(Ok(Some(count))) => {
                    ui.label(match lang {
                        Language::English => {
                            format!("Empty sectors without macro references: {count}")
                        }
                        Language::Spanish => {
                            format!("Sectores vacíos sin referencias a macros: {count}")
                        }
                    });
                }
                Some(Ok(None)) => {
                    ui.weak(lang.text(
                        "A compatible onboard macro format was not reported.",
                        "El ratón no informó de un formato compatible de macros integradas.",
                    ));
                }
                Some(Err(error)) => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        lang.text(
                            "Macro memory could not be verified.",
                            "No se pudo verificar la memoria de macros.",
                        ),
                    )
                    .on_hover_text(error);
                }
                None => {}
            }
        });
    }

    pub(super) fn peripheral_editor_page(&mut self, ui: &mut egui::Ui, kind: DeviceKind) {
        let lang = self.language;
        let connected = self.peripherals.connected(kind);
        let waiting = self.peripheral_pending == Some(kind);
        let activity = self.peripheral_editor_activity(kind);
        settings_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(self.peripheral_status(kind));
                if ui
                    .add_enabled(
                        connected && !waiting && !self.card_refresh_pending,
                        egui::Button::new(lang.text("Refresh", "Actualizar")),
                    )
                    .clicked()
                {
                    self.next_device_read = None;
                    self.peripheral_editors.feedback.remove(&kind);
                    ui.ctx().request_repaint();
                }
                if connected {
                    activity.show(ui, lang);
                }
            });
            if !connected && self.peripherals.registered(kind).is_some() {
                ui.weak(self.peripheral_connection_hint(kind));
            }
            if let Some(result) = self.peripheral_editors.feedback.get(&kind) {
                match result {
                    Ok(()) => ui.label(lang.text(
                        "Change applied and verified.",
                        "Cambio aplicado y verificado.",
                    )),
                    Err(error) => ui.colored_label(ui.visuals().error_fg_color, error),
                };
            }
            if let Some(error) = self.peripheral_editors.read_errors.get(&kind) {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if kind == DeviceKind::Mouse {
                self.mouse_editor_profile_actions(ui);
            }
        });
        let scope = self.settings_scope();
        let editable = self.peripheral_settings_editable(kind);
        let settings = self
            .peripheral_editors
            .settings
            .get(&kind)
            .filter(|settings| {
                connected
                    && Some(settings.scope) == scope
                    && self.peripherals.registered(kind) == Some(&settings.device)
            });
        let has_settings = settings.is_some();
        let needs_mouse_profile =
            settings.is_some_and(|settings| {
                matches!(&settings.values, EditableSettings::Mouse(values)
                if values.onboard && values.onboard_profile.is_none())
            }) && matches!(self.page, Page::MousePerformance | Page::MouseButtons)
                && !matches!(
                    self.peripheral_editors.mouse.draft_context,
                    Some(MouseDraftContext::Software(_))
                );
        let requested = settings.and_then(|settings| {
            ui.add_space(12.0);
            let edit = match &settings.values {
                EditableSettings::Mouse(values) => mouse_controls(
                    ui,
                    lang,
                    values,
                    &mut self.peripheral_editors.mouse,
                    editable,
                    self.page,
                    &mut self.settings_anchor,
                )
                .map(PeripheralEdit::Mouse),
                EditableSettings::Headset(values) => {
                    let Page::HeadsetAudio(section) = self.page else {
                        return None;
                    };
                    astro_editor_controls::show(
                        ui,
                        lang,
                        values,
                        &mut self.peripheral_editors.astro,
                        editable,
                        section,
                        &mut self.settings_anchor,
                    )
                    .map(PeripheralEdit::Headset)
                }
            }?;
            Some(Command::ApplyPeripheralEdit(settings.device.clone(), edit))
        });
        if !has_settings
            && self.peripherals.registered(kind).is_some()
            && let Page::HeadsetAudio(
                section @ (AstroSection::Listening
                | AstroSection::Microphone
                | AstroSection::StreamPort
                | AstroSection::Equalizer
                | AstroSection::WindowsAudio),
            ) = self.page
            && (section == AstroSection::Equalizer
                || self.peripheral_editors.astro.has_windows_draft(section)
                || section == AstroSection::StreamPort
                    && self.peripheral_editors.astro.has_pending(section))
        {
            ui.add_space(12.0);
            astro_editor_controls::show(
                ui,
                lang,
                &Default::default(),
                &mut self.peripheral_editors.astro,
                false,
                section,
                &mut self.settings_anchor,
            );
        }
        if let Some(command) = requested {
            self.submit_peripheral_edit(kind, command);
        }
        if needs_mouse_profile
            && ui
                .button(lang.text("Open Profiles", "Abrir Perfiles"))
                .clicked()
        {
            self.select_page(Page::MouseProfiles);
            self.settings_anchor = Some(SettingsAnchor::PageTop);
            ui.ctx().request_repaint();
            return;
        }
        if self.page == Page::MouseButtons && self.peripherals.supports_mouse_profile_editing() {
            self.mouse_macro_storage_check(ui);
        }
        if !connected {
            return;
        }
        if self.page == Page::HeadsetAudio(AstroSection::Equalizer) {
            if let Some(settings) = self.peripheral_editors.settings.get(&kind)
                && has_settings
                && self.peripherals.registered(kind) == Some(&settings.device)
                && let EditableSettings::Headset(values) = &settings.values
            {
                self.headset_eq_details(ui, values);
            }
        } else if !self.page.is_headset_audio()
            || self.page == Page::HeadsetAudio(AstroSection::Listening)
        {
            ui.add_space(10.0);
            let response = egui::CollapsingHeader::new(
                lang.text("Device readings", "Lecturas del dispositivo"),
            )
            .id_salt(("editor-readings", kind))
            .show(ui, |ui| {
                self.peripheral_settings_page(ui, kind);
                if kind == DeviceKind::Headset && !self.peripheral_details.contains_key(&kind) {
                    self.headset_details_status(ui);
                }
            });
            if kind == DeviceKind::Headset {
                self.set_headset_details_open(response.openness > 0.0, ui.ctx());
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Draft<T> {
    pub expected: T,
    pub value: T,
}

pub(super) fn reconcile<T: Eq + Copy>(draft: &mut Option<Draft<T>>, current: T) {
    if draft.is_some_and(|draft| draft.value == current) {
        *draft = None;
    }
}

#[derive(Default)]
struct MouseDrafts {
    software: [MouseSoftwareDrafts; 2],
    device_modes: Option<Draft<MouseDeviceModes>>,
    performance: MouseSection,
    draft_context: Option<MouseDraftContext>,
    profiles: ProfileDrafts,
    recovery: ProfileRecovery,
}

#[derive(Clone, Copy)]
pub(super) enum MouseDraftContext {
    Software(bool),
    Onboard,
}

#[derive(Default)]
struct MouseSoftwareDrafts {
    sensor: Option<Draft<MouseSensorValue>>,
    rate: Option<Draft<u16>>,
    angle_snapping: Option<Draft<bool>>,
    bunny_hopping: Option<Draft<u8>>,
    review_open: bool,
}

impl MouseDrafts {
    fn software_target(&self, settings: Option<&MouseSettings>) -> Option<bool> {
        let pending = |wireless| self.software[usize::from(wireless)].pending_count() != 0;
        match self.draft_context {
            Some(MouseDraftContext::Onboard) => None,
            Some(MouseDraftContext::Software(wireless)) => pending(wireless).then_some(wireless),
            None => match settings {
                Some(settings) => {
                    (!settings.onboard && pending(settings.wireless)).then_some(settings.wireless)
                }
                None if self.profiles.pending_count() == 0 && pending(true) != pending(false) => {
                    Some(pending(true))
                }
                None => None,
            },
        }
    }

    fn reconcile_readings(&mut self, settings: &MouseSettings) {
        if let Some(profile) = &settings.onboard_profile {
            self.profiles.reconcile(profile);
        }
        if let Some(modes) = settings.device_modes {
            reconcile(&mut self.device_modes, modes);
        }
        if !settings.onboard {
            self.software[usize::from(settings.wireless)].reconcile_readings(settings);
        }
    }

    fn pending_performance_section(&self, section: MouseSection, settings: &MouseSettings) -> bool {
        if settings.onboard {
            return settings
                .onboard_profile
                .as_ref()
                .is_some_and(|profile| self.profiles.section_has_draft(profile, section));
        }
        self.software[usize::from(settings.wireless)].has_section(section)
    }
}

impl MouseSoftwareDrafts {
    fn changes(&self, wireless: bool) -> MouseSoftwareChange {
        MouseSoftwareChange {
            wireless,
            sensor: self.sensor.map(|draft| (draft.expected, draft.value)),
            rate: self.rate.map(|draft| (draft.expected, draft.value)),
            angle_snapping: self
                .angle_snapping
                .map(|draft| (draft.expected, draft.value)),
            bunny_hopping: self
                .bunny_hopping
                .map(|draft| (draft.expected, draft.value)),
        }
    }

    fn actions(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        wireless: bool,
        settings: Option<&MouseSettings>,
        editable: bool,
        busy: bool,
    ) -> Option<MouseEdit> {
        let count = self.pending_count();
        if count == 0 {
            return None;
        }
        let change = self.changes(wireless);
        let reading = settings.filter(|values| !values.onboard && values.wireless == wireless);
        let error = reading.and_then(|values| change.validate(values).err());
        let connection = mouse_connection_label(lang, wireless);
        let apply = ui
            .horizontal_wrapped(|ui| {
                ui.strong(connection);
                if count == 1 {
                    ui.weak(lang.text("1 unapplied change", "1 cambio sin aplicar"));
                } else {
                    ui.weak(format!(
                        "{count} {}",
                        lang.text("unapplied changes", "cambios sin aplicar")
                    ));
                }
                if ui
                    .button(lang.text("Review changes…", "Revisar cambios…"))
                    .clicked()
                {
                    self.review_open = true;
                }
                let apply = ui
                    .add_enabled(
                        editable && !busy && reading.is_some() && error.is_none(),
                        egui::Button::new(match lang {
                            Language::English => format!("Apply to {connection}"),
                            Language::Spanish => format!("Aplicar a {connection}"),
                        })
                        .fill(ui.visuals().selection.bg_fill),
                    )
                    .clicked();
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(lang.text("Discard changes", "Descartar cambios")),
                    )
                    .clicked()
                {
                    *self = Self::default();
                    ui.ctx().request_repaint();
                }
                if let Some(error) = error {
                    ui.weak(lang.text(
                        "Check the draft against the mouse's current values.",
                        "Revisa el borrador con los valores actuales del ratón.",
                    ))
                    .on_hover_text(error);
                } else if reading.is_none() {
                    ui.weak(match lang {
                        Language::English => {
                            format!("Use software mode over {connection} to apply.")
                        }
                        Language::Spanish => {
                            format!("Usa el modo software por {connection} para aplicar.")
                        }
                    });
                }
                apply
            })
            .inner;
        if self.review_open {
            self.review_open = self.review(ui.ctx(), lang, wireless, reading, !busy);
            return None;
        }
        apply.then_some(MouseEdit::Software(change))
    }

    fn pending_count(&self) -> usize {
        [
            self.sensor.is_some(),
            self.rate.is_some(),
            self.angle_snapping.is_some(),
            self.bunny_hopping.is_some(),
        ]
        .into_iter()
        .filter(|&pending| pending)
        .count()
    }

    fn reconcile_readings(&mut self, settings: &MouseSettings) {
        if let Some(sensor) = &settings.sensor {
            reconcile(&mut self.sensor, sensor.value);
        }
        if let Some(rate) = &settings.report_rate {
            reconcile(&mut self.rate, rate.hz);
        }
        if let Some(angle_snapping) = settings.angle_snapping {
            reconcile(&mut self.angle_snapping, angle_snapping);
        }
        if let Some(bunny_hopping) = settings.bunny_hopping {
            reconcile(&mut self.bunny_hopping, bunny_hopping);
        }
        if self.pending_count() == 0 {
            self.review_open = false;
        }
    }

    fn has_section(&self, section: MouseSection) -> bool {
        match section {
            MouseSection::Sensitivity => self.sensor.is_some(),
            MouseSection::Polling => self.rate.is_some(),
            MouseSection::Tracking => self.angle_snapping.is_some() || self.bunny_hopping.is_some(),
            MouseSection::Power | MouseSection::Buttons => false,
        }
    }
    fn review(
        &mut self,
        ctx: &egui::Context,
        lang: Language,
        wireless: bool,
        current: Option<&MouseSettings>,
        editable: bool,
    ) -> bool {
        let modal = egui::Modal::new(egui::Id::unique(("mouse-software-review", wireless)))
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 480.0));
            let title = lang.text("Software draft", "Borrador de software");
            let connection = mouse_connection_label(lang, wireless);
            ui.heading(format!("{title} · {connection}"));
            if current.is_none() {
                ui.weak(lang.text(
                    "Compared with the original reading. Reconnect in this mode to apply changes.",
                    "Comparado con la lectura original. Conecta el ratón en este modo para aplicar cambios.",
                ));
            }
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 130.0).clamp(100.0, 350.0))
                .auto_shrink([false, true])
                .show(ui, |ui| self.review_fields(ui, lang, wireless, current, editable));
            ui.button(lang.text("Back to editing", "Volver a editar"))
                .clicked()
        });
        !modal.inner && !modal.should_close() && self.pending_count() != 0
    }

    fn review_fields(
        &mut self,
        ui: &mut egui::Ui,
        lang: Language,
        wireless: bool,
        current: Option<&MouseSettings>,
        editable: bool,
    ) {
        let group = MouseSoftwareChange {
            wireless,
            ..Default::default()
        };
        let sensor = current.zip(self.sensor).and_then(|(settings, draft)| {
            let saved = settings.sensor.as_ref()?.value;
            let mut target = draft.value;
            if draft.expected.x == target.x {
                target.x = saved.x;
            }
            if draft.expected.y == target.y {
                target.y = saved.y;
            }
            if draft.expected.lift_off == target.lift_off {
                target.lift_off = saved.lift_off;
            }
            let change = MouseSoftwareChange {
                sensor: Some((saved, target)),
                ..group
            };
            Some((saved, compatible_value(settings, change, target, saved)))
        });
        review_field(
            ui,
            lang,
            lang.text("DPI and lift-off", "DPI y despegue"),
            &mut self.sensor,
            sensor,
            editable,
            |value| {
                let mut text = value.y.map_or_else(
                    || format!("{} DPI", value.x),
                    |y| format!("{} × {y} DPI", value.x),
                );
                if let Some(lift_off) = value.lift_off {
                    text.push_str(" · ");
                    text.push_str(lift_off_label(lift_off, lang));
                }
                text
            },
        );
        let rate = current.zip(self.rate).and_then(|(settings, draft)| {
            let saved = settings.report_rate.as_ref()?.hz;
            let change = MouseSoftwareChange {
                rate: Some((saved, draft.value)),
                ..group
            };
            Some((
                saved,
                compatible_value(settings, change, draft.value, saved),
            ))
        });
        review_field(
            ui,
            lang,
            MouseSection::Polling.label(lang),
            &mut self.rate,
            rate,
            editable,
            |value| format!("{value} Hz"),
        );
        let angle = current.and_then(|settings| {
            Some((settings.angle_snapping?, Some(self.angle_snapping?.value)))
        });
        review_field(
            ui,
            lang,
            lang.text("Angle snapping", "Rectificación de trayectoria"),
            &mut self.angle_snapping,
            angle,
            editable,
            |enabled| {
                if enabled {
                    lang.text("On", "Activado")
                } else {
                    lang.text("Off", "Desactivado")
                }
                .to_owned()
            },
        );
        let bunny = current.and_then(|settings| {
            let value = self.bunny_hopping?.value;
            Some((settings.bunny_hopping?, (value != u8::MAX).then_some(value)))
        });
        review_field(
            ui,
            lang,
            "Bunny Hopping",
            &mut self.bunny_hopping,
            bunny,
            editable,
            |value| bunny_hopping_label(lang, value),
        );
    }
}

fn compatible_value<T: Copy + Eq>(
    settings: &MouseSettings,
    change: MouseSoftwareChange,
    target: T,
    saved: T,
) -> Option<T> {
    (target == saved || change.validate(settings).is_ok()).then_some(target)
}

fn mouse_controls(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    drafts: &mut MouseDrafts,
    editable: bool,
    page: Page,
    anchor: &mut Option<SettingsAnchor>,
) -> Option<MouseEdit> {
    if page == Page::MouseDeviceSettings {
        return show_device_modes(ui, lang, settings, drafts, editable);
    }
    let requirement = drafts
        .draft_context
        .and_then(|context| mouse_draft_requirement(lang, settings, context));
    let show_switch_below = requirement.as_ref().map_or_else(
        || {
            !settings.onboard
                && (page == Page::MouseButtons || drafts.performance == MouseSection::Power)
        },
        |(_, switch_mode)| *switch_mode,
    );
    let mode_edit = mouse_mode_controls(ui, lang, settings, drafts, editable, !show_switch_below);
    if drafts.draft_context.is_some() {
        if let Some((required, switch_mode)) = requirement {
            ui.add_space(12.0);
            let (current, switch) = settings_card(ui, |ui| {
                ui.label(required);
                ui.horizontal_wrapped(|ui| {
                    let switch = if switch_mode {
                        mouse_mode_switch(ui, lang, settings.onboard, editable)
                    } else {
                        None
                    };
                    let current = ui
                        .button(lang.text("Edit current settings", "Editar ajustes actuales"))
                        .clicked();
                    (current, switch)
                })
                .inner
            });
            if switch.is_some() || !current {
                return mode_edit.or(switch);
            }
            if matches!(
                anchor,
                Some(
                    SettingsAnchor::MouseDpiStages
                        | SettingsAnchor::MouseProfileName
                        | SettingsAnchor::MouseActiveDpi
                )
            ) {
                *anchor = None;
            }
        }
        drafts.draft_context = None;
    }
    if page == Page::MouseButtons {
        ui.add_space(12.0);
        if let Some(profile) = &settings.onboard_profile
            && MouseSection::Buttons.available(settings)
        {
            drafts
                .profiles
                .show(ui, lang, profile, editable, MouseSection::Buttons, anchor);
        } else {
            let contextual = settings_card(ui, |ui| {
                ui.label(if settings.onboard {
                    if settings.onboard_profile.is_none() {
                        missing_mouse_profile(lang, settings)
                    } else {
                        lang.text(
                            "This profile does not expose editable button assignments.",
                            "Este perfil no ofrece asignaciones de botones editables.",
                        )
                    }
                } else {
                    lang.text(
                        "Switch to onboard mode to edit the buttons in a stored profile.",
                        "Activa el modo integrado para editar los botones de un perfil guardado.",
                    )
                });
                if !settings.onboard {
                    mouse_mode_switch(ui, lang, settings.onboard, editable)
                } else {
                    None
                }
            });
            return mode_edit.or(contextual);
        }
        return mode_edit;
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        for section in MouseSection::PERFORMANCE {
            let label = section.label(lang);
            if drafts.pending_performance_section(section, settings) {
                ui.selectable_value(
                    &mut drafts.performance,
                    section,
                    format!("{label} · {}", lang.text("draft", "borrador")),
                );
            } else {
                ui.selectable_value(&mut drafts.performance, section, label);
            }
        }
    });
    ui.add_space(8.0);
    if !drafts.performance.available(settings)
        || (settings.onboard && settings.onboard_profile.is_none())
    {
        let contextual = settings_card(ui, |ui| {
            ui.heading(drafts.performance.label(lang));
            ui.weak(match (drafts.performance, settings.onboard) {
                (MouseSection::Power, false) => lang.text(
                    "Switch to onboard mode to edit the profile's idle timers.",
                    "Activa el modo integrado para editar los tiempos de inactividad del perfil.",
                ),
                (_, true) if settings.onboard_profile.is_none() => {
                    missing_mouse_profile(lang, settings)
                }
                _ => lang.text(
                    "The mouse did not report controls for this section.",
                    "El ratón no informó de controles para esta sección.",
                ),
            });
            if drafts.performance == MouseSection::Power && !settings.onboard {
                mouse_mode_switch(ui, lang, settings.onboard, editable)
            } else {
                None
            }
        });
        return mode_edit.or(contextual);
    }
    if let Some(profile) = &settings.onboard_profile {
        let active_edit = if drafts.performance == MouseSection::Sensitivity {
            let edit = active_dpi(ui, lang, settings, profile, editable, anchor);
            ui.add_space(12.0);
            edit
        } else {
            None
        };
        drafts
            .profiles
            .show(ui, lang, profile, editable, drafts.performance, anchor);
        return mode_edit.or(active_edit);
    }
    let software = &mut drafts.software[usize::from(settings.wireless)];
    settings_card(ui, |ui| match drafts.performance {
        MouseSection::Sensitivity => {
            if let Some(sensor) = &settings.sensor {
                ui.heading(MouseSection::Sensitivity.label(lang));
                sensor_controls(ui, lang, sensor, &mut software.sensor, editable);
            }
        }
        MouseSection::Polling => {
            report_rate_controls(ui, lang, settings, &mut software.rate, editable)
        }
        MouseSection::Tracking => host_input_controls(ui, lang, settings, software, editable),
        MouseSection::Buttons | MouseSection::Power => {}
    });
    mode_edit
}

fn missing_mouse_profile(lang: Language, settings: &MouseSettings) -> &'static str {
    if settings
        .profile_recovery
        .as_ref()
        .is_some_and(|profile| profile.values.is_none())
    {
        lang.text(
            "SPM could not verify this slot. In Profiles, choose another slot or review its backups.",
            "SPM no pudo verificar esta ranura. En Perfiles puedes elegir otra ranura o revisar sus copias.",
        )
    } else {
        lang.text(
            "Select a verified user profile to edit its onboard settings.",
            "Selecciona un perfil de usuario verificado para editar sus ajustes integrados.",
        )
    }
}

fn mouse_draft_requirement(
    lang: Language,
    settings: &MouseSettings,
    context: MouseDraftContext,
) -> Option<(String, bool)> {
    match context {
        MouseDraftContext::Software(wireless) if settings.wireless != wireless => {
            let connection = mouse_connection_label(lang, wireless);
            let actual = mouse_connection_label(lang, settings.wireless);
            let message = match lang {
                Language::English => format!(
                    "This draft uses {connection}. The mouse is connected through {actual}."
                ),
                Language::Spanish => {
                    format!("Este borrador usa {connection}. El ratón está conectado por {actual}.")
                }
            };
            Some((message, false))
        }
        MouseDraftContext::Software(_) if settings.onboard => Some((
            lang.text(
                "Switch to software mode to apply this draft.",
                "Cambia a modo software para aplicar este borrador.",
            )
            .into(),
            true,
        )),
        MouseDraftContext::Onboard if !settings.onboard => Some((
            lang.text(
                "Switch to onboard mode to edit settings stored in a mouse profile.",
                "Cambia a modo integrado para editar los ajustes guardados en el perfil del ratón.",
            )
            .into(),
            true,
        )),
        _ => None,
    }
}

fn report_rate_controls(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    draft: &mut Option<Draft<u16>>,
    editable: bool,
) {
    let Some(rate) = &settings.report_rate else {
        return;
    };
    ui.heading(MouseSection::Polling.label(lang));
    reconcile(draft, rate.hz);
    let previous = draft.map_or(rate.hz, |draft| draft.value);
    let mut value = previous;
    let current_draft = draft.is_none_or(|draft| draft.expected == rate.hz);
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(mouse_connection_label(lang, settings.wireless));
        ui.add_enabled_ui(
            editable && current_draft && !rate.supported_hz.is_empty(),
            |ui| {
                egui::ComboBox::from_id_salt("mouse-report-rate")
                    .selected_text(format!("{value} Hz"))
                    .show_ui(ui, |ui| {
                        for &option in &rate.supported_hz {
                            ui.selectable_value(&mut value, option, format!("{option} Hz"));
                        }
                    })
                    .response
                    .labelled_by(label.id);
            },
        );
        ui.weak(format!(
            "{} {} Hz",
            lang.text("On mouse", "En el ratón"),
            rate.hz
        ));
        if value != previous {
            *draft = (value != rate.hz).then_some(Draft {
                expected: rate.hz,
                value,
            });
        }
    });
    if value != previous {
        ui.ctx().request_repaint();
    }
}

fn host_input_controls(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    drafts: &mut MouseSoftwareDrafts,
    editable: bool,
) {
    ui.heading(MouseSection::Tracking.label(lang));
    if let Some(current) = settings.angle_snapping {
        let draft = &mut drafts.angle_snapping;
        reconcile(draft, current);
        let mut value = draft.map_or(current, |draft| draft.value);
        let enabled = editable && draft.is_none_or(|draft| draft.expected == current);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    enabled,
                    egui::Checkbox::new(
                        &mut value,
                        lang.text("Angle snapping", "Rectificación de trayectoria"),
                    ),
                )
                .on_hover_text(lang.text(
                    "Straightens small deviations when you move the pointer.",
                    "Corrige pequeñas desviaciones al mover el puntero.",
                ))
                .changed()
            {
                *draft = (value != current).then_some(Draft {
                    expected: current,
                    value,
                });
                ui.ctx().request_repaint();
            }
            ui.weak(format!(
                "{} · {}",
                lang.text("On mouse", "En el ratón"),
                if current {
                    lang.text("On", "Activado")
                } else {
                    lang.text("Off", "Desactivado")
                },
            ));
        });
    }
    if let Some(current) = settings.bunny_hopping {
        bunny_hopping_controls(ui, lang, current, &mut drafts.bunny_hopping, editable);
    }
}

fn bunny_hopping_controls(
    ui: &mut egui::Ui,
    lang: Language,
    current: u8,
    draft: &mut Option<Draft<u8>>,
    editable: bool,
) {
    reconcile(draft, current);
    let previous = draft.map_or(current, |draft| draft.value);
    let mut value = previous;
    let enabled = editable && draft.is_none_or(|draft| draft.expected == current);
    ui.horizontal_wrapped(|ui| {
        let label = ui
            .label("Bunny Hopping")
            .on_hover_text(lang.text(
                "Filters isolated scroll steps. A second step within the timeout confirms the movement.",
                "Filtra los pasos aislados de la rueda. Un segundo paso dentro del plazo confirma el movimiento.",
            ));
        ui.add_enabled_ui(enabled, |ui| {
            ui.selectable_value(&mut value, 0, lang.text("Off", "Desactivado"))
                .labelled_by(label.id);
            let confirmed_on = (1..=254).contains(&value);
            if ui.selectable_label(confirmed_on, lang.text("On", "Activado"))
                .labelled_by(label.id).clicked() && !confirmed_on
            {
                value = if (1..=254).contains(&current) { current } else { 10 };
            }
            if (1..=254).contains(&value) {
                let mut timeout = u16::from(value) * 10;
                let timeout_label = ui.label(lang.text("Timeout", "Intervalo"));
                if ui
                    .add(egui::Slider::new(&mut timeout, 10..=2540).step_by(10.0).suffix(" ms"))
                    .labelled_by(timeout_label.id)
                    .changed()
                {
                    value = (timeout / 10) as u8;
                }
            }
        });
    });
    if value != previous {
        *draft = (value != current).then_some(Draft {
            expected: current,
            value,
        });
    }
    if value != previous {
        ui.ctx().request_repaint();
    }
    let confirmed = bunny_hopping_label(lang, current);
    ui.weak(format!(
        "{} · {confirmed}",
        lang.text("On mouse", "En el ratón")
    ));
}

fn bunny_hopping_label(lang: Language, value: u8) -> String {
    match value {
        0 => lang.text("Off", "Desactivado").into(),
        u8::MAX => lang.text("Unconfirmed", "Sin confirmar").into(),
        value => format!("{} ms", u16::from(value) * 10),
    }
}

fn mouse_mode_controls(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    drafts: &MouseDrafts,
    editable: bool,
    offer_switch: bool,
) -> Option<MouseEdit> {
    settings_card(ui, |ui| {
        let current = settings.onboard;
        let change = ui
            .horizontal_wrapped(|ui| {
                ui.heading(if current {
                    lang.text("Onboard mode", "Modo integrado")
                } else {
                    lang.text("Software mode", "Modo software")
                });
                ui.weak(mouse_connection_label(lang, settings.wireless));
                if offer_switch {
                    mouse_mode_switch(ui, lang, current, editable)
                } else {
                    None
                }
            })
            .inner;
        ui.weak(if current {
            lang.text(
                "The mouse uses the active profile in its onboard memory.",
                "El ratón usa el perfil activo de su memoria integrada.",
            )
        } else {
            lang.text(
                "These settings apply during software mode.",
                "Estos ajustes se aplican durante el modo software.",
            )
        });
        for wireless in [true, false] {
            let count = drafts.software[usize::from(wireless)].pending_count();
            if count > 0 {
                let connection = mouse_connection_label(lang, wireless);
                ui.label(match (lang, count) {
                    (Language::English, 1) => format!("{connection} · 1 unapplied software change"),
                    (Language::English, _) => {
                        format!("{connection} · {count} unapplied software changes")
                    }
                    (Language::Spanish, 1) => {
                        format!("{connection} · 1 cambio sin aplicar en modo software")
                    }
                    (Language::Spanish, _) => {
                        format!("{connection} · {count} cambios sin aplicar en modo software")
                    }
                });
            }
        }
        let count = drafts.profiles.pending_count();
        if !current && count > 0 {
            ui.label(match (lang, count) {
                (Language::English, 1) => "1 onboard profile with unapplied changes".into(),
                (Language::English, _) => {
                    format!("{count} onboard profiles with unapplied changes")
                }
                (Language::Spanish, 1) => "1 perfil integrado con cambios sin aplicar".into(),
                (Language::Spanish, _) => {
                    format!("{count} perfiles integrados con cambios sin aplicar")
                }
            });
        }
        change
    })
}

fn mouse_mode_switch(
    ui: &mut egui::Ui,
    lang: Language,
    onboard: bool,
    editable: bool,
) -> Option<MouseEdit> {
    let label = if onboard {
        lang.text("Switch to software mode", "Cambiar a modo software")
    } else {
        lang.text("Switch to onboard mode", "Cambiar a modo integrado")
    };
    ui.add_enabled(
        editable,
        egui::Button::new(label).fill(ui.visuals().selection.bg_fill),
    )
    .on_disabled_hover_text(lang.text(
        "SPM needs a current reading of the mouse mode.",
        "SPM necesita una lectura actual del modo del ratón.",
    ))
    .clicked()
    .then_some(MouseEdit::ProfileMode {
        expected_onboard: onboard,
        onboard: !onboard,
    })
}

pub(super) fn mouse_connection_label(lang: Language, wireless: bool) -> &'static str {
    if wireless {
        "LIGHTSPEED"
    } else {
        lang.text("USB cable", "Cable USB")
    }
}

fn show_device_modes(
    ui: &mut egui::Ui,
    lang: Language,
    settings: &MouseSettings,
    drafts: &mut MouseDrafts,
    editable: bool,
) -> Option<MouseEdit> {
    settings_card(ui, |ui| {
        let Some(current) = settings.device_modes else {
            ui.weak(lang.text(
                "This mouse did not report device-wide switch or surface settings.",
                "Este ratón no informó de ajustes generales de interruptores o superficie.",
            ));
            return None;
        };
        ui.weak(lang.text(
            "Changes apply to the mouse in both modes and across all profiles.",
            "Los cambios se aplican al ratón en ambos modos y en todos los perfiles.",
        ));
        device_modes_controls(ui, lang, current, &mut drafts.device_modes, editable)
    })
}

fn device_modes_controls(
    ui: &mut egui::Ui,
    lang: Language,
    current: MouseDeviceModes,
    draft: &mut Option<Draft<MouseDeviceModes>>,
    editable: bool,
) -> Option<MouseEdit> {
    reconcile(draft, current);
    let previous = draft.map_or(current, |draft| draft.value);
    let mut value = previous;
    let inputs_enabled = editable && draft.is_none_or(|draft| draft.expected == current);
    egui::Grid::new("mouse-device-modes").show(ui, |ui| {
        let label = ui.label(lang.text("LIGHTFORCE switches", "Interruptores LIGHTFORCE"));
        ui.add_enabled_ui(inputs_enabled, |ui| {
            egui::ComboBox::from_id_salt(label.id)
                .selected_text(value.switches.label(lang))
                .show_ui(ui, |ui| {
                    for mode in [LightforceMode::Optical, LightforceMode::Hybrid] {
                        ui.selectable_value(&mut value.switches, mode, mode.label(lang));
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.end_row();
        if let Some(surface) = value.surface {
            let label = ui.label(lang.text("Gaming surface", "Superficie de juego"));
            ui.add_enabled_ui(inputs_enabled, |ui| {
                egui::ComboBox::from_id_salt(label.id)
                    .selected_text(surface.label(lang))
                    .show_ui(ui, |ui| {
                        for mode in [SurfaceMode::Auto, SurfaceMode::On, SurfaceMode::Off] {
                            ui.selectable_value(&mut value.surface, Some(mode), mode.label(lang));
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
            ui.end_row();
        }
    });
    if value != previous {
        *draft = (value != current).then_some(Draft {
            expected: current,
            value,
        });
    }
    let pending = (*draft)?;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let label = lang.text("On mouse", "En el ratón");
        let switch = current.switches.label(lang);
        if let Some(surface) = current.surface {
            ui.weak(format!("{label} · {switch} · {}", surface.label(lang)));
        } else {
            ui.weak(format!("{label} · {switch}"));
        }
        draft_actions(ui, lang, draft, current, editable).then_some(MouseEdit::DeviceModes {
            expected: pending.expected,
            target: pending.value,
        })
    })
    .inner
}

fn sensor_controls(
    ui: &mut egui::Ui,
    lang: Language,
    sensor: &MouseSensor,
    draft: &mut Option<Draft<crate::peripherals::MouseSensorValue>>,
    editable: bool,
) {
    reconcile(draft, sensor.value);
    let mut value = draft.map_or(sensor.value, |draft| draft.value);
    let previous = value;
    let inputs_enabled = editable && draft.is_none_or(|draft| draft.expected == sensor.value);
    let x = dpi_choices(&sensor.x_ranges);
    let y = sensor.y_ranges.as_deref().map(dpi_choices);
    let presets: Vec<_> =
        dpi_presets(&x, value.y.map(|_| y.as_deref().unwrap_or_default())).collect();
    if !presets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(lang.text("Quick DPI", "DPI rápido"));
            for preset in presets {
                let selected = value.x == preset && value.y.is_none_or(|axis| axis == preset);
                if ui
                    .add_enabled(
                        inputs_enabled,
                        egui::Button::selectable(selected, format!("{preset} DPI")),
                    )
                    .labelled_by(label.id)
                    .clicked()
                {
                    value.x = preset;
                    value.y = value.y.map(|_| preset);
                }
            }
        });
    }
    for (axis, chosen, current, choices) in [
        ("X", Some(&mut value.x), Some(sensor.value.x), x.as_slice()),
        (
            "Y",
            value.y.as_mut(),
            sensor.value.y,
            y.as_deref().unwrap_or_default(),
        ),
    ] {
        if let (Some(chosen), Some(current)) = (chosen, current) {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(format!("DPI {axis}"));
                let (values, mut index) = dpi_with_current(choices, *chosen);
                if ui
                    .add_enabled(
                        inputs_enabled && !choices.is_empty(),
                        egui::Slider::new(&mut index, 0..=values.len() - 1)
                            .update_while_editing(false)
                            .custom_formatter(|index, _| values[index as usize].to_string())
                            .custom_parser(|text| {
                                values
                                    .binary_search(&text.trim().parse::<u16>().ok()?)
                                    .ok()
                                    .map(|index| index as f64)
                            }),
                    )
                    .labelled_by(label.id)
                    .changed()
                {
                    *chosen = values[index];
                }
                ui.weak(format!(
                    "{} {current}",
                    lang.text("On mouse", "En el ratón")
                ));
            });
        }
    }
    if let (Some(chosen), Some(current)) = (&mut value.lift_off, sensor.value.lift_off) {
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.text("Lift-off distance", "Distancia de despegue"));
            ui.add_enabled_ui(inputs_enabled, |ui| {
                egui::ComboBox::from_id_salt("mouse-lift-off")
                    .selected_text(lift_off_label(*chosen, lang))
                    .show_ui(ui, |ui| {
                        for &level in &sensor.lift_off_levels {
                            ui.selectable_value(chosen, level, lift_off_label(level, lang));
                        }
                    });
            });
            ui.weak(format!(
                "{} {}",
                lang.text("On mouse", "En el ratón"),
                lift_off_label(current, lang)
            ));
        });
    }
    if value != previous {
        *draft = (value != sensor.value).then_some(Draft {
            expected: sensor.value,
            value,
        });
    }
    if value != previous {
        ui.ctx().request_repaint();
    }
}

pub(super) fn dpi_choices(ranges: &[MouseDpiRange]) -> Vec<u16> {
    let mut values: Vec<_> = ranges
        .iter()
        .filter(|range| range.step > 0)
        .flat_map(|range| (range.min..=range.max).step_by(usize::from(range.step)))
        .collect();
    values.sort_unstable();
    values.dedup();
    values
}

pub(super) fn dpi_with_current(choices: &[u16], value: u16) -> (Cow<'_, [u16]>, usize) {
    match choices.binary_search(&value) {
        Ok(index) => (Cow::Borrowed(choices), index),
        Err(index) => {
            let mut available = choices.to_vec();
            available.insert(index, value);
            (Cow::Owned(available), index)
        }
    }
}

pub(super) fn dpi_presets<'a>(
    x: &'a [u16],
    y: Option<&'a [u16]>,
) -> impl Iterator<Item = u16> + 'a {
    [400, 800, 1600, 3200].into_iter().filter(move |dpi| {
        x.binary_search(dpi).is_ok() && y.is_none_or(|axis| axis.binary_search(dpi).is_ok())
    })
}

pub(super) fn lift_off_label(level: MouseLiftOff, lang: Language) -> &'static str {
    match level {
        MouseLiftOff::Low => lang.text("Low", "Baja"),
        MouseLiftOff::Medium => lang.text("Medium", "Media"),
        MouseLiftOff::High => lang.text("High", "Alta"),
    }
}

pub(super) fn draft_actions<T: Eq + Copy>(
    ui: &mut egui::Ui,
    lang: Language,
    draft: &mut Option<Draft<T>>,
    current: T,
    editable: bool,
) -> bool {
    let stale = draft.is_some_and(|draft| draft.expected != current);
    if stale {
        ui.weak(lang.text(
            "The device value changed. Discard the draft to edit the current value.",
            "El valor cambió en el dispositivo. Descarta el borrador para editar el valor actual.",
        ));
    }
    let apply =
        egui::Button::new(lang.text("Apply", "Aplicar")).fill(ui.visuals().selection.bg_fill);
    let clicked = ui.add_enabled(editable && !stale, apply).clicked();
    if ui.button(lang.text("Discard", "Descartar")).clicked() {
        *draft = None;
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use corsair_hid::UsbSerial;

    #[test]
    fn software_draft_is_reviewable_and_discardable_over_a_different_connection() {
        let usb = MouseSettings::default();
        for language in Language::ALL {
            let mut drafts = MouseDrafts::default();
            drafts.software[0].rate = Some(Draft {
                expected: 1000,
                value: 4000,
            });
            drafts.software[1].rate = Some(Draft {
                expected: 1000,
                value: 2000,
            });
            assert_eq!(drafts.software_target(None), None);
            drafts.draft_context = Some(MouseDraftContext::Software(true));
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
            {
                let mut render = |reading, events| {
                    let mut edit = None;
                    let mut output = context.run_ui(
                        egui::RawInput {
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            let wireless = drafts.software_target(reading).expect("Selected draft");
                            edit = drafts.software[usize::from(wireless)]
                                .actions(ui, language, wireless, reading, true, false);
                        },
                    );
                    output.textures_delta.clear();
                    (output.shapes, edit)
                };
                let apply = language.text("Apply to LIGHTSPEED", "Aplicar a LIGHTSPEED");
                let (offline, _) = render(None, vec![]);
                assert!(render(None, click(&offline, apply)).1.is_none());
                let (wired, _) = render(Some(&usb), vec![]);
                assert!(render(Some(&usb), click(&wired, apply)).1.is_none());
                let review = language.text("Review changes…", "Revisar cambios…");
                let (wired, _) = render(Some(&usb), vec![]);
                assert!(render(Some(&usb), click(&wired, review)).1.is_none());
                let (modal, _) = render(Some(&usb), vec![]);
                let contains = |label| {
                    modal.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                })
                };
                assert!(contains(language.text(
                    "Software draft · LIGHTSPEED",
                    "Borrador de software · LIGHTSPEED"
                )));
                assert!(contains("2000 Hz"));
                assert!(!contains("4000 Hz"));
                let back = language.text("Back to editing", "Volver a editar");
                render(Some(&usb), click(&modal, back));
                let (wired, _) = render(Some(&usb), vec![]);
                let discard = language.text("Discard changes", "Descartar cambios");
                assert!(render(Some(&usb), click(&wired, discard)).1.is_none());
            }
            assert_eq!(drafts.software[1].pending_count(), 0);
            assert_eq!(drafts.software[0].pending_count(), 1);
        }
    }

    #[test]
    fn quick_dpi_uses_the_range_shared_by_both_axes_and_stages_the_change() {
        use crate::peripherals::MouseSensorValue;

        let current = MouseSensorValue {
            x: 850,
            y: Some(1600),
            lift_off: Some(MouseLiftOff::Medium),
        };
        let sensor = MouseSensor {
            value: current,
            x_ranges: vec![MouseDpiRange {
                min: 400,
                max: 3200,
                step: 400,
            }],
            y_ranges: Some(vec![MouseDpiRange {
                min: 800,
                max: 3200,
                step: 800,
            }]),
            lift_off_levels: vec![MouseLiftOff::Medium],
        };
        let context = egui::Context::default();
        let settings = MouseSettings {
            sensor: Some(sensor.clone()),
            wireless: true,
            ..Default::default()
        };
        let mut drafts = MouseSoftwareDrafts::default();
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
                    events,
                    ..Default::default()
                },
                |ui| {
                    sensor_controls(ui, Language::Spanish, &sensor, &mut drafts.sensor, true);
                    action =
                        drafts.actions(ui, Language::Spanish, true, Some(&settings), true, false);
                },
            );
            output.textures_delta.clear();
            (output, action, drafts.sensor)
        };
        let locate = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let (initial, action, prior) = render(None);
        assert!(action.is_none() && prior.is_none());
        assert!(locate(&initial, "850").is_some());
        assert!(locate(&initial, "400 DPI").is_none());
        let expected = MouseSensorValue {
            x: 800,
            y: Some(800),
            ..current
        };
        let (draft_view, action, staged) = render(Some(locate(&initial, "800 DPI").unwrap()));
        assert!(action.is_none());
        let staged = staged.unwrap();
        assert_eq!((staged.expected, staged.value), (current, expected));
        let (_, action, _) = render(Some(locate(&draft_view, "Aplicar a LIGHTSPEED").unwrap()));
        assert_eq!(
            action,
            Some(MouseEdit::Software(MouseSoftwareChange {
                sensor: Some((current, expected)),
                wireless: true,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn write_readback_keeps_the_last_snapshot_until_the_same_device_and_scope_reply() {
        let kind = DeviceKind::Mouse;
        let scope = SettingsScope::Mouse(None);
        let registered = RegisteredPeripheral {
            kind,
            pid: 0xc54d,
            serial: UsbSerial::parse("test-receiver").unwrap(),
            unit_id: Some("12ABCDEF".into()),
        };
        let snapshot = |device, scope, angle_snapping| RegisteredSettings {
            device,
            scope,
            values: EditableSettings::Mouse(MouseSettings {
                wireless: true,
                angle_snapping: Some(angle_snapping),
                ..Default::default()
            }),
        };
        let last_reading = |editor: &PeripheralEditors| {
            let EditableSettings::Mouse(values) = &editor.settings[&kind].values else {
                unreachable!()
            };
            values.angle_snapping
        };
        let mut editor = PeripheralEditors::default();
        editor.read_result(
            scope,
            Some(&registered),
            Ok(snapshot(registered.clone(), scope, false)),
        );
        editor.mouse.software[1].angle_snapping = Some(Draft {
            expected: false,
            value: true,
        });
        assert!(editor.reading_allows_edit(kind));
        editor.edit_result(kind, Ok(()));
        assert_eq!(last_reading(&editor), Some(false));
        assert!(!editor.reading_allows_edit(kind));
        assert!(
            editor.activity(kind, false, false, true)
                == EditorActivity::ReadingBack { has_values: true }
        );

        editor.read_result(scope, Some(&registered), Err("read failed".into()));
        assert_eq!(last_reading(&editor), Some(false));
        assert!(
            editor.activity(kind, false, false, true)
                == EditorActivity::Failed { has_values: true }
        );

        let mut other = registered.clone();
        other.unit_id = Some("89ABCDEF".into());
        editor.read_result(scope, Some(&registered), Ok(snapshot(other, scope, true)));
        editor.read_result(
            scope,
            Some(&registered),
            Ok(snapshot(
                registered.clone(),
                SettingsScope::Mouse(Some(2)),
                true,
            )),
        );
        assert_eq!(last_reading(&editor), Some(false));
        assert!(editor.mouse.software[1].angle_snapping.is_some());
        assert!(!editor.reading_allows_edit(kind));

        editor.read_result(
            scope,
            Some(&registered),
            Ok(snapshot(registered.clone(), scope, true)),
        );
        assert!(editor.reading_allows_edit(kind));
        assert_eq!(last_reading(&editor), Some(true));
        assert!(editor.mouse.software[1].angle_snapping.is_none());
    }

    #[test]
    fn changing_headset_sections_keeps_rechecking_and_labels_the_cached_values() {
        let kind = DeviceKind::Headset;
        let scope = SettingsScope::Headset(AstroSection::Listening);
        let registered = RegisteredPeripheral {
            kind,
            pid: 0x0b1c,
            serial: UsbSerial::parse("1234TEST0000").unwrap(),
            unit_id: None,
        };
        let mut editor = PeripheralEditors::default();
        let values = crate::peripherals::AstroSettings {
            volume: Some(12),
            ..Default::default()
        };
        editor.read_result(
            scope,
            Some(&registered),
            Ok(RegisteredSettings {
                device: registered.clone(),
                scope,
                values: EditableSettings::Headset(Box::new(values)),
            }),
        );
        editor.edit_result(kind, Err("A changed value needs verification".into()));
        editor.read_result(scope, Some(&registered), Err("Read timed out".into()));
        editor.enter_headset_section();
        assert!(!editor.reading_allows_edit(kind));
        let activity = editor.activity(kind, false, true, true);
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            activity.show(ui, Language::Spanish)
        });
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text)
                if text.galley.text() == "Actualizando ajustes · últimos valores confirmados")
        }));
        assert!(editor.settings.contains_key(&kind));
    }

    #[test]
    fn mouse_power_section_stays_selected_when_it_requires_onboard_mode() {
        let settings = MouseSettings::default();
        let mut drafts = MouseDrafts {
            performance: MouseSection::Power,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            assert!(
                mouse_controls(
                    ui,
                    Language::Spanish,
                    &settings,
                    &mut drafts,
                    true,
                    Page::MousePerformance,
                    &mut None,
                )
                .is_none()
            );
        });
        output.textures_delta.clear();
        assert!(drafts.performance == MouseSection::Power);
        assert!(output.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text)
                if text.galley.text() == "Activa el modo integrado para editar los tiempos de inactividad del perfil.")
        }));
    }

    #[test]
    fn a_mouse_draft_link_waits_for_the_required_connection_and_mode() {
        let context = egui::Context::default();
        let mut settings = MouseSettings {
            onboard: false,
            wireless: true,
            angle_snapping: Some(false),
            ..Default::default()
        };
        let mut drafts = MouseDrafts {
            draft_context: Some(MouseDraftContext::Software(false)),
            performance: MouseSection::Tracking,
            ..Default::default()
        };
        let mut render = |settings: &MouseSettings| {
            let mut output = context.run_ui(Default::default(), |ui| {
                assert!(
                    mouse_controls(
                        ui,
                        Language::Spanish,
                        settings,
                        &mut drafts,
                        true,
                        Page::MousePerformance,
                        &mut None,
                    )
                    .is_none()
                );
            });
            output.textures_delta.clear();
            output.shapes
        };
        let shows = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
        })
        };
        let option = "Rectificación de trayectoria";
        let wireless = render(&settings);
        assert!(shows(
            &wireless,
            "Este borrador usa Cable USB. El ratón está conectado por LIGHTSPEED."
        ));
        assert!(!shows(&wireless, option));
        settings.wireless = false;
        settings.onboard = true;
        let onboard = render(&settings);
        assert!(shows(
            &onboard,
            "Cambia a modo software para aplicar este borrador."
        ));
        assert!(!shows(&onboard, option));
        settings.onboard = false;
        assert!(shows(&render(&settings), option));
        assert!(drafts.draft_context.is_none());
    }

    #[test]
    fn mouse_dpi_stage_link_waits_for_onboard_mode_before_scrolling() {
        let context = egui::Context::default();
        let mut settings = MouseSettings::default();
        let mut drafts = MouseDrafts {
            draft_context: Some(MouseDraftContext::Onboard),
            ..Default::default()
        };
        let mut anchor = Some(SettingsAnchor::MouseDpiStages);
        let mut render = |settings: &MouseSettings| {
            let mut output = context.run_ui(Default::default(), |ui| {
                assert!(
                    mouse_controls(
                        ui,
                        Language::Spanish,
                        settings,
                        &mut drafts,
                        true,
                        Page::MousePerformance,
                        &mut anchor,
                    )
                    .is_none()
                );
            });
            output.textures_delta.clear();
            (output.shapes, anchor)
        };
        let has_label = |shapes: &[egui::epaint::ClippedShape], label| {
            shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
            })
        };
        let (software, pending) = render(&settings);
        assert!(pending == Some(SettingsAnchor::MouseDpiStages));
        assert!(has_label(
            &software,
            "Cambia a modo integrado para editar los ajustes guardados en el perfil del ratón."
        ));
        assert!(!has_label(&software, "Niveles de DPI"));

        settings.onboard = true;
        settings.onboard_profile = Some(Box::new(crate::peripherals::onboard_test_profile()));
        let (onboard, pending) = render(&settings);
        assert!(pending.is_none());
        assert!(has_label(&onboard, "Niveles de DPI"));
    }

    #[test]
    fn refresh_retains_a_draft_until_the_device_reports_its_value() {
        let mut draft = Some(Draft {
            expected: 6,
            value: 10,
        });
        reconcile(&mut draft, 6);
        assert_eq!(draft.unwrap().value, 10);
        reconcile(&mut draft, 8);
        assert_eq!(draft.unwrap().expected, 6);
        reconcile(&mut draft, 10);
        assert!(draft.is_none());
    }

    #[test]
    fn sidebar_draft_waits_for_readback_in_the_same_mouse_transport_and_mode() {
        let mut editors = PeripheralEditors::default();
        editors.mouse.software[1].angle_snapping = Some(Draft {
            expected: false,
            value: true,
        });
        let mut settings = MouseSettings {
            wireless: true,
            onboard: true,
            angle_snapping: Some(true),
            ..Default::default()
        };
        editors.mouse.reconcile_readings(&settings);
        assert!(editors.pending_for_page(Page::MousePerformance).0);
        settings.onboard = false;
        settings.wireless = false;
        editors.mouse.reconcile_readings(&settings);
        assert!(editors.pending_for_page(Page::MousePerformance).0);
        settings.wireless = true;
        editors.mouse.reconcile_readings(&settings);
        assert!(!editors.pending_for_page(Page::MousePerformance).0);
    }

    #[test]
    fn reconnecting_or_switching_mouse_mode_preserves_the_original_software_draft() {
        let current = crate::peripherals::MouseSensorValue {
            x: 800,
            y: None,
            lift_off: None,
        };
        let target = crate::peripherals::MouseSensorValue { x: 900, ..current };
        let mut settings = MouseSettings {
            wireless: true,
            sensor: Some(MouseSensor {
                value: current,
                x_ranges: vec![MouseDpiRange {
                    min: 400,
                    max: 1600,
                    step: 50,
                }],
                y_ranges: None,
                lift_off_levels: Vec::new(),
            }),
            ..Default::default()
        };
        let context = egui::Context::default();
        let contains = |output: &egui::FullOutput, label| {
            output.shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
            })
        };
        let render = |drafts: &mut MouseDrafts, settings: &MouseSettings| {
            drafts.reconcile_readings(settings);
            let mut output = context.run_ui(Default::default(), |ui| {
                assert!(
                    mouse_controls(
                        ui,
                        Language::Spanish,
                        settings,
                        drafts,
                        true,
                        Page::MousePerformance,
                        &mut None,
                    )
                    .is_none()
                );
            });
            output.textures_delta.clear();
            output
        };
        let mut drafts = MouseDrafts::default();
        drafts.software[1].sensor = Some(Draft {
            expected: current,
            value: target,
        });
        let output = render(&mut drafts, &settings);
        assert!(contains(&output, "900"));

        settings.onboard = true;
        settings.sensor.as_mut().unwrap().value = target;
        let output = render(&mut drafts, &settings);
        assert!(contains(
            &output,
            "LIGHTSPEED · 1 cambio sin aplicar en modo software"
        ));
        assert!(!contains(&output, "DPI X"));
        assert_eq!(drafts.software[1].pending_count(), 1);

        settings.onboard = false;
        settings.wireless = false;
        settings.sensor.as_mut().unwrap().value = current;
        drafts.software[0].sensor = Some(Draft {
            expected: current,
            value: crate::peripherals::MouseSensorValue { x: 950, ..current },
        });
        let output = render(&mut drafts, &settings);
        assert!(contains(&output, "950"));
        assert!(!contains(&output, "900"));
        assert!(contains(
            &output,
            "Cable USB · 1 cambio sin aplicar en modo software"
        ));
        assert!(contains(
            &output,
            "LIGHTSPEED · 1 cambio sin aplicar en modo software"
        ));

        settings.wireless = true;
        let output = render(&mut drafts, &settings);
        assert!(contains(&output, "900"));
        assert!(!contains(&output, "950"));
        settings.sensor.as_mut().unwrap().value = target;
        render(&mut drafts, &settings);
        assert_eq!(drafts.software[1].pending_count(), 0);
        assert_eq!(drafts.software[0].pending_count(), 1);
    }

    #[test]
    fn mouse_device_modes_render_with_the_verified_values_in_both_languages() {
        let current = MouseDeviceModes {
            switches: LightforceMode::Optical,
            surface: Some(SurfaceMode::Off),
        };
        for language in [Language::English, Language::Spanish] {
            let settings = MouseSettings {
                device_modes: Some(current),
                ..Default::default()
            };
            let mut drafts = MouseDrafts::default();
            let mut output = egui::Context::default().run_ui(Default::default(), |ui| {
                assert!(
                    mouse_controls(
                        ui,
                        language,
                        &settings,
                        &mut drafts,
                        true,
                        Page::MouseDeviceSettings,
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
                language.text("LIGHTFORCE switches", "Interruptores LIGHTFORCE"),
                language.text("Gaming surface", "Superficie de juego"),
                current.switches.label(language),
                SurfaceMode::Off.label(language),
                language.text(
                    "Changes apply to the mouse in both modes and across all profiles.",
                    "Los cambios se aplican al ratón en ambos modos y en todos los perfiles.",
                ),
            ] {
                assert!(labels.contains(&label), "Missing {label}");
            }
            assert!(!labels.contains(&language.text("Software mode", "Modo software")));
            assert!(drafts.device_modes.is_none());
        }
    }

    #[test]
    fn software_performance_keeps_its_draft_when_changing_sections() {
        let current = crate::peripherals::MouseSensorValue {
            x: 800,
            y: None,
            lift_off: None,
        };
        let settings = MouseSettings {
            wireless: true,
            angle_snapping: Some(false),
            sensor: Some(MouseSensor {
                value: current,
                x_ranges: vec![MouseDpiRange {
                    min: 400,
                    max: 1600,
                    step: 50,
                }],
                y_ranges: None,
                lift_off_levels: Vec::new(),
            }),
            ..Default::default()
        };
        let mut drafts = MouseDrafts::default();
        drafts.software[1].sensor = Some(Draft {
            expected: current,
            value: crate::peripherals::MouseSensorValue { x: 850, ..current },
        });
        let context = egui::Context::default();
        let mut render = |events| {
            let mut action = None;
            let mut output = context.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(
                        mouse_controls(
                            ui,
                            Language::Spanish,
                            &settings,
                            &mut drafts,
                            true,
                            Page::MousePerformance,
                            &mut None,
                        )
                        .is_none()
                    );
                    action = drafts.software[1].actions(
                        ui,
                        Language::Spanish,
                        true,
                        Some(&settings),
                        true,
                        false,
                    );
                },
            );
            output.textures_delta.clear();
            (output, action)
        };
        let at = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
        };
        let click = |pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let (sensitivity, _) = render(Vec::new());
        assert!(at(&sensitivity, "850").is_some());
        let (tracking, _) = render(click(at(&sensitivity, "Trayectoria y rueda").unwrap()));
        assert!(at(&tracking, "Rectificación de trayectoria").is_some());
        assert!(at(&tracking, "DPI X").is_none());
        let (tracking, _) = render(click(
            at(&tracking, "Rectificación de trayectoria").unwrap(),
        ));
        let (returned, _) = render(click(at(&tracking, "Sensibilidad · borrador").unwrap()));
        assert!(at(&returned, "850").is_some());
        assert!(at(&returned, "En el ratón 800").is_some());
        let (_, edit) = render(click(at(&returned, "Aplicar a LIGHTSPEED").unwrap()));
        assert_eq!(
            edit,
            Some(MouseEdit::Software(MouseSoftwareChange {
                wireless: true,
                sensor: Some((
                    current,
                    crate::peripherals::MouseSensorValue { x: 850, ..current }
                )),
                angle_snapping: Some((false, true)),
                ..Default::default()
            }))
        );
    }

    #[test]
    fn mouse_mode_button_dispatches_from_the_confirmed_mode_in_both_languages() {
        for language in [Language::English, Language::Spanish] {
            for onboard in [false, true] {
                let context = egui::Context::default();
                let settings = MouseSettings {
                    onboard,
                    wireless: true,
                    ..Default::default()
                };
                let mut output = context.run_ui(Default::default(), |ui| {
                    assert!(
                        mouse_mode_controls(
                            ui,
                            language,
                            &settings,
                            &MouseDrafts::default(),
                            true,
                            true
                        )
                        .is_none()
                    );
                });
                output.textures_delta.clear();
                let action_label = if onboard {
                    language.text("Switch to software mode", "Cambiar a modo software")
                } else {
                    language.text("Switch to onboard mode", "Cambiar a modo integrado")
                };
                let click_position = output
                    .shapes
                    .iter()
                    .find_map(|clip| match &clip.shape {
                        egui::Shape::Text(text) if text.galley.text() == action_label => {
                            Some(text.pos + text.galley.rect.center().to_vec2())
                        }
                        _ => None,
                    })
                    .expect("Missing mode button");
                let mut request = None;
                for pressed in [true, false] {
                    let input = egui::RawInput {
                        events: vec![
                            egui::Event::PointerMoved(click_position),
                            egui::Event::PointerButton {
                                pos: click_position,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    };
                    context
                        .run_ui(input, |ui| {
                            request = mouse_mode_controls(
                                ui,
                                language,
                                &settings,
                                &MouseDrafts::default(),
                                true,
                                true,
                            );
                        })
                        .textures_delta
                        .clear();
                }
                assert_eq!(
                    request,
                    Some(MouseEdit::ProfileMode {
                        expected_onboard: onboard,
                        onboard: !onboard,
                    })
                );
            }
        }
    }

    #[test]
    fn bunny_hopping_requires_an_explicit_choice_when_the_device_value_is_unconfirmed() {
        let context = egui::Context::default();
        let lang = Language::Spanish;
        let settings = MouseSettings {
            wireless: true,
            bunny_hopping: Some(u8::MAX),
            ..Default::default()
        };
        let mut drafts = MouseSoftwareDrafts::default();
        let mut requested = None;
        let click = |output: &egui::FullOutput, label| {
            let pos = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect("Expected control");
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(pos), button(true), button(false)],
                ..Default::default()
            }
        };
        let mut render = |input| {
            let mut output = context.run_ui(input, |ui| {
                bunny_hopping_controls(ui, lang, u8::MAX, &mut drafts.bunny_hopping, true);
                requested = drafts.actions(ui, lang, true, Some(&settings), true, false);
            });
            output.textures_delta.clear();
            (
                output,
                requested.clone(),
                drafts.bunny_hopping.map(|draft| draft.value),
            )
        };

        let (initial, command, value) = render(Default::default());
        assert!(command.is_none() && value.is_none());
        assert!(initial.shapes.iter().any(|clip| {
            matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == "En el ratón · Sin confirmar")
        }));
        let (selected, command, value) = render(click(&initial, "Desactivado"));
        assert!(command.is_none());
        assert_eq!(value, Some(0));
        let (_, command, _) = render(click(&selected, "Aplicar a LIGHTSPEED"));
        assert_eq!(
            command,
            Some(MouseEdit::Software(MouseSoftwareChange {
                bunny_hopping: Some((u8::MAX, 0)),
                wireless: true,
                ..Default::default()
            }))
        );
    }
}

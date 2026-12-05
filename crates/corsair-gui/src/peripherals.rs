use crate::language::Language;
use corsair_hid::{
    Interface, UsbSerial,
    usb::{self, Transfer, UsbSpeed},
};
use serde::{Deserialize, Serialize};

mod astro;
mod mouse;
mod receiver;
mod registry;
pub(crate) use astro::{
    AstroEdit, AstroEqBand, AstroSection, AstroSettings, AstroStreamChannel, game_voice_levels,
};
pub(crate) use mouse::{
    ButtonAction, ButtonLayer, LightforceMode, MacroChord, MouseDeviceModes, MouseDpiRange,
    MouseEdit, MouseLiftOff, MouseOnboardSettings, MouseOnboardValues, MouseProfileBackup,
    MouseProfileRecoverySnapshot, MouseSensor, MouseSensorValue, MouseSettings,
    MouseSoftwareChange, SurfaceMode, position_label,
};
#[cfg(test)]
pub(crate) use mouse::{ButtonAssignments, onboard_test_profile};
pub use mouse::{MouseProfileMemory, MouseProfileSlot, MouseProfiles};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Mouse,
    Headset,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredPeripheral {
    pub kind: DeviceKind,
    pub pid: u16,
    // The mouse uses its connection's USB serial. The A50 supplies its own serial over HID.
    pub serial: UsbSerial,
    pub unit_id: Option<String>,
}

pub(crate) enum EditableSettings {
    Mouse(MouseSettings),
    Headset(Box<AstroSettings>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsScope {
    Mouse(Option<u16>),
    MouseButtons(Option<u16>),
    Headset(AstroSection),
}

impl SettingsScope {
    pub(crate) fn kind(self) -> DeviceKind {
        match self {
            Self::Mouse(_) | Self::MouseButtons(_) => DeviceKind::Mouse,
            Self::Headset(_) => DeviceKind::Headset,
        }
    }
}

pub(crate) struct RegisteredSettings {
    pub device: RegisteredPeripheral,
    pub scope: SettingsScope,
    pub values: EditableSettings,
}

pub(crate) enum PeripheralEdit {
    Mouse(MouseEdit),
    Headset(AstroEdit),
}

impl PeripheralEdit {
    fn kind(&self) -> DeviceKind {
        match self {
            Self::Mouse(_) => DeviceKind::Mouse,
            Self::Headset(_) => DeviceKind::Headset,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Connection {
    pub transport: Peripheral,
    pub serial: Option<UsbSerial>,
}

#[derive(Clone)]
pub struct Reading {
    pub english: &'static str,
    pub spanish: &'static str,
    pub value: String,
    spanish_value: Option<String>,
}

impl Reading {
    pub fn new(english: &'static str, spanish: &'static str, value: impl Into<String>) -> Self {
        Self {
            english,
            spanish,
            value: value.into(),
            spanish_value: None,
        }
    }

    pub(crate) fn localized(
        english: &'static str,
        spanish: &'static str,
        english_value: impl Into<String>,
        spanish_value: impl Into<String>,
    ) -> Self {
        Self {
            english,
            spanish,
            value: english_value.into(),
            spanish_value: Some(spanish_value.into()),
        }
    }

    pub fn value(&self, language: crate::language::Language) -> &str {
        match language {
            crate::language::Language::Spanish => {
                self.spanish_value.as_deref().unwrap_or(&self.value)
            }
            crate::language::Language::English => &self.value,
        }
    }
}

pub(super) fn usb_speed_label(speed: UsbSpeed, lang: Language) -> &'static str {
    match speed {
        UsbSpeed::Low => "Low Speed",
        UsbSpeed::Full => "Full Speed",
        UsbSpeed::High => "High Speed",
        UsbSpeed::Super => "SuperSpeed",
        UsbSpeed::Other(_) => lang.text("Unknown speed", "Velocidad desconocida"),
    }
}

pub(super) fn usb_transfer_label(transfer: Transfer, lang: Language) -> &'static str {
    match transfer {
        Transfer::Control => "Control",
        Transfer::Isochronous => lang.text("Isochronous", "Isócrono"),
        Transfer::Bulk => lang.text("Bulk", "Masivo"),
        Transfer::Interrupt => lang.text("Interrupt", "Interrupción"),
    }
}

fn usb_connection_reading(
    interface: &Interface,
    labels: (&'static str, &'static str),
) -> Option<Reading> {
    let usb = usb::connection(&interface.path, interface.vid, interface.pid)?;
    let describe = |lang| {
        let mut lines = vec![usb_speed_label(usb.speed, lang).to_owned()];
        for pipe in &usb.pipes {
            let transfer = usb_transfer_label(pipe.transfer, lang);
            let mut line = format!(
                "0x{:02X} · {transfer} · {} B",
                pipe.address, pipe.max_packet_bytes
            );
            if matches!(pipe.transfer, Transfer::Isochronous | Transfer::Interrupt) {
                line.push_str(&format!(" · bInterval {}", pipe.interval));
                if let Some(interval) = pipe.advertised_interval_us(usb.speed) {
                    line.push_str(&format!(" · {interval} µs"));
                }
            }
            lines.push(line);
        }
        lines.join("\n")
    };
    Some(Reading::localized(
        labels.0,
        labels.1,
        describe(Language::English),
        describe(Language::Spanish),
    ))
}

pub struct PeripheralSnapshot {
    pub readings: Vec<Reading>,
    pub profiles: Option<MouseProfiles>,
    pub details: Option<Vec<Reading>>,
    pub mouse_profile_memory: Option<MouseProfileMemory>,
}

pub struct HeadsetEqSlots {
    pub headphones: Vec<Reading>,
    pub microphone: Vec<Reading>,
    pub matches: Vec<Reading>,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    pub detected: Vec<Peripheral>,
    pub candidates: Vec<Connection>,
    pub registered: Vec<RegisteredPeripheral>,
    connected: Vec<DeviceKind>,
    unverified: Vec<DeviceKind>,
    mouse_model_pid: Option<u16>,
    mouse_connection: Option<Connection>,
}

impl Inventory {
    pub fn mouse_connection(&self) -> Option<&Connection> {
        self.mouse_connection.as_ref()
    }

    pub fn supports_mouse_profile_editing(&self) -> bool {
        self.mouse_model_pid == Some(Peripheral::Superlight2Usb.product_id())
    }

    pub fn registered(&self, kind: DeviceKind) -> Option<&RegisteredPeripheral> {
        self.registered.iter().find(|item| item.kind == kind)
    }

    pub fn connected(&self, kind: DeviceKind) -> bool {
        self.connected.contains(&kind)
    }

    pub fn detected(&self, kind: DeviceKind) -> bool {
        self.detected.iter().any(|device| device.kind() == kind)
    }

    pub fn mouse_model(&self) -> Option<Peripheral> {
        if let Some(mouse) = self.registered(DeviceKind::Mouse) {
            let pid = self.mouse_model_pid.unwrap_or(mouse.pid);
            return Peripheral::from_pid(pid).filter(|transport| transport.is_direct_mouse());
        }
        self.detected
            .iter()
            .copied()
            .find(|transport| transport.is_direct_mouse())
    }

    pub fn waiting_for_wireless_mouse(&self) -> bool {
        !self.connected(DeviceKind::Mouse)
            && self.unverified.contains(&DeviceKind::Mouse)
            && self
                .registered(DeviceKind::Mouse)
                .is_some_and(|mouse| mouse.pid == Peripheral::SuperlightReceiver.product_id())
    }

    pub fn retain_connections_from(&mut self, previous: &Self) {
        // A failed identity request can be a sleeping device or a busy HID transport.
        // Keep a previously verified connection through one inconclusive scan.
        for &kind in &self.unverified {
            if previous.connected(kind)
                && !previous.unverified.contains(&kind)
                && self.registered(kind) == previous.registered(kind)
            {
                self.connected.push(kind);
                if kind == DeviceKind::Mouse {
                    self.mouse_connection = previous.mouse_connection.clone();
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peripheral {
    Superlight2Usb,
    SuperlightDexUsb,
    SuperlightReceiver,
    A50Base,
}

impl Peripheral {
    pub const LOGITECH_VID: u16 = 0x046d;
    const ALL: [Self; 4] = [
        Self::Superlight2Usb,
        Self::SuperlightDexUsb,
        Self::SuperlightReceiver,
        Self::A50Base,
    ];

    pub fn product_id(self) -> u16 {
        match self {
            Self::Superlight2Usb => 0xc09b,
            Self::SuperlightDexUsb => 0xc0a0,
            Self::SuperlightReceiver => 0xc54d,
            Self::A50Base => 0x0b1c,
        }
    }

    fn is_direct_mouse(self) -> bool {
        matches!(self, Self::Superlight2Usb | Self::SuperlightDexUsb)
    }

    pub fn kind(self) -> DeviceKind {
        match self {
            Self::Superlight2Usb | Self::SuperlightDexUsb | Self::SuperlightReceiver => {
                DeviceKind::Mouse
            }
            Self::A50Base => DeviceKind::Headset,
        }
    }

    fn supports(self, interface: &Interface) -> bool {
        match self.kind() {
            DeviceKind::Mouse => mouse::supports(interface),
            DeviceKind::Headset => (interface.usage_page, interface.usage) == astro::COLLECTION,
        }
    }

    pub fn from_pid(pid: u16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|device| device.product_id() == pid)
    }

    fn enumerate(self) -> Result<Vec<Interface>, String> {
        corsair_hid::enumerate(Self::LOGITECH_VID, self.product_id())
            .map_err(|error| error.to_string())
    }
}

fn unique_interface<'a>(
    interfaces: &'a [Interface],
    transport: Peripheral,
    usb_serial: Option<&UsbSerial>,
) -> Option<&'a Interface> {
    let mut matching = interfaces.iter().filter(|interface| {
        (interface.vid, interface.pid) == (Peripheral::LOGITECH_VID, transport.product_id())
            && transport.supports(interface)
            && usb_serial.is_none_or(|serial| interface.serial.as_ref() == Some(serial))
    });
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

pub(super) fn registered_inventory() -> Result<Inventory, String> {
    let registered = registry::load().map_err(|error| error.to_string())?;
    let mouse_model_pid = registered
        .iter()
        .find(|device| device.kind == DeviceKind::Mouse)
        .and_then(registry::mouse_model)
        .map(Peripheral::product_id);
    Ok(Inventory {
        registered,
        mouse_model_pid,
        ..Inventory::default()
    })
}

pub fn discover() -> Result<Inventory, String> {
    registry::with_discovery(|registered| {
        let mouse_model = registered
            .iter()
            .find(|device| device.kind == DeviceKind::Mouse)
            .and_then(registry::mouse_model);
        discover_registered(
            registered,
            mouse_model,
            Peripheral::enumerate,
            astro::identify,
            mouse::identify,
        )
    })
}

fn discover_registered(
    registered: Vec<RegisteredPeripheral>,
    mouse_model: Option<Peripheral>,
    enumerate: impl Fn(Peripheral) -> Result<Vec<Interface>, String>,
    identify_astro: impl Fn(&Interface) -> Result<UsbSerial, String>,
    identify_mouse: impl Fn(&Interface, &UsbSerial) -> Result<mouse::MouseIdentity, String>,
) -> Result<Inventory, String> {
    let mut inventory = Inventory {
        registered,
        ..Inventory::default()
    };
    let mut mouse_interfaces = std::collections::BTreeMap::new();
    for transport in Peripheral::ALL {
        let interfaces = enumerate(transport)?;
        if !interfaces.is_empty() {
            inventory.detected.push(transport);
        }
        if transport == Peripheral::A50Base {
            if let Some(interface) = unique_interface(&interfaces, transport, None) {
                inventory.candidates.push(Connection {
                    transport,
                    serial: None,
                });
                if let Some(device) = inventory.registered(DeviceKind::Headset) {
                    match identify_astro(interface) {
                        Ok(serial) if serial == device.serial => {
                            inventory.connected.push(DeviceKind::Headset);
                        }
                        Err(_) => inventory.unverified.push(DeviceKind::Headset),
                        Ok(_) => {}
                    }
                }
            }
            continue;
        }
        for interface in interfaces
            .iter()
            .filter(|interface| transport.supports(interface))
        {
            let Some(serial) = &interface.serial else {
                continue;
            };
            if unique_interface(&interfaces, transport, Some(serial)).is_none() {
                continue;
            }
            inventory.candidates.push(Connection {
                transport,
                serial: Some(serial.clone()),
            });
        }
        mouse_interfaces.insert(transport.product_id(), interfaces);
    }
    if let Some(device) = inventory.registered(DeviceKind::Mouse) {
        match resolve_mouse_connection(
            device,
            mouse_model,
            |transport| {
                Ok(mouse_interfaces
                    .remove(&transport.product_id())
                    .unwrap_or_default())
            },
            identify_mouse,
        ) {
            Ok(Some(mouse)) => {
                inventory.mouse_model_pid = Some(mouse.identity.model_pid);
                inventory.mouse_connection =
                    Peripheral::from_pid(mouse.interface.pid).map(|transport| Connection {
                        transport,
                        serial: Some(mouse.serial),
                    });
                inventory.connected.push(DeviceKind::Mouse);
            }
            Err(_) => inventory.unverified.push(DeviceKind::Mouse),
            Ok(None) => {}
        }
    }
    inventory.candidates.sort_by(|left, right| {
        (left.transport.product_id(), &left.serial)
            .cmp(&(right.transport.product_id(), &right.serial))
    });
    Ok(inventory)
}

struct ResolvedMouse {
    interface: Interface,
    serial: UsbSerial,
    identity: mouse::MouseIdentity,
}

fn resolve_mouse_connection(
    device: &RegisteredPeripheral,
    model: Option<Peripheral>,
    mut enumerate: impl FnMut(Peripheral) -> Result<Vec<Interface>, String>,
    identify: impl Fn(&Interface, &UsbSerial) -> Result<mouse::MouseIdentity, String>,
) -> Result<Option<ResolvedMouse>, String> {
    let registered =
        Peripheral::from_pid(device.pid).ok_or("Unsupported registered mouse connection")?;
    let expected = device
        .unit_id
        .as_deref()
        .ok_or("Missing registered mouse ID")?;
    let model = Some(registered)
        .filter(|transport| transport.is_direct_mouse())
        .or(model);
    let expected_model = model.map(Peripheral::product_id);
    let matches_unit = |identity: &mouse::MouseIdentity| {
        identity.unit_id.eq_ignore_ascii_case(expected)
            && expected_model.is_none_or(|pid| pid == identity.model_pid)
    };
    let interfaces = enumerate(registered)?;
    let preferred = unique_interface(&interfaces, registered, Some(&device.serial))
        .map(|interface| {
            identify(interface, &device.serial).map(|identity| ResolvedMouse {
                interface: interface.clone(),
                serial: device.serial.clone(),
                identity,
            })
        })
        .transpose();
    if let Ok(Some(mouse)) = &preferred
        && matches_unit(&mouse.identity)
    {
        return preferred;
    }

    // The Unit ID is scoped to the model. A receiver registration needs its
    // previously verified model before any direct USB connection can match.
    let Some(model) = model else {
        return preferred.map(|_| None);
    };
    let alternate = if registered == Peripheral::SuperlightReceiver {
        model
    } else {
        Peripheral::SuperlightReceiver
    };
    let interfaces = enumerate(alternate)?;
    let mut resolved = None;
    for interface in &interfaces {
        let Some(serial) = &interface.serial else {
            continue;
        };
        if !serial.is_valid() || unique_interface(&interfaces, alternate, Some(serial)).is_none() {
            continue;
        }
        let Ok(identity) = identify(interface, serial) else {
            continue;
        };
        if matches_unit(&identity) {
            if resolved.is_some() {
                return Err(
                    "More than one Logitech connection matches the registered mouse".into(),
                );
            }
            resolved = Some(ResolvedMouse {
                interface: interface.clone(),
                serial: serial.clone(),
                identity,
            });
        }
    }
    if resolved.is_some() {
        return Ok(resolved);
    }
    preferred.map(|_| None)
}

fn connected_mouse(device: &RegisteredPeripheral) -> Result<ResolvedMouse, String> {
    resolve_mouse_connection(
        device,
        registry::mouse_model(device),
        Peripheral::enumerate,
        mouse::identify,
    )?
    .ok_or_else(|| "The registered mouse is disconnected or its connection is ambiguous".into())
}

pub fn register(connection: Connection) -> Result<(), String> {
    let kind = connection.transport.kind();
    if registry::load()
        .map_err(|error| error.to_string())?
        .iter()
        .any(|device| device.kind == kind)
    {
        return Err("Forget the existing registration before registering another unit".into());
    }
    let interfaces = connection.transport.enumerate()?;
    let interface = unique_interface(
        &interfaces,
        connection.transport,
        connection.serial.as_ref(),
    )
    .ok_or("The selected unit is disconnected or its connection is ambiguous")?;
    let (serial, unit_id, mouse_model) = match kind {
        DeviceKind::Mouse => {
            let serial = connection
                .serial
                .ok_or("A unique USB serial is required to register this mouse connection")?;
            let identity = mouse::identify(interface, &serial)?;
            (serial, Some(identity.unit_id), Some(identity.model_pid))
        }
        DeviceKind::Headset => (astro::identify(interface)?, None, None),
    };
    let device = RegisteredPeripheral {
        kind,
        pid: connection.transport.product_id(),
        serial,
        unit_id,
    };
    registry::update(kind, Some(device), mouse_model)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn forget(kind: DeviceKind) -> Result<(), String> {
    registry::update(kind, None, None)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn read(kind: DeviceKind, include_details: bool) -> Result<PeripheralSnapshot, String> {
    registry::with_current(|registered| read_registered(kind, registered, include_details))
}

fn read_registered(
    kind: DeviceKind,
    registered: Vec<RegisteredPeripheral>,
    include_details: bool,
) -> Result<PeripheralSnapshot, String> {
    let device = registered
        .into_iter()
        .find(|device| device.kind == kind)
        .ok_or("Register this physical unit in SPM before reading its settings")?;
    let (interface, mut snapshot) = match kind {
        DeviceKind::Mouse => {
            let mouse = connected_mouse(&device)?;
            let snapshot = mouse::read(
                &mouse.interface,
                &mouse.serial,
                &mouse.identity,
                include_details,
            )?;
            (mouse.interface, snapshot)
        }
        DeviceKind::Headset => {
            let interface = registered_headset_interface(&device)?;
            let snapshot = astro::read(&interface, &device.serial, include_details)?;
            (interface, snapshot)
        }
    };
    if let Some(details) = &mut snapshot.details {
        if interface.pid == Peripheral::SuperlightReceiver.product_id()
            && let Some(serial) = &interface.serial
            && let Ok(interfaces) = Peripheral::SuperlightReceiver.enumerate()
            && let Some(receiver_details) = receiver::details(&interfaces, serial)
        {
            details.extend(receiver_details);
        }
        details.push(Reading::new(
            "USB descriptor release",
            "Revisión del descriptor USB",
            format!("0x{:04X}", interface.usb_release),
        ));
        if let Some(product) = &interface.product {
            details.push(Reading::new("USB product", "Producto USB", product));
        }
    }
    Ok(snapshot)
}

pub fn select_mouse_profile(
    registered_mouse: &RegisteredPeripheral,
    expected: u16,
    target: u16,
) -> Result<Option<MouseProfiles>, String> {
    registry::with_current(|registered| {
        let device = registered
            .iter()
            .find(|device| device.kind == DeviceKind::Mouse && *device == registered_mouse)
            .ok_or("The registered mouse changed before selecting the profile")?;
        let mouse = connected_mouse(device)?;
        mouse::select_profile(
            &mouse.interface,
            &mouse.serial,
            &mouse.identity,
            expected,
            target,
        )
    })
}

pub(super) fn read_mouse_macro_storage(
    expected: &RegisteredPeripheral,
) -> Result<Option<usize>, String> {
    registry::with_current(|registered| {
        let device = registered
            .iter()
            .find(|device| device.kind == DeviceKind::Mouse && *device == expected)
            .ok_or("The registered mouse changed before checking its macro storage")?;
        let mouse = connected_mouse(device)?;
        mouse::read_macro_storage(&mouse.interface, &mouse.serial, &mouse.identity)
    })
}

fn registered_headset_interface(device: &RegisteredPeripheral) -> Result<Interface, String> {
    let transport = Peripheral::from_pid(device.pid).ok_or("Unsupported registered USB product")?;
    let interfaces = transport.enumerate()?;
    unique_interface(&interfaces, transport, None)
        .cloned()
        .ok_or_else(|| "The registered unit is disconnected or its connection is ambiguous".into())
}

pub(crate) fn read_editable_settings(scope: SettingsScope) -> Result<RegisteredSettings, String> {
    registry::with_current(|devices| {
        let device = devices
            .into_iter()
            .find(|device| device.kind == scope.kind())
            .ok_or("Register the peripheral before editing its settings")?;
        let values = match scope {
            SettingsScope::Mouse(target) | SettingsScope::MouseButtons(target) => {
                let mouse = connected_mouse(&device)?;
                EditableSettings::Mouse(mouse::read_editable(
                    &mouse.interface,
                    &mouse.serial,
                    &mouse.identity,
                    target,
                    matches!(scope, SettingsScope::MouseButtons(_)),
                )?)
            }
            SettingsScope::Headset(section) => {
                let interface = registered_headset_interface(&device)?;
                EditableSettings::Headset(Box::new(astro::read_editable(
                    &interface,
                    &device.serial,
                    section,
                )?))
            }
        };
        Ok(RegisteredSettings {
            device,
            scope,
            values,
        })
    })
}

pub(crate) fn apply_edit(
    expected: &RegisteredPeripheral,
    edit: PeripheralEdit,
) -> Result<(), String> {
    registry::with_current(|devices| {
        let device = devices
            .iter()
            .find(|device| device.kind == edit.kind() && *device == expected)
            .ok_or("The registered peripheral changed before the write")?;
        match edit {
            PeripheralEdit::Mouse(edit) => {
                let mouse = connected_mouse(device)?;
                mouse::apply_edit(&mouse.interface, &mouse.serial, &mouse.identity, edit)
            }
            PeripheralEdit::Headset(edit) => {
                let interface = registered_headset_interface(device)?;
                astro::apply_edit(&interface, &device.serial, edit)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse_interface(transport: Peripheral, serial: &str) -> Interface {
        Interface {
            vid: Peripheral::LOGITECH_VID,
            pid: transport.product_id(),
            interface_number: Some(2),
            usage_page: 0xff00,
            usage: 2,
            usb_release: 0,
            product: None,
            serial: UsbSerial::parse(serial),
            path: serial.into(),
        }
    }

    #[test]
    fn the_registered_mouse_reconnects_on_the_other_transport_without_reregistering() {
        let receiver = Peripheral::SuperlightReceiver;
        let wired = Peripheral::Superlight2Usb;
        let receiver_serial = "receiver-fixture";
        let wired_serial = "direct-fixture";
        for (original, original_serial, alternate, alternate_serial) in [
            (receiver, receiver_serial, wired, wired_serial),
            (wired, wired_serial, receiver, receiver_serial),
        ] {
            let registration = RegisteredPeripheral {
                kind: DeviceKind::Mouse,
                pid: original.product_id(),
                serial: UsbSerial::parse(original_serial).unwrap(),
                unit_id: Some("12ABCDEF".into()),
            };
            let verify = |_: &Interface, _: &UsbSerial| {
                Ok(mouse::MouseIdentity {
                    unit_id: "12abcdef".into(),
                    model_pid: wired.product_id(),
                })
            };
            let scan = |original_present| {
                discover_registered(
                    vec![registration.clone()],
                    Some(wired),
                    |transport| {
                        Ok(if transport == alternate {
                            vec![mouse_interface(alternate, alternate_serial)]
                        } else if transport == original && original_present {
                            vec![mouse_interface(original, original_serial)]
                        } else {
                            Vec::new()
                        })
                    },
                    |_| unreachable!(),
                    verify,
                )
                .unwrap()
            };
            let inventory = scan(false);
            assert_eq!(inventory.registered(DeviceKind::Mouse), Some(&registration));
            assert!(inventory.connected(DeviceKind::Mouse));
            assert_eq!(
                inventory.mouse_connection(),
                Some(&Connection {
                    transport: alternate,
                    serial: UsbSerial::parse(alternate_serial),
                })
            );
            assert_eq!(scan(true).mouse_connection().unwrap().transport, original);
        }
    }

    #[test]
    fn alternate_mouse_connection_requires_one_matching_unit_of_the_verified_model() {
        let wired = Peripheral::Superlight2Usb;
        let device = RegisteredPeripheral {
            kind: DeviceKind::Mouse,
            pid: Peripheral::SuperlightReceiver.product_id(),
            serial: UsbSerial::parse("receiver-fixture").unwrap(),
            unit_id: Some("12ABCDEF".into()),
        };
        let direct_interfaces = |transport| {
            Ok(if transport == wired {
                vec![
                    mouse_interface(wired, "direct-1"),
                    mouse_interface(wired, "direct-2"),
                ]
            } else {
                Vec::new()
            })
        };
        assert!(
            resolve_mouse_connection(&device, None, direct_interfaces, no_mouse_probe)
                .unwrap()
                .is_none()
        );
        let wrong_model = |_: &Interface, _: &UsbSerial| {
            Ok(mouse::MouseIdentity {
                unit_id: "12ABCDEF".into(),
                model_pid: Peripheral::SuperlightDexUsb.product_id(),
            })
        };
        assert!(
            resolve_mouse_connection(&device, Some(wired), direct_interfaces, wrong_model)
                .unwrap()
                .is_none()
        );
        let same_identity = |_: &Interface, _: &UsbSerial| {
            Ok(mouse::MouseIdentity {
                unit_id: "12ABCDEF".into(),
                model_pid: wired.product_id(),
            })
        };
        assert!(
            resolve_mouse_connection(&device, Some(wired), direct_interfaces, same_identity)
                .is_err()
        );
        let exact =
            resolve_mouse_connection(&device, Some(wired), direct_interfaces, |interface, _| {
                Ok(mouse::MouseIdentity {
                    unit_id: if interface.path == "direct-2" {
                        "12ABCDEF"
                    } else {
                        "12345678"
                    }
                    .into(),
                    model_pid: wired.product_id(),
                })
            })
            .unwrap()
            .unwrap();
        assert_eq!(exact.serial, UsbSerial::parse("direct-2").unwrap());
    }

    fn no_mouse_probe(_: &Interface, _: &UsbSerial) -> Result<mouse::MouseIdentity, String> {
        panic!("this fixture has no registered mouse interface");
    }

    #[test]
    fn remembers_registrations_when_devices_are_unplugged() -> Result<(), String> {
        let mouse = RegisteredPeripheral {
            kind: DeviceKind::Mouse,
            pid: Peripheral::SuperlightReceiver.product_id(),
            serial: UsbSerial::parse("receiver-fixture").unwrap(),
            unit_id: Some("12ABCDEF".into()),
        };
        let inventory = discover_registered(
            vec![mouse.clone()],
            None,
            |_| Ok(Vec::new()),
            |_| panic!("a disconnected headset has no interface to query"),
            no_mouse_probe,
        )?;
        assert_eq!(inventory.registered(DeviceKind::Mouse), Some(&mouse));
        assert!(!inventory.connected(DeviceKind::Mouse));
        assert!(!inventory.detected(DeviceKind::Mouse));
        Ok(())
    }

    #[test]
    fn a50_requires_its_reported_serial_even_on_the_same_usb_port() -> Result<(), String> {
        let headset = RegisteredPeripheral {
            kind: DeviceKind::Headset,
            pid: Peripheral::A50Base.product_id(),
            serial: UsbSerial::parse("1234TEST0000").unwrap(),
            unit_id: None,
        };
        let enumerate = |transport: Peripheral| {
            Ok(if transport == Peripheral::A50Base {
                vec![Interface {
                    vid: Peripheral::LOGITECH_VID,
                    pid: transport.product_id(),
                    interface_number: Some(8),
                    usage_page: astro::COLLECTION.0,
                    usage: astro::COLLECTION.1,
                    usb_release: 0,
                    product: None,
                    serial: None,
                    path: "test-interface".into(),
                }]
            } else {
                Vec::new()
            })
        };
        let unregistered = discover_registered(
            Vec::new(),
            None,
            enumerate,
            |_| panic!("discovery may only query the serial of an already registered headset"),
            no_mouse_probe,
        )?;
        assert!(unregistered.detected(DeviceKind::Headset));
        assert_eq!(unregistered.candidates.len(), 1);

        let inventory = discover_registered(
            vec![headset.clone()],
            None,
            enumerate,
            |_| UsbSerial::parse("1234TEST0001").ok_or_else(|| "invalid test serial".into()),
            no_mouse_probe,
        )?;
        assert_eq!(inventory.registered(DeviceKind::Headset), Some(&headset));
        assert!(inventory.detected(DeviceKind::Headset));
        assert!(!inventory.connected(DeviceKind::Headset));
        let inventory = discover_registered(
            vec![headset.clone()],
            None,
            enumerate,
            |_| Ok(headset.serial.clone()),
            no_mouse_probe,
        )?;
        assert!(inventory.connected(DeviceKind::Headset));
        Ok(())
    }

    #[test]
    fn a_missed_identity_reply_keeps_presence_until_confirmed() -> Result<(), String> {
        let kind = DeviceKind::Mouse;
        let transport = Peripheral::SuperlightReceiver;
        let mouse = RegisteredPeripheral {
            kind,
            pid: transport.product_id(),
            serial: UsbSerial::parse("receiver-fixture").unwrap(),
            unit_id: Some("12ABCDEF".into()),
        };
        let enumerate = |candidate: Peripheral| {
            Ok(if candidate == transport {
                vec![Interface {
                    vid: Peripheral::LOGITECH_VID,
                    pid: candidate.product_id(),
                    interface_number: Some(2),
                    usage_page: 0xff00,
                    usage: 2,
                    usb_release: 0,
                    product: None,
                    serial: Some(mouse.serial.clone()),
                    path: "test-receiver".into(),
                }]
            } else {
                Vec::new()
            })
        };
        let scan = |reply: Result<&str, String>| {
            discover_registered(
                vec![mouse.clone()],
                None,
                enumerate,
                |_| unreachable!(),
                |_, _| {
                    reply.clone().map(|id| mouse::MouseIdentity {
                        unit_id: id.into(),
                        model_pid: Peripheral::Superlight2Usb.product_id(),
                    })
                },
            )
        };
        let connected = scan(Ok("12ABCDEF"))?;
        assert!(connected.connected(kind));
        assert_eq!(connected.mouse_model(), Some(Peripheral::Superlight2Usb));
        let mut missed = scan(Err("timeout".into()))?;
        missed.retain_connections_from(&connected);
        assert!(missed.connected(kind));
        let mut missed_again = scan(Err("timeout".into()))?;
        missed_again.retain_connections_from(&missed);
        assert!(!missed_again.connected(kind));
        assert!(missed_again.waiting_for_wireless_mouse());

        let mut replacement = scan(Ok("87654321"))?;
        replacement.retain_connections_from(&connected);
        assert!(!replacement.connected(kind));
        assert!(!replacement.waiting_for_wireless_mouse());
        let mut unplugged = discover_registered(
            vec![mouse.clone()],
            None,
            |_| Ok(Vec::new()),
            |_| unreachable!(),
            no_mouse_probe,
        )?;
        unplugged.retain_connections_from(&connected);
        assert!(!unplugged.connected(kind));
        assert!(!unplugged.waiting_for_wireless_mouse());
        assert_eq!(unplugged.registered(kind), Some(&mouse));
        Ok(())
    }
}

use super::{PeripheralSnapshot, Reading};
use crate::language::Language;
use corsair_hid::{Interface, Native, UsbSerial, inspect};
use std::time::Duration;

mod device_modes;
mod onboard;
mod onboard_buttons;
mod settings;
pub use device_modes::{LightforceMode, MouseDeviceModes, SurfaceMode};
#[cfg(test)]
pub(crate) use onboard::tests::fixture as onboard_test_profile;
pub use onboard::{
    MouseOnboardSettings, MouseOnboardValues, MouseProfileBackup, MouseProfileRecoverySnapshot,
};
#[cfg(test)]
pub(crate) use onboard_buttons::ButtonAssignments;
pub(crate) use onboard_buttons::{ButtonAction, ButtonLayer, MacroChord, position_label};
pub(crate) use settings::MouseSoftwareChange;
pub use settings::{
    MouseDpiRange, MouseEdit, MouseLiftOff, MouseSensor, MouseSensorValue, MouseSettings,
};
pub(super) use settings::{apply_edit, read_editable};

const LOGITECH: u16 = 0x046d;
const RECEIVER: u16 = 0xc54d;
const SUPERLIGHT_2_USB: u16 = 0xc09b;
const SUPERLIGHT_2_DEX_USB: u16 = 0xc0a0;
const REPORT_LEN: usize = 20;
const REPORT_ID: u8 = 0x11;
const SOFTWARE_ID: u8 = 0x06;
const TIMEOUT: Duration = Duration::from_millis(750);
const FEATURE_SET: u16 = 0x0001;
const FEATURE_HIDDEN: u8 = 0x40;
const FEATURE_INTERNAL: u8 = 0x20;
const FEATURE_OBSOLETE: u8 = 0x80;
const ONBOARD_PROFILES: u16 = 0x8100;
const BUTTON_FILTER: u16 = 0x8110;
const BUNNY_HOPPING: u16 = 0x80e0;
const ANGLE_SNAPPING: u16 = 0x2230;
const PROFILE_DESCRIPTION: u8 = 0;
const SET_PROFILE_MODE: u8 = 1;
const GET_PROFILE_MODE: u8 = 2;
const SET_ACTIVE_PROFILE: u8 = 3;
const GET_ACTIVE_PROFILE: u8 = 4;
const READ_PROFILE_MEMORY: u8 = 5;
const GET_ACTIVE_PROFILE_RESOLUTION: u8 = 11;
const SET_ACTIVE_PROFILE_RESOLUTION: u8 = 12;
const ONBOARD_MODE: u8 = 1;
const HOST_MODE: u8 = 2;
const USER_DIRECTORY: u16 = 0x0000;
const ROM_DIRECTORY: u16 = 0x0100;
const MAX_PROFILE_SLOTS: u16 = 15;
const DEVICE_INFORMATION: u16 = 0x0003;
const DEVICE_TYPE_AND_NAME: u16 = 0x0005;
const UNIFIED_BATTERY: u16 = 0x1004;
const EXTENDED_DPI: u16 = 0x2202;
const SUPERLIGHT_2_MAX_DPI: u16 = 44_000;
const EXTENDED_REPORT_RATE: u16 = 0x8061;
const MODE_STATUS: u16 = 0x8090;
const EXTENDED_INTERVALS_US: [u32; 7] = [8000, 4000, 2000, 1000, 500, 250, 125];
const PROFILE_NAME_OFFSET: usize = 0xa0;
const PROFILE_NAME_BYTES: usize = 48;
const POWER_SAVE_TIMEOUT: usize = 0x2c;
const POWER_OFF_TIMEOUT: usize = 0x2e;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseProfiles {
    pub active: u16,
    pub available: Vec<u16>,
}

impl MouseProfiles {
    pub fn is_user_slot(sector: u16) -> bool {
        (1..ROM_DIRECTORY).contains(&sector)
    }

    pub fn user_slots(&self) -> impl Iterator<Item = u16> + '_ {
        self.available
            .iter()
            .copied()
            .filter(|&sector| Self::is_user_slot(sector))
    }
}

pub struct MouseProfileMemory {
    pub user_capacity: u8,
    pub factory_capacity: u8,
    pub user: Option<Vec<MouseProfileSlot>>,
    pub factory: Option<Vec<MouseProfileSlot>>,
}

pub struct MouseProfileSlot {
    pub sector: u16,
    pub directory_listed: bool,
    pub verified_by_copy: bool,
    pub name: Option<String>,
    pub settings: Option<Vec<Reading>>,
}

impl MouseProfileMemory {
    pub fn name(&self, sector: u16) -> Option<&str> {
        self.user
            .iter()
            .chain(&self.factory)
            .flatten()
            .find(|slot| slot.sector == sector)?
            .name
            .as_deref()
    }

    fn active_settings(&self, active: u16) -> Option<&[Reading]> {
        self.user
            .iter()
            .chain(&self.factory)
            .flatten()
            .find(|slot| slot.sector == active)?
            .settings
            .as_deref()
    }
}

#[derive(Clone, Copy)]
struct ProfileDirectoryEntry {
    sector: u16,
    enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct MouseIdentity {
    pub unit_id: String,
    pub model_pid: u16,
}

pub(super) fn supports(interface: &Interface) -> bool {
    if interface.vid != LOGITECH {
        return false;
    }
    let usage = (interface.usage_page, interface.usage);
    match interface.pid {
        RECEIVER => usage == (0xff00, 0x0002),
        SUPERLIGHT_2_USB | SUPERLIGHT_2_DEX_USB => {
            matches!(usage, (0xff00, 0x0002) | (0xff43, 0x0602 | 0x0202))
        }
        _ => false,
    }
}

pub(super) fn identify(interface: &Interface, serial: &UsbSerial) -> Result<MouseIdentity, String> {
    Mouse::open(interface, serial)?.identity()
}

pub(super) fn read_macro_storage(
    interface: &Interface,
    serial: &UsbSerial,
    expected: &MouseIdentity,
) -> Result<Option<usize>, String> {
    let (mut mouse, unit) = Mouse::open_registered(interface, serial, expected)?;
    if expected.model_pid != SUPERLIGHT_2_USB {
        return Ok(None);
    }
    let Some(index) = mouse.feature(ONBOARD_PROFILES)? else {
        return Ok(None);
    };
    let count = onboard::macro_storage_count(&mut mouse, index)?;
    if mouse.unit_id()? != unit {
        return Err("The Logitech mouse changed while checking its macro storage".into());
    }
    Ok(count)
}

pub(super) fn read(
    interface: &Interface,
    serial: &UsbSerial,
    expected: &MouseIdentity,
    include_details: bool,
) -> Result<PeripheralSnapshot, String> {
    let (mut mouse, unit) = Mouse::open_registered(interface, serial, expected)?;

    let mut readings = Vec::new();
    let battery_caps = mouse.battery(&mut readings)?;
    mouse.dpi(&mut readings)?;
    mouse.polling(&mut readings)?;
    let profiles = mouse.profile(&mut readings)?;
    if readings.is_empty() {
        return Err("The Logitech mouse returned no supported settings".into());
    }
    if mouse.unit_id()? != unit {
        return Err("The Logitech mouse changed while reading its settings".into());
    }
    let mut profile_memory = None;
    let details = include_details.then(|| {
        let mut details = mouse.details(profiles.as_ref(), &mut profile_memory);
        if let Some(capabilities) = battery_caps {
            details.push(battery_capabilities_reading(capabilities));
        }
        let usb_label = if interface.pid == RECEIVER {
            ("Receiver USB connection", "Conexión USB del receptor")
        } else {
            ("Mouse USB connection", "Conexión USB del ratón")
        };
        details.extend(super::usb_connection_reading(interface, usb_label));
        if mouse.unit_id().is_ok_and(|verified| verified == unit) {
            if let Some(reading) = mouse.live_bunny_hopping()
                && mouse.unit_id().is_ok_and(|verified| verified == unit)
            {
                details.push(reading);
            }
            details
        } else {
            profile_memory = None;
            Vec::new()
        }
    });
    Ok(PeripheralSnapshot {
        readings,
        profiles,
        details,
        mouse_profile_memory: profile_memory,
    })
}

pub(super) fn select_profile(
    interface: &Interface,
    serial: &UsbSerial,
    expected: &MouseIdentity,
    expected_current: u16,
    target: u16,
) -> Result<Option<MouseProfiles>, String> {
    let (mut mouse, unit) = Mouse::open_registered(interface, serial, expected)?;
    let index = mouse
        .feature(ONBOARD_PROFILES)?
        .ok_or("The Logitech mouse has no onboard profile feature")?;
    if mouse.request(index, GET_PROFILE_MODE, &[])?[0] != ONBOARD_MODE {
        return Err("The Logitech mouse is not in onboard mode".into());
    }
    let available = mouse
        .profile_directory(index)?
        .ok_or("Could not validate the Logitech onboard profile directory")?;
    if !available.contains(&target) {
        return Err("The requested Logitech onboard profile is unavailable".into());
    }
    if mouse.unit_id()? != unit {
        return Err("The Logitech mouse changed before selecting the profile".into());
    }
    if mouse.request(index, GET_PROFILE_MODE, &[])?[0] != ONBOARD_MODE
        || mouse.active_profile(index)? != expected_current
    {
        return Err("The Logitech onboard profile changed before selection".into());
    }
    if target != expected_current {
        mouse.request(index, SET_ACTIVE_PROFILE, &target.to_be_bytes())?;
    }
    if mouse.request(index, GET_PROFILE_MODE, &[])?[0] != ONBOARD_MODE
        || mouse.active_profile(index)? != target
        || mouse.unit_id()? != unit
    {
        return Err("The Logitech mouse did not confirm the requested onboard profile".into());
    }
    Ok(Some(MouseProfiles {
        active: target,
        available,
    }))
}

struct Mouse {
    transport: Native,
    pid: u16,
    address: u8,
    registered_model: Option<u16>,
}

type Payload = [u8; REPORT_LEN - 4];

fn feature_index(index: u8) -> Result<Option<u8>, String> {
    match index {
        0 => Ok(None),
        1..=0xfe if index != 0x8f => Ok(Some(index)),
        _ => Err("Invalid HID++ feature index".into()),
    }
}

fn public_feature_index(reply: &Payload) -> Result<Option<u8>, String> {
    let restricted = FEATURE_HIDDEN | FEATURE_INTERNAL | FEATURE_OBSOLETE;
    Ok(feature_index(reply[0])?.filter(|_| reply[1] & restricted == 0))
}

impl Mouse {
    fn open_registered(
        interface: &Interface,
        serial: &UsbSerial,
        expected: &MouseIdentity,
    ) -> Result<(Self, String), String> {
        if expected.unit_id.len() != 8
            || !expected
                .unit_id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Register the Logitech mouse unit before accessing its settings".into());
        }
        let mut mouse = Self::open(interface, serial)?;
        mouse.registered_model = Some(expected.model_pid);
        let unit = mouse.unit_id()?;
        if !unit.eq_ignore_ascii_case(&expected.unit_id) {
            return Err("The paired Logitech mouse does not match the registered unit".into());
        }
        Ok((mouse, unit))
    }

    fn open(interface: &Interface, serial: &UsbSerial) -> Result<Self, String> {
        if !supports(interface) || interface.serial.as_ref() != Some(serial) || !serial.is_valid() {
            return Err(
                "The selected Logitech HID collection does not match the USB serial".into(),
            );
        }
        let caps = inspect(interface).map_err(|error| error.to_string())?;
        if (caps.vid, caps.pid, caps.usage_page, caps.usage)
            != (
                interface.vid,
                interface.pid,
                interface.usage_page,
                interface.usage,
            )
            || usize::from(caps.input_bytes) != REPORT_LEN
            || usize::from(caps.output_bytes) != REPORT_LEN
        {
            return Err(
                "The selected Logitech collection does not support long HID++ reports".into(),
            );
        }
        let transport = Native::open_shared(interface, caps).map_err(|error| error.to_string())?;
        if transport
            .serial_number()
            .map_err(|error| error.to_string())?
            .as_ref()
            != Some(serial)
        {
            return Err("The open Logitech USB handle does not match the USB serial".into());
        }
        let address = if interface.pid == RECEIVER {
            0x01
        } else {
            0xff
        };
        Ok(Self {
            transport,
            pid: interface.pid,
            address,
            registered_model: None,
        })
    }

    // See Logitech's cpg-docs HID++ 2.0 packet format and Solaar's feature definitions.
    fn request(&mut self, index: u8, function: u8, args: &[u8]) -> Result<Payload, String> {
        let command = (function << 4) | SOFTWARE_ID;
        let mut request = [0; REPORT_LEN];
        request[..4].copy_from_slice(&[REPORT_ID, self.address, index, command]);
        request[4..4 + args.len()].copy_from_slice(args);
        let mut response = [0; REPORT_LEN];
        self.transport
            .exchange_matching(&request, &mut response, TIMEOUT, |frame| {
                is_reply(frame, self.address, index, command)
            })
            .map_err(|error| error.to_string())?;
        if matches!(response[2], 0xff | 0x8f) {
            return Err(format!("HID++ device error 0x{:02X}", response[5]));
        }
        let mut payload = [0; REPORT_LEN - 4];
        payload.copy_from_slice(&response[4..]);
        Ok(payload)
    }

    fn feature(&mut self, id: u16) -> Result<Option<u8>, String> {
        feature_index(self.request(0, 0, &id.to_be_bytes())?[0])
    }

    fn public_feature(&mut self, id: u16) -> Result<Option<u8>, String> {
        public_feature_index(&self.request(0, 0, &id.to_be_bytes())?)
    }

    fn unit_id(&mut self) -> Result<String, String> {
        self.identity().map(|identity| identity.unit_id)
    }

    fn identity(&mut self) -> Result<MouseIdentity, String> {
        let index = self
            .feature(DEVICE_INFORMATION)?
            .ok_or("The Logitech device has no Unit ID feature")?;
        let data = self.request(index, 0, &[])?;
        let identity = parse_identity(&data, self.pid)?;
        if self
            .registered_model
            .is_some_and(|model| identity.model_pid != model)
        {
            return Err("The Logitech mouse model changed on this connection".into());
        }
        Ok(identity)
    }

    fn details(
        &mut self,
        profiles: Option<&MouseProfiles>,
        profile_memory: &mut Option<MouseProfileMemory>,
    ) -> Vec<Reading> {
        let mut details = Vec::new();
        if let Ok(Some(index)) = self.feature(DEVICE_TYPE_AND_NAME)
            && let Some(name) = self.reported_name(index)
        {
            add(
                &mut details,
                "HID++ device name",
                "Nombre HID++ del dispositivo",
                name,
            );
        }
        if let Ok(Some(index)) = self.feature(DEVICE_INFORMATION)
            && let Ok(info) = self.request(index, 0, &[])
        {
            if let Some((wireless, usb)) = transport_ids(&info) {
                if let Some(product) = wireless {
                    add(
                        &mut details,
                        "Wireless model ID",
                        "ID del modelo inalámbrico",
                        format!("{product:04X}"),
                    );
                }
                if let Some(product) = usb {
                    add(
                        &mut details,
                        "Wired model ID",
                        "ID del modelo por cable",
                        format!("{product:04X}"),
                    );
                }
            }
            for layer in 0..info[0].min(12) {
                let Ok(firmware) = self.request(index, 1, &[layer]) else {
                    break;
                };
                if let Some(row) = firmware_reading(&firmware) {
                    details.push(row);
                }
            }
        }
        if let Ok(Some(index)) = self.feature(EXTENDED_REPORT_RATE)
            && let Ok(mask) = self.request(index, 1, &[])
        {
            let rates = EXTENDED_INTERVALS_US
                .iter()
                .enumerate()
                .filter(|(index, _)| mask[1] & (1 << index) != 0)
                .map(|(_, interval)| format_rate(*interval))
                .collect::<Vec<_>>();
            if !rates.is_empty() {
                add(
                    &mut details,
                    "Supported report rates",
                    "Tasas de sondeo disponibles",
                    rates.join(" · "),
                );
            }
        }
        if let Ok(Some(index)) = self.feature(MODE_STATUS)
            && let Ok(status) = self.request(index, 0, &[])
        {
            details.extend(mode_status_readings(status[1]));
        }
        if let Ok(Some(index)) = self.feature(BUTTON_FILTER) {
            self.button_filter_details(index, &mut details);
        }
        if let Ok(Some(index)) = self.feature(EXTENDED_DPI) {
            self.sensor_details(index, &mut details);
        }
        if let Ok(Some(index)) = self.feature(ONBOARD_PROFILES)
            && let Ok(description) = self.request(index, PROFILE_DESCRIPTION, &[])
            && description[0] == 1
        {
            add(
                &mut details,
                "User profile slots",
                "Ranuras de usuario",
                description[3].to_string(),
            );
            add(
                &mut details,
                "Factory profile slots",
                "Ranuras de fábrica",
                description[4].to_string(),
            );
            add(
                &mut details,
                "Profile button slots",
                "Botones configurables por perfil",
                description[5].to_string(),
            );
            add(
                &mut details,
                "Onboard profile format",
                "Formato de perfil integrado",
                description[1].to_string(),
            );
            add(
                &mut details,
                "Onboard memory geometry",
                "Sectores de memoria integrada",
                format!("{} × {} B", description[6], word(&description, 7)),
            );
            add(
                &mut details,
                "Onboard macro format",
                "Formato de macros integradas",
                description[2].to_string(),
            );
            *profile_memory = self.inspect_profile_memory(index, &description);
            if let Some(profiles) = profiles
                && let Some(memory) = profile_memory
                && let Some(settings) = memory.active_settings(profiles.active)
            {
                details.extend_from_slice(settings);
            }
        }
        const PING_TOKEN: u8 = 0xa7;
        if let Ok(reply) = self.request(0, 1, &[0, 0, PING_TOKEN])
            && reply[0] >= 2
            && reply[2] == PING_TOKEN
        {
            details.push(Reading::localized(
                "HID++ protocol",
                "Protocolo HID++",
                format!("{} · target software 0x{:02X}", reply[0], reply[1]),
                format!("{} · software de destino 0x{:02X}", reply[0], reply[1]),
            ));
        }
        if let Ok(Some(index)) = self.feature(FEATURE_SET)
            && let Ok(count) = self.request(index, 0, &[])
            && (1..=96).contains(&count[0])
        {
            let mut features = Vec::new();
            for entry in 1..=count[0] {
                let Ok(properties) = self.request(index, 1, &[entry]) else {
                    break;
                };
                features.push((word(&properties, 0), properties[3], properties[2]));
            }
            if !features.is_empty() {
                let caption = if features.len() == usize::from(count[0]) {
                    ("HID++ features", "Funciones HID++")
                } else {
                    (
                        "HID++ features (partial)",
                        "Funciones HID++ (lectura parcial)",
                    )
                };
                let table = features
                    .iter()
                    .map(|(id, version, flags)| {
                        if *flags == 0 {
                            format!("{id:04X} v{version}")
                        } else {
                            format!("{id:04X} v{version} [0x{flags:02X}]")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                add(&mut details, caption.0, caption.1, table);
                let hidden = features
                    .iter()
                    .filter(|(_, _, flags)| flags & FEATURE_HIDDEN != 0)
                    .count();
                details.push(Reading::localized(
                    "HID++ feature visibility",
                    "Visibilidad de funciones HID++",
                    format!("{hidden} marked hidden · {} read", features.len()),
                    format!("{hidden} marcadas como ocultas · {} leídas", features.len()),
                ));
            }
        }
        details
    }

    fn button_filter_details(&mut self, index: u8, details: &mut Vec<Reading>) {
        let Ok(count) = self.request(index, 0, &[]) else {
            return;
        };
        let count = usize::from(count[0]);
        if count == 0 {
            return;
        }
        add(
            details,
            "Buttons reported by filter",
            "Botones que informa el filtro",
            count.to_string(),
        );
        if count <= size_of::<Payload>()
            && let Ok(map) = self.request(index, 3, &[])
        {
            let entries = map[..count]
                .iter()
                .enumerate()
                .map(|(slot, id)| format!("{} = 0x{id:02X}", slot + 1))
                .collect::<Vec<_>>();
            add(
                details,
                "Button filter map",
                "Mapa del filtro de botones",
                entries.join(" · "),
            );
        }
    }

    fn live_bunny_hopping(&mut self) -> Option<Reading> {
        let index = self.feature(BUNNY_HOPPING).ok()??;
        // Lghub devices use function 1 to read the current 10 ms timeout.
        let reply = self.request(index, 1, &[]).ok()?;
        Some(live_bunny_hopping_reading(reply[0]))
    }

    fn reported_name(&mut self, index: u8) -> Option<String> {
        let length = usize::from(self.request(index, 0, &[]).ok()?[0]);
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            let response = self.request(index, 1, &[bytes.len() as u8]).ok()?;
            let remaining = length - bytes.len();
            bytes.extend_from_slice(&response[..remaining.min(response.len())]);
        }
        let name = std::str::from_utf8(&bytes)
            .ok()?
            .trim_end_matches('\0')
            .trim();
        (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
    }

    fn inspect_profile_memory(
        &mut self,
        index: u8,
        description: &Payload,
    ) -> Option<MouseProfileMemory> {
        let size = usize::from(word(description, 7));
        let format = description[1];
        if !(210..=512).contains(&size) || !matches!(format, 1..=5 | 7) {
            return None;
        }
        let read_settings = |data: &[u8]| {
            let name = stored_profile_name(checked_profile_content(data)?)
                .filter(|name| !name.trim().is_empty());
            let readings = profile_readings(
                format,
                data,
                usize::from(description[5]),
                description[9] & 3 == 2,
            );
            Some((name, readings))
        };
        let user_directory = self
            .directory_entries(index, USER_DIRECTORY, description)
            .ok()
            .flatten();
        let factory_directory = self
            .directory_entries(index, ROM_DIRECTORY, description)
            .ok()
            .flatten();
        let mut verified_user_data = Vec::new();
        let user = user_directory.as_ref().map(|directory| {
            let mut sectors: Vec<_> = directory
                .iter()
                .map(|entry| entry.sector)
                .filter(|&sector| sector < ROM_DIRECTORY)
                .collect();
            if format == 7 {
                // Format 7 also exposes user slots by number outside the directory.
                let last =
                    u16::from(description[3]).min(u16::from(description[6]).saturating_sub(1));
                sectors.extend(1..=last);
                sectors.sort_unstable();
                sectors.dedup();
            }
            sectors
                .into_iter()
                .map(|sector| {
                    let (name, settings) = self
                        .read_profile_bytes(index, sector, size, size, Vec::new())
                        .ok()
                        .and_then(|data| {
                            let (name, settings) = read_settings(&data)?;
                            verified_user_data.push(data);
                            Some((name, Some(settings)))
                        })
                        .unwrap_or_default();
                    MouseProfileSlot {
                        sector,
                        directory_listed: directory.iter().any(|entry| entry.sector == sector),
                        verified_by_copy: false,
                        name,
                        settings,
                    }
                })
                .collect()
        });
        let factory = factory_directory.map(|directory| {
            let mut sectors: Vec<_> = directory
                .iter()
                .map(|entry| entry.sector)
                .chain(user_directory.iter().flatten().map(|entry| entry.sector))
                .filter(|&sector| sector > ROM_DIRECTORY)
                .collect();
            sectors.sort_unstable();
            sectors.dedup();
            sectors
                .into_iter()
                .map(|sector| {
                    let mut verified_by_copy = false;
                    let (name, settings) = self
                        .read_profile_bytes(index, sector, size, size, Vec::new())
                        .ok()
                        .and_then(|data| {
                            let (name, settings) = if let Some(settings) = read_settings(&data) {
                                settings
                            } else {
                                let copy = matching_verified_profile(&data, &verified_user_data)?;
                                verified_by_copy = true;
                                read_settings(copy)?
                            };
                            Some((name, Some(settings)))
                        })
                        .unwrap_or_default();
                    MouseProfileSlot {
                        sector,
                        directory_listed: true,
                        verified_by_copy,
                        name,
                        settings,
                    }
                })
                .collect()
        });
        Some(MouseProfileMemory {
            user_capacity: description[3],
            factory_capacity: description[4],
            user,
            factory,
        })
    }

    fn battery(&mut self, readings: &mut Vec<Reading>) -> Result<Option<[u8; 2]>, String> {
        let (data, capabilities) = if let Some(index) = self.feature(UNIFIED_BATTERY)? {
            let caps = self.request(index, 0, &[])?;
            let data = self.request(index, 1, &[])?;
            if caps[1] & 0x02 != 0 && data[0] <= 100 {
                add(readings, "Battery", "Batería", format!("{}%", data[0]));
            }
            if let Some((en, es)) = reported_battery_level(caps[0], data[1]) {
                readings.push(Reading::localized(
                    "Battery level",
                    "Nivel de batería",
                    en,
                    es,
                ));
            }
            (data, Some([caps[0], caps[1]]))
        } else if let Some(index) = self.feature(0x1000)? {
            let data = self.request(index, 0, &[])?;
            if data[0] <= 100 {
                add(readings, "Battery", "Batería", format!("{}%", data[0]));
            }
            (data, None)
        } else {
            return Ok(None);
        };
        if let Some((en, es)) = battery_status(data[2]) {
            readings.push(Reading::localized(
                "Battery status",
                "Estado de la batería",
                en,
                es,
            ));
        }
        Ok(capabilities)
    }

    fn sensor_details(&mut self, index: u8, readings: &mut Vec<Reading>) {
        if let Ok(count) = self.request(index, 0, &[])
            && count[0] > 0
        {
            add(
                readings,
                "Motion sensors",
                "Sensores de movimiento",
                count[0].to_string(),
            );
        }
        let Ok(capabilities) = self.request(index, 1, &[0]) else {
            return;
        };
        if capabilities[0] != 0 {
            return;
        }
        if capabilities[1] > 0 {
            add(
                readings,
                "Sensor DPI levels",
                "Niveles DPI del sensor",
                capabilities[1].to_string(),
            );
        }
        let has_y_axis = capabilities[2] & 1 != 0;
        if let Ok(data) = self.request(index, 5, &[0])
            && data[0] == 0
        {
            for (supported, offset, english, spanish) in [
                (
                    true,
                    3,
                    "Default X sensitivity",
                    "Sensibilidad X predeterminada",
                ),
                (
                    has_y_axis,
                    7,
                    "Default Y sensitivity",
                    "Sensibilidad Y predeterminada",
                ),
            ] {
                if supported && let Some(dpi) = sensitivity(&data, offset) {
                    add(readings, english, spanish, format!("{dpi} DPI"));
                }
            }
        }
        let x_ranges = self.read_dpi_range(index, 0);
        let mut y_ranges = has_y_axis.then(|| self.read_dpi_range(index, 1)).flatten();
        let x_label = if x_ranges.is_some() && x_ranges == y_ranges {
            y_ranges = None;
            ("Supported X/Y sensitivity", "Sensibilidad X/Y admitida")
        } else {
            ("Supported X sensitivity", "Sensibilidad X admitida")
        };
        for (values, (english, spanish)) in [
            (x_ranges, x_label),
            (
                y_ranges,
                ("Supported Y sensitivity", "Sensibilidad Y admitida"),
            ),
        ] {
            if let Some(values) = values {
                readings.push(Reading::localized(
                    english,
                    spanish,
                    describe_dpi_range(&values, "step"),
                    describe_dpi_range(&values, "paso"),
                ));
            }
        }
    }

    fn read_dpi_range(&mut self, index: u8, axis: u8) -> Option<Vec<DpiRange>> {
        let mut bytes = Vec::new();
        for page in 0..16 {
            let reply = self.request(index, 2, &[0, axis, page]).ok()?;
            if reply[..3] != [0, axis, page] {
                return None;
            }
            bytes.extend_from_slice(&reply[3..]);
            if bytes.as_chunks::<2>().0.contains(&[0, 0]) {
                let values = decode_dpi_range(&bytes)?;
                return (!values.is_empty()).then_some(values);
            }
        }
        None
    }

    fn dpi(&mut self, readings: &mut Vec<Reading>) -> Result<(), String> {
        if let Some(index) = self.feature(EXTENDED_DPI)? {
            let flags = self.request(index, 1, &[0])?[2];
            let data = self.request(index, 5, &[0])?;
            if let Some(x) = sensitivity(&data, 1) {
                add(
                    readings,
                    "X sensitivity",
                    "Sensibilidad X",
                    format!("{x} DPI"),
                );
            }
            if flags & 1 != 0
                && let Some(y) = sensitivity(&data, 5)
            {
                add(
                    readings,
                    "Y sensitivity",
                    "Sensibilidad Y",
                    format!("{y} DPI"),
                );
            }
            // Both Superlight 2 variants encode their LOD levels as 1, 2 and 3.
            if flags & 2 != 0 && (1..=3).contains(&data[9]) {
                let value =
                    ["Low / Baja", "Medium / Media", "High / Alta"][usize::from(data[9] - 1)];
                add(
                    readings,
                    "Lift-off distance",
                    "Distancia de despegue",
                    value.to_owned(),
                );
            }
        } else if let Some(index) = self.feature(0x2201)? {
            let data = self.request(index, 2, &[0])?;
            if let Some(dpi) = sensitivity(&data, 1) {
                add(
                    readings,
                    "Sensitivity",
                    "Sensibilidad",
                    format!("{dpi} DPI"),
                );
            }
        }
        Ok(())
    }

    fn polling(&mut self, readings: &mut Vec<Reading>) -> Result<(), String> {
        let interval_us = if let Some(index) = self.feature(EXTENDED_REPORT_RATE)? {
            let level = self.request(index, 2, &[u8::from(self.pid == RECEIVER)])?[0];
            EXTENDED_INTERVALS_US.get(usize::from(level)).copied()
        } else if let Some(index) = self.feature(0x8060)? {
            let milliseconds = self.request(index, 1, &[])?[0];
            (1..=8)
                .contains(&milliseconds)
                .then(|| u32::from(milliseconds) * 1000)
        } else {
            None
        };
        if let Some(interval) = interval_us {
            add(
                readings,
                "Report rate",
                "Tasa de sondeo",
                format_rate(interval),
            );
        }
        Ok(())
    }

    fn profile(&mut self, readings: &mut Vec<Reading>) -> Result<Option<MouseProfiles>, String> {
        let Some(index) = self.feature(ONBOARD_PROFILES)? else {
            return Ok(None);
        };
        match self.request(index, GET_PROFILE_MODE, &[])?[0] {
            ONBOARD_MODE => {
                let active = self.active_profile(index)?;
                let value = match active {
                    1..=15 => active.to_string(),
                    0x101..=0x10f => format!("{} (ROM)", active - ROM_DIRECTORY),
                    _ => return Ok(None),
                };
                if let Ok(resolution) = self.request(index, GET_ACTIVE_PROFILE_RESOLUTION, &[])
                    && resolution[0] < 5
                {
                    add(
                        readings,
                        "Active DPI stage",
                        "Nivel DPI activo",
                        (resolution[0] + 1).to_string(),
                    );
                }
                // The active profile remains readable when directory discovery is unavailable.
                let profiles = self
                    .profile_directory(index)
                    .ok()
                    .flatten()
                    .map(|available| MouseProfiles { active, available });
                if profiles.is_none() {
                    add(readings, "Onboard profile", "Perfil integrado", value);
                }
                Ok(profiles)
            }
            HOST_MODE => {
                add(
                    readings,
                    "Profile control",
                    "Control de perfiles",
                    "USB host".to_owned(),
                );
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn active_profile(&mut self, index: u8) -> Result<u16, String> {
        Ok(word(&self.request(index, GET_ACTIVE_PROFILE, &[])?, 0))
    }

    fn profile_directory(&mut self, index: u8) -> Result<Option<Vec<u16>>, String> {
        let description = self.request(index, PROFILE_DESCRIPTION, &[])?;
        if description[0] != 1 {
            return Ok(None);
        }
        let Some(mut entries) = self.directory_entries(index, USER_DIRECTORY, &description)? else {
            return Ok(None);
        };
        // Empty user memory falls back to the factory directory, as in Solaar.
        if entries.is_empty() {
            let Some(factory) = self.directory_entries(index, ROM_DIRECTORY, &description)? else {
                return Ok(None);
            };
            entries = factory;
        }
        Ok(selectable_sectors(&entries))
    }

    fn directory_entries(
        &mut self,
        index: u8,
        sector: u16,
        description: &Payload,
    ) -> Result<Option<Vec<ProfileDirectoryEntry>>, String> {
        let slot_count = u16::from(description[if sector == USER_DIRECTORY { 3 } else { 4 }]);
        let sector_count = u16::from(description[6]);
        let sector_size = usize::from(word(description, 7));
        let directory_size = (usize::from(slot_count) + 1) * 4;
        if slot_count == 0 {
            return Ok(Some(Vec::new()));
        }
        if slot_count > MAX_PROFILE_SLOTS || sector_size < directory_size.max(size_of::<Payload>())
        {
            return Ok(None);
        }
        let data = self.read_profile_memory(index, sector, 0)?.to_vec();
        if data[..4] == [0; 4] {
            return Ok(Some(Vec::new()));
        }
        let data = self.read_profile_bytes(index, sector, sector_size, directory_size, data)?;
        Ok(decode_profile_directory(&data, slot_count, sector_count))
    }

    fn read_profile_bytes(
        &mut self,
        index: u8,
        sector: u16,
        sector_size: usize,
        length: usize,
        mut data: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        while data.len() < length {
            let offset = data.len().min(sector_size - size_of::<Payload>());
            let reply = self.read_profile_memory(index, sector, offset as u16)?;
            data.extend_from_slice(&reply[data.len() - offset..]);
        }
        Ok(data)
    }

    fn read_profile_memory(
        &mut self,
        index: u8,
        sector: u16,
        offset: u16,
    ) -> Result<Payload, String> {
        let [sector_high, sector_low] = sector.to_be_bytes();
        let [offset_high, offset_low] = offset.to_be_bytes();
        self.request(
            index,
            READ_PROFILE_MEMORY,
            &[sector_high, sector_low, offset_high, offset_low],
        )
    }
}

#[derive(Debug, Eq, PartialEq)]
enum DpiRange {
    Point(u16),
    Stepped { start: u16, step: u16, end: u16 },
}

fn decode_dpi_range(bytes: &[u8]) -> Option<Vec<DpiRange>> {
    let mut words = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
        .peekable();
    let mut result = Vec::new();
    let mut start = words.next()?;
    loop {
        if start == 0 {
            return Some(result);
        }
        if start >= 0xe000 {
            return None;
        }
        if let Some(marker @ 0xe000..=0xffff) = words.peek().copied() {
            words.next();
            let step = marker & 0x1fff;
            let end = words.next()?;
            if step == 0 || end <= start || end >= 0xe000 {
                return None;
            }
            result.push(DpiRange::Stepped { start, step, end });
            // Adjacent ranges may use the previous endpoint as their start.
            if words.peek().is_some_and(|&word| word >= 0xe000) {
                start = end;
                continue;
            }
        } else {
            result.push(DpiRange::Point(start));
        }
        start = words.next()?;
    }
}

fn describe_dpi_range(values: &[DpiRange], step_label: &str) -> String {
    values
        .iter()
        .map(|value| match value {
            DpiRange::Point(value) => format!("{value} DPI"),
            DpiRange::Stepped { start, step, end } => {
                format!("{start}–{end} DPI ({step_label} {step})")
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn selectable_sectors(entries: &[ProfileDirectoryEntry]) -> Option<Vec<u16>> {
    let available: Vec<_> = entries
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| entry.sector)
        .collect();
    (!available.is_empty()).then_some(available)
}

fn decode_profile_directory(
    data: &[u8],
    slot_count: u16,
    sector_count: u16,
) -> Option<Vec<ProfileDirectoryEntry>> {
    let mut entries: Vec<ProfileDirectoryEntry> = Vec::new();
    for entry in data
        .as_chunks::<4>()
        .0
        .iter()
        .take(usize::from(slot_count) + 1)
    {
        let sector = u16::from_be_bytes([entry[0], entry[1]]);
        if sector == u16::MAX {
            return Some(entries);
        }
        let valid_sector = match sector {
            1..=MAX_PROFILE_SLOTS => sector < sector_count,
            0x101..=0x10f => true,
            _ => false,
        };
        if !valid_sector
            || entries.len() == usize::from(slot_count)
            || entries.iter().any(|entry| entry.sector == sector)
            || entry[2] > 1
        {
            return None;
        }
        entries.push(ProfileDirectoryEntry {
            sector,
            enabled: entry[2] == 1,
        });
    }
    None
}

fn is_reply(frame: &[u8], address: u8, index: u8, command: u8) -> bool {
    if frame.len() != REPORT_LEN || frame[0] != REPORT_ID || frame[1] != address {
        return false;
    }
    match frame[2] {
        0xff | 0x8f => frame[3] == index && frame[4] == command,
        feature => feature == index && frame[3] == command,
    }
}

fn word(data: &Payload, offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

fn transport_ids(data: &Payload) -> Option<(Option<u16>, Option<u16>)> {
    // The feature packs only the present transport IDs into a six-byte Model ID.
    let transports = data[6] & 0x0f;
    if transports.count_ones() > 3 {
        return None;
    }
    let transport_id = |bit: u8| {
        (transports & bit != 0)
            .then(|| word(data, 7 + 2 * (transports & (bit - 1)).count_ones() as usize))
    };
    Some((transport_id(0x04), transport_id(0x08)))
}

fn parse_identity(data: &Payload, pid: u16) -> Result<MouseIdentity, String> {
    let unit = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
    if unit == 0 || unit == u32::MAX {
        return Err("Invalid Logitech mouse Unit ID".into());
    }
    let (wireless, usb) = transport_ids(data).ok_or("Invalid Logitech mouse Model ID")?;
    let model_pid = match (pid, wireless, usb) {
        (RECEIVER, Some(0x40a9), None | Some(SUPERLIGHT_2_USB))
        | (SUPERLIGHT_2_USB, None | Some(0x40a9), Some(SUPERLIGHT_2_USB)) => SUPERLIGHT_2_USB,
        (RECEIVER, Some(0x40b8), None | Some(SUPERLIGHT_2_DEX_USB))
        | (SUPERLIGHT_2_DEX_USB, None | Some(0x40b8), Some(SUPERLIGHT_2_DEX_USB)) => {
            SUPERLIGHT_2_DEX_USB
        }
        _ => return Err("The Logitech HID++ model is not a supported PRO X SUPERLIGHT 2".into()),
    };
    Ok(MouseIdentity {
        unit_id: format!("{unit:08X}"),
        model_pid,
    })
}

fn sensitivity(data: &Payload, offset: usize) -> Option<u16> {
    let current = word(data, offset);
    let value = if current == 0 {
        word(data, offset + 2)
    } else {
        current
    };
    (value > 0).then_some(value)
}

fn add(readings: &mut Vec<Reading>, english: &'static str, spanish: &'static str, value: String) {
    readings.push(Reading::new(english, spanish, value));
}

fn format_rate(interval_us: u32) -> String {
    let hz = 1_000_000_f64 / f64::from(interval_us);
    if hz.fract() == 0.0 {
        format!("{hz:.0} Hz")
    } else {
        format!("{hz:.1} Hz")
    }
}

fn mode_status_readings(status: u8) -> Vec<Reading> {
    let modes = MouseDeviceModes::decode(status);
    let mut readings = vec![Reading::localized(
        "LIGHTFORCE switch mode",
        "Modo de interruptores LIGHTFORCE",
        modes.switches.label(Language::English),
        modes.switches.label(Language::Spanish),
    )];
    if let Some(surface) = modes.surface {
        readings.push(Reading::localized(
            "Gaming surface mode",
            "Modo de superficie de juego",
            surface.label(Language::English),
            surface.label(Language::Spanish),
        ));
    }
    readings
}

fn battery_status(code: u8) -> Option<(&'static str, &'static str)> {
    match code {
        0 => Some(("Discharging", "En uso")),
        1 => Some(("Charging", "Cargando")),
        2 => Some(("Nearly full", "Casi llena")),
        3 => Some(("Full", "Llena")),
        4 => Some(("Slow charging", "Carga lenta")),
        5 => Some(("Invalid battery", "Batería no válida")),
        6 => Some(("Temperature error", "Error de temperatura")),
        _ => None,
    }
}

fn live_bunny_hopping_reading(code: u8) -> Reading {
    let (english, spanish) = ("Live Bunny Hopping", "Bunny Hopping en directo");
    match code {
        0 => Reading::localized(english, spanish, "Off", "Desactivado"),
        0xff => Reading::localized(
            english,
            spanish,
            "Unconfirmed state (0xFF)",
            "Estado sin confirmar (0xFF)",
        ),
        steps => Reading::new(english, spanish, format!("{} ms", u16::from(steps) * 10)),
    }
}

fn battery_capabilities_reading([levels, flags]: [u8; 2]) -> Reading {
    let mut english = Vec::new();
    let mut spanish = Vec::new();
    for (flag, label, translation) in [
        (0x01, "Rechargeable", "Recargable"),
        (0x02, "Percentage gauge", "Medidor porcentual"),
    ] {
        if flags & flag != 0 {
            english.push(label);
            spanish.push(translation);
        }
    }
    for code in [1, 2, 4, 8] {
        if let Some((label, translation)) = reported_battery_level(levels, code) {
            english.push(label);
            spanish.push(translation);
        }
    }
    if english.is_empty() {
        english.push("None reported");
        spanish.push("Sin capacidades declaradas");
    }
    Reading::localized(
        "Battery capabilities",
        "Capacidades de la batería",
        english.join(" · "),
        spanish.join(" · "),
    )
}

fn reported_battery_level(mask: u8, code: u8) -> Option<(&'static str, &'static str)> {
    if mask & code == 0 {
        return None;
    }
    match code {
        1 => Some(("Critical", "Crítico")),
        2 => Some(("Low", "Bajo")),
        4 => Some(("Good", "Bueno")),
        8 => Some(("Full", "Completo")),
        _ => None,
    }
}

fn firmware_reading(data: &Payload) -> Option<Reading> {
    let labels = match data[0] & 0x0f {
        0 => ("Mouse firmware", "Firmware del ratón"),
        1 => ("Bootloader", "Cargador de arranque"),
        2 => {
            return Some(Reading::new(
                "Hardware revision",
                "Revisión de hardware",
                data[1].to_string(),
            ));
        }
        _ => return None,
    };
    let prefix = std::str::from_utf8(&data[1..4])
        .ok()?
        .trim_end_matches('\0')
        .trim();
    if !prefix
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    let mut version = format!("{:02X}.{:02X}", data[4], data[5]);
    let build = word(data, 6);
    if build != 0 {
        version.push_str(&format!(".B{build:04X}"));
    }
    if !prefix.is_empty() {
        version.insert_str(0, prefix);
    }
    Some(Reading::new(labels.0, labels.1, version))
}

fn profile_crc(bytes: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let high_bit = crc & 0x8000 != 0;
            crc <<= 1;
            if high_bit {
                crc ^= 0x1021;
            }
        }
    }
    crc
}

fn checked_profile_content(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 210 {
        return None;
    }
    let (content, checksum) = data.split_last_chunk::<2>()?;
    (profile_crc(content) == u16::from_be_bytes(*checksum)).then_some(content)
}

fn matching_verified_profile<'a>(factory: &[u8], user_data: &'a [Vec<u8>]) -> Option<&'a [u8]> {
    let (content, checksum) = factory.split_last_chunk::<2>()?;
    if *checksum != [0xff; 2] {
        return None;
    }
    user_data
        .iter()
        .find(|user| checked_profile_content(user) == Some(content))
        .map(Vec::as_slice)
}

fn stored_profile_name(content: &[u8]) -> Option<String> {
    let name: Vec<_> = content[PROFILE_NAME_OFFSET..PROFILE_NAME_OFFSET + PROFILE_NAME_BYTES]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .take_while(|unit| !matches!(unit, 0 | 0xffff))
        .collect();
    String::from_utf16(&name)
        .ok()
        .filter(|name| !name.chars().any(char::is_control))
}

fn stored_timeout(content: &[u8], offset: usize) -> Option<u16> {
    let seconds = u16::from_le_bytes([content[offset], content[offset + 1]]);
    (seconds != u16::MAX).then_some(seconds)
}

fn profile_readings(format: u8, data: &[u8], buttons: usize, g_shift: bool) -> Vec<Reading> {
    let mut readings = Vec::new();
    let Some(content) = checked_profile_content(data) else {
        return readings;
    };
    if !matches!(format, 1..=5 | 7) {
        return readings;
    }
    if let Some(name) = stored_profile_name(content)
        && !name.trim().is_empty()
    {
        add(
            &mut readings,
            "Stored profile name",
            "Nombre del perfil guardado",
            name,
        );
    }
    if format == 7 {
        readings.extend(format_seven_settings(content));
        if buttons == 5 {
            readings.push(format_seven_bindings(content, false));
            if g_shift {
                readings.push(format_seven_bindings(content, true));
            }
        }
        return readings;
    }
    let dpi: [u16; 5] = std::array::from_fn(|index| {
        let start = 3 + index * 2;
        u16::from_le_bytes([content[start], content[start + 1]])
    });
    let stages = dpi
        .iter()
        .enumerate()
        .filter(|&(_, dpi)| (1..=44_000).contains(dpi))
        .map(|(index, dpi)| format!("{} · {dpi} DPI", index + 1))
        .collect::<Vec<_>>();
    if !stages.is_empty() {
        add(
            &mut readings,
            "Stored DPI stages",
            "Niveles de DPI guardados",
            stages.join(" / "),
        );
    }
    for (english, spanish, index) in [
        ("Default profile DPI", "DPI inicial del perfil", content[1]),
        (
            "Profile DPI Shift",
            "DPI alternativo del perfil",
            content[2],
        ),
    ] {
        if let Some(value) = dpi
            .get(usize::from(index))
            .filter(|&&value| (1..=44_000).contains(&value))
        {
            add(&mut readings, english, spanish, format!("{value} DPI"));
        }
    }
    readings
}

fn format_seven_settings(content: &[u8]) -> Vec<Reading> {
    let mut readings = Vec::new();
    for (english, spanish, code) in [
        (
            "Stored LIGHTSPEED rate",
            "Sondeo LIGHTSPEED guardado",
            content[0],
        ),
        ("Stored wired rate", "Sondeo por cable guardado", content[1]),
    ] {
        if let Some(&interval) = EXTENDED_INTERVALS_US.get(usize::from(code)) {
            add(&mut readings, english, spanish, format_rate(interval));
        }
    }

    let mut english = Vec::new();
    let mut spanish = Vec::new();
    let mut stages = [None; 5];
    for (index, band) in content[4..29].as_chunks::<5>().0.iter().enumerate() {
        let x = u16::from_le_bytes([band[0], band[1]]);
        let y = u16::from_le_bytes([band[2], band[3]]);
        let (height, altura) = match band[4] {
            1 => ("Low lift-off", "Despegue bajo"),
            2 => ("Medium lift-off", "Despegue medio"),
            3 => ("High lift-off", "Despegue alto"),
            _ => continue,
        };
        if !(100..=SUPERLIGHT_2_MAX_DPI).contains(&x) || !(100..=SUPERLIGHT_2_MAX_DPI).contains(&y)
        {
            continue;
        }
        stages[index] = Some((x, y));
        let dpi = format!("{} · {x} × {y} DPI", index + 1);
        english.push(format!("{dpi} ({height})"));
        spanish.push(format!("{dpi} ({altura})"));
    }
    if !english.is_empty() {
        readings.push(Reading::localized(
            "Stored DPI stages",
            "Niveles de DPI guardados",
            english.join(" / "),
            spanish.join(" / "),
        ));
    }
    for (english, spanish, index) in [
        ("Default profile DPI", "DPI inicial del perfil", content[2]),
        (
            "Profile DPI Shift",
            "DPI alternativo del perfil",
            content[3],
        ),
    ] {
        if let Some(Some((x, y))) = stages.get(usize::from(index)) {
            add(&mut readings, english, spanish, format!("{x} × {y} DPI"));
        }
    }

    // OpenMouse's Superlight 2 captures document these fields in the
    // checksum-verified format 7 sector. An erased field is unavailable.
    // https://github.com/OpenMouse-Project/mouse-protocol/blob/main/docs/logitech-onboard-profiles.md
    if let Some((english, spanish)) = match content[0x22] {
        0 => Some(("Off", "Desactivada")),
        1 => Some(("On", "Activada")),
        _ => None,
    } {
        readings.push(Reading::localized(
            "Stored angle snapping",
            "Rectificación de trayectoria guardada",
            english,
            spanish,
        ));
    }
    match content[0x25] {
        0 => readings.push(Reading::localized(
            "Stored Bunny Hopping",
            "Bunny Hopping guardado",
            "Off",
            "Desactivado",
        )),
        time @ 10..=100 => add(
            &mut readings,
            "Stored Bunny Hopping",
            "Bunny Hopping guardado",
            format!("{} ms", u16::from(time) * 10),
        ),
        _ => {}
    }
    for (english, spanish, offset) in [
        (
            "Stored power-save timeout",
            "Tiempo de ahorro guardado",
            POWER_SAVE_TIMEOUT,
        ),
        (
            "Stored power-off timeout",
            "Tiempo de apagado guardado",
            POWER_OFF_TIMEOUT,
        ),
    ] {
        if let Some(seconds) = stored_timeout(content, offset) {
            add(&mut readings, english, spanish, format!("{seconds} s"));
        }
    }
    readings
}

fn format_seven_bindings(content: &[u8], g_shift: bool) -> Reading {
    let start = if g_shift { 0x70 } else { 0x30 };
    let buttons = content[start..start + 20].as_chunks::<4>().0;
    let names = [
        ("Left", "Izquierdo"),
        ("Right", "Derecho"),
        ("Wheel click", "Clic de rueda"),
        ("Back", "Atrás"),
        ("Forward", "Adelante"),
    ];
    let render = |lang: Language, name_index: usize| {
        buttons
            .iter()
            .zip(names)
            .map(|(&report, name)| {
                let source = if name_index == 0 { name.0 } else { name.1 };
                let destination = describe_button(report, lang);
                format!("{source} = {destination}")
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let (english, spanish) = if g_shift {
        ("G-Shift bindings", "Asignaciones de G-Shift")
    } else {
        ("Button bindings", "Asignaciones de botones")
    };
    Reading::localized(
        english,
        spanish,
        render(Language::English, 0),
        render(Language::Spanish, 1),
    )
}

fn describe_button([kind, action, high, low]: [u8; 4], lang: Language) -> String {
    match (kind, action, high, low) {
        (0xff, 0xff, 0xff, 0xff) => lang.text("Unset", "Sin asignar").into(),
        (0x80, 0, 0, 0) => lang.text("Disabled", "Desactivado").into(),
        (0x80, 1, 0, mask) => match mask {
            1 => lang.text("Left click", "Clic izquierdo"),
            2 => lang.text("Right click", "Clic derecho"),
            4 => lang.text("Middle click", "Clic central"),
            8 => lang.text("Back", "Atrás"),
            16 => lang.text("Forward", "Adelante"),
            _ => {
                return format!(
                    "{} 0x{mask:02X}",
                    lang.text("Mouse buttons", "Botones del ratón")
                );
            }
        }
        .into(),
        (0x80, 2, modifiers, key) => onboard_buttons::shortcut_label(key, modifiers, lang),
        (0x80, 3, high, low) => {
            format!(
                "{} 0x{high:02X}{low:02X}",
                lang.text("Media control", "Control multimedia")
            )
        }
        (0x90, 0x05, _, _) => lang.text("Cycle DPI", "Cambiar nivel de DPI").into(),
        (0x90, 0x07, _, _) => "DPI Shift".into(),
        (0x90, 0x0a, _, _) => lang.text("Cycle profiles", "Cambiar de perfil").into(),
        (0x90, 0x0b, _, _) => "G-Shift".into(),
        (0x90, code, _, _) => format!("{} 0x{code:02X}", lang.text("Function", "Función")),
        (0x00..=0x2f, sector, high, low) => {
            format!(
                "Macro 0x{:X}{sector:02X}/0x{high:02X}{low:02X}",
                kind & 0x0f
            )
        }
        _ => format!("0x{kind:02X}{action:02X}{high:02X}{low:02X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_feature_discovery_rejects_restricted_flags_and_absent_indices() {
        let mut reply = [0; 16];
        assert_eq!(public_feature_index(&reply).unwrap(), None);
        reply[0] = 0x31;
        assert_eq!(public_feature_index(&reply).unwrap(), Some(0x31));
        for restricted in [FEATURE_HIDDEN, FEATURE_INTERNAL, FEATURE_OBSOLETE] {
            reply[1] = restricted;
            assert_eq!(public_feature_index(&reply).unwrap(), None);
        }
        reply[0] = 0x8f;
        assert!(public_feature_index(&reply).is_err());
    }

    #[test]
    fn live_bunny_hopping_distinguishes_off_from_an_unconfirmed_state() {
        assert_eq!(
            live_bunny_hopping_reading(0).value(Language::English),
            "Off"
        );
        assert_eq!(
            live_bunny_hopping_reading(254).value(Language::English),
            "2540 ms"
        );
        assert_eq!(
            live_bunny_hopping_reading(0xff).value(Language::Spanish),
            "Estado sin confirmar (0xFF)"
        );
    }

    #[test]
    fn decodes_the_extended_dpi_range_stream() {
        let bytes = [0, 100, 0xe0, 50, 0x7d, 0, 0, 0];
        let ranges = decode_dpi_range(&bytes).unwrap();
        assert_eq!(
            ranges,
            [DpiRange::Stepped {
                start: 100,
                step: 50,
                end: 32000
            }]
        );
        assert_eq!(
            describe_dpi_range(&ranges, "step"),
            "100–32000 DPI (step 50)"
        );
        assert!(decode_dpi_range(&bytes[..6]).is_none());
        assert!(decode_dpi_range(&[0, 100, 0xe0, 0, 0x7d, 0, 0, 0]).is_none());
        let discrete = decode_dpi_range(&[0, 100, 0, 200, 0, 0]).unwrap();
        assert_eq!(discrete, [DpiRange::Point(100), DpiRange::Point(200)]);
        let captured = [
            0, 100, 0xe0, 1, 0, 200, 0xe0, 2, 1, 244, 0xe0, 5, 3, 232, 0xe0, 10, 7, 208, 0xe0, 20,
            19, 136, 0xe0, 50, 39, 16, 0xe0, 100, 78, 32, 0xe0, 125, 125, 0, 0xe0, 200, 171, 224,
            0, 0,
        ];
        let ranges = decode_dpi_range(&captured).unwrap();
        assert_eq!(ranges.len(), 9);
        assert_eq!(
            ranges[0],
            DpiRange::Stepped {
                start: 100,
                step: 1,
                end: 200
            }
        );
        assert_eq!(
            ranges[8],
            DpiRange::Stepped {
                start: 32000,
                step: 200,
                end: 44000
            }
        );
    }

    #[test]
    fn decodes_firmware_records_and_reports_known_charge_states() {
        let mut data = [0; 16];
        data[1..4].copy_from_slice(b"MPR");
        data[4..8].copy_from_slice(&[0x32, 0x01, 0, 0x20]);
        let info = firmware_reading(&data).unwrap();
        assert_eq!(info.english, "Mouse firmware");
        assert_eq!(info.value, "MPR32.01.B0020");
        data[1] = 0xff;
        assert!(firmware_reading(&data).is_none());
        assert_eq!(battery_status(1), Some(("Charging", "Cargando")));
        assert_eq!(battery_status(0xff), None);
    }

    #[test]
    fn decodes_profile_name_and_dpi_only_for_a_complete_crc_checked_record() {
        assert_eq!(profile_crc(b"123456789"), 0x29b1);
        let mut sector = [0; 256];
        sector[1] = 1;
        sector[2] = 0;
        sector[3..7].copy_from_slice(&[0x20, 0x03, 0x40, 0x06]);
        sector[160..166].copy_from_slice(b"F\0P\0S\0");
        let checksum = profile_crc(&sector[..254]);
        sector[254..].copy_from_slice(&checksum.to_be_bytes());
        let readings = profile_readings(1, &sector, 5, false);
        assert_eq!(readings[0].value, "FPS");
        assert_eq!(readings[1].value, "1 · 800 DPI / 2 · 1600 DPI");
        assert_eq!(readings[2].value, "1600 DPI");
        assert_eq!(readings[3].value, "800 DPI");
        sector[3] = 1;
        assert!(profile_readings(1, &sector, 5, false).is_empty());
        assert!(profile_readings(1, &sector[..100], 5, false).is_empty());
    }

    #[test]
    fn reads_format_seven_xy_stages_and_per_transport_rates() {
        let mut sector = [0; 255];
        sector[..9].copy_from_slice(&[6, 3, 0, 0, 0x20, 0x03, 0x40, 0x06, 2]);
        sector[9..14].copy_from_slice(&[0xe0, 0xab, 0xe0, 0xab, 3]);
        sector[0x30..0x44].copy_from_slice(&[
            0x80, 1, 0, 1, 0x80, 1, 0, 2, 0x90, 5, 0, 0, 0x80, 2, 1, 6, 0xff, 0xff, 0xff, 0xff,
        ]);
        sector[0x70..0x84].fill(0xff);
        let checksum = profile_crc(&sector[..253]);
        sector[253..].copy_from_slice(&checksum.to_be_bytes());
        let readings = profile_readings(7, &sector, 5, true);
        assert_eq!(readings[0].value, "8000 Hz");
        assert_eq!(readings[1].value, "1000 Hz");
        assert_eq!(
            readings[2].value,
            "1 · 800 × 1600 DPI (Medium lift-off) / 2 · 44000 × 44000 DPI (High lift-off)"
        );
        assert_eq!(
            readings
                .iter()
                .find(|row| row.english == "Button bindings")
                .unwrap()
                .value,
            "Left = Left click · Right = Right click · Wheel click = Cycle DPI · Back = Ctrl+C · Forward = Unset"
        );
        assert!(readings.iter().any(|row| row.english == "G-Shift bindings"));
        assert!(profile_readings(8, &sector, 5, true).is_empty());
    }

    #[test]
    fn reads_format_seven_flags_and_timeouts_from_valid_profile() {
        let mut sector = [0xff; 255];
        sector[2..4].copy_from_slice(&[0, 1]);
        sector[4..14].copy_from_slice(&[0x20, 3, 0x40, 6, 2, 0x40, 6, 0x20, 3, 1]);
        sector[0x22] = 1;
        sector[0x25] = 10;
        sector[0x2c..0x30].copy_from_slice(&[60, 0, 44, 1]);
        let checksum = profile_crc(&sector[..253]);
        sector[253..].copy_from_slice(&checksum.to_be_bytes());
        let readings = profile_readings(7, &sector, 0, false);
        for (label, value) in [
            ("Default profile DPI", "800 × 1600 DPI"),
            ("Profile DPI Shift", "1600 × 800 DPI"),
            ("Stored angle snapping", "On"),
            ("Stored Bunny Hopping", "100 ms"),
            ("Stored power-save timeout", "60 s"),
            ("Stored power-off timeout", "300 s"),
        ] {
            assert_eq!(
                readings
                    .iter()
                    .find(|row| row.english == label)
                    .unwrap()
                    .value,
                value
            );
        }
        sector[0x22] = 0xff;
        sector[0x25] = 0xff;
        sector[0x2c..0x30].fill(0xff);
        let checksum = profile_crc(&sector[..253]);
        sector[253..].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(profile_readings(7, &sector, 0, false).len(), 3);
    }

    #[test]
    fn reads_lightforce_and_surface_independently() {
        let readings = mode_status_readings(0x84);
        assert_eq!(readings[0].value, "Optical");
        assert_eq!(readings[1].value, "Off");
        let readings = mode_status_readings(0x07);
        assert_eq!(readings[0].value, "Hybrid");
        assert_eq!(readings.len(), 1);
    }

    #[test]
    fn identifies_mouse_units_and_rejects_another_paired_model() {
        let mut info = [0; REPORT_LEN - 4];
        info[1..5].copy_from_slice(&[0x01, 0x23, 0xab, 0xcd]);
        info[6] = 0x0c;
        info[7..11].copy_from_slice(&[0x40, 0xa9, 0xc0, 0x9b]);
        let standard = MouseIdentity {
            unit_id: "0123ABCD".into(),
            model_pid: SUPERLIGHT_2_USB,
        };
        assert_eq!(parse_identity(&info, RECEIVER).unwrap(), standard);
        assert_eq!(parse_identity(&info, SUPERLIGHT_2_USB).unwrap(), standard);
        assert!(parse_identity(&info, SUPERLIGHT_2_DEX_USB).is_err());
        info[7..11].copy_from_slice(&[0x40, 0xb8, 0xc0, 0xa0]);
        assert_eq!(
            parse_identity(&info, RECEIVER).unwrap().model_pid,
            SUPERLIGHT_2_DEX_USB
        );
        info[8] = 0x93;
        assert!(parse_identity(&info, RECEIVER).is_err());
    }

    #[test]
    fn matches_only_replies_for_this_device_and_command() {
        let mut data = [0; REPORT_LEN];
        let command = 0x20 | SOFTWARE_ID;
        data[..4].copy_from_slice(&[REPORT_ID, 1, 7, command]);
        assert!(is_reply(&data, 1, 7, command));
        assert!(!is_reply(&data, 2, 7, command));
        data[3] = 0x20;
        assert!(!is_reply(&data, 1, 7, command));
        data[2..6].copy_from_slice(&[0xff, 7, command, 5]);
        assert!(is_reply(&data, 1, 7, command));
    }

    #[test]
    fn profile_directory_keeps_enabled_user_and_rom_sectors() {
        let directory = [
            0, 3, 1, 0, // enabled user sector
            0, 1, 0, 0, // disabled user sector
            1, 1, 1, 0, // enabled ROM sector
            0xff, 0xff, 0, 0, // end of directory
            0, 2, 1, 0, // ignored after end marker
        ];
        assert_eq!(
            decode_profile_directory(&directory, 5, 16)
                .and_then(|entries| selectable_sectors(&entries)),
            Some(vec![3, 0x101])
        );
        let entries = decode_profile_directory(&directory, 5, 16).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.sector, entry.enabled))
                .collect::<Vec<_>>(),
            vec![(3, true), (1, false), (0x101, true)]
        );
    }

    #[test]
    fn profile_directory_rejects_malformed_and_empty_choices() {
        let end = [0xff, 0xff, 0, 0];
        for invalid in [[0, 0, 1, 0], [0, 5, 1, 0], [1, 16, 1, 0], [0, 1, 2, 0]] {
            assert!(decode_profile_directory(&[invalid, end].concat(), 2, 5).is_none());
        }
        let enabled = [0, 1, 1, 0];
        let second = [0, 2, 1, 0];
        let disabled = [0, 1, 0, 0];
        assert!(decode_profile_directory(&[enabled, enabled, end].concat(), 2, 5).is_none());
        assert!(decode_profile_directory(&[enabled, second, end].concat(), 1, 5).is_none());
        assert!(decode_profile_directory(&enabled, 2, 5).is_none());
        let entries = decode_profile_directory(&[disabled, end].concat(), 2, 5).unwrap();
        assert!(selectable_sectors(&entries).is_none());
    }

    #[test]
    fn factory_checksum_placeholder_requires_an_identical_verified_copy() {
        let mut user = vec![0x80; 255];
        let checksum = profile_crc(&user[..253]);
        user[253..].copy_from_slice(&checksum.to_be_bytes());
        let mut factory = user.clone();
        factory[253..].fill(0xff);
        assert_eq!(
            matching_verified_profile(&factory, std::slice::from_ref(&user)),
            Some(user.as_slice())
        );
        factory[7] ^= 1;
        assert!(matching_verified_profile(&factory, std::slice::from_ref(&user)).is_none());
        factory[7] ^= 1;
        factory[253..].fill(0);
        assert!(matching_verified_profile(&factory, &[user]).is_none());
    }
}

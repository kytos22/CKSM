use std::time::Duration;

use corsair_hid::{Interface, Native, UsbSerial};

use super::{HeadsetEqSlots, PeripheralSnapshot, Reading};

mod settings;
pub(crate) use settings::{
    AstroEdit, AstroEqBand, AstroSection, AstroSettings, AstroStreamChannel,
};
pub(super) use settings::{apply_edit, read_editable};

// Protocol reference: https://github.com/Sapd/HeadsetControl/blob/4.3.0/lib/devices/logitech_astro_a50.hpp
pub(super) const COLLECTION: (u16, u16) = (0xff32, 0x0074);
const DEVICE: (u16, u16) = (0x046d, 0x0b1c);
const REPORT_SIZE: usize = 64;
const REPORT_ID: u8 = 0x02;
const MARKER: u8 = 0x0c;
// G HUB uses 0x0b for battery, hardware volume, and game/voice balance.
// Other handles can query different properties under the same command.
const GET_HANDLE: u8 = 0x0b;
// G HUB queries the base's factory serial at cold startup. Its reply starts
// with the serial length followed by 12 uppercase-alphanumeric ASCII bytes.
const SERIAL_COMMAND: u8 = 0x04;
const SERIAL_HANDLE: u8 = 0x2b;
const SERIAL_LENGTH: usize = 12;
const TIMEOUT: Duration = Duration::from_millis(300);
const EQ_COMMAND: u8 = 0x0d;
const EQ_BAND_BYTES: usize = 50;
const FIRMWARE_COMMAND: u8 = 0x04;
const FIRMWARE_HANDLE: u8 = 0x1b;

fn request(command: u8, handle: u8, selector: &[u8]) -> [u8; REPORT_SIZE] {
    let mut report = [0; REPORT_SIZE];
    report[..6].copy_from_slice(&[
        REPORT_ID,
        MARKER,
        3 + selector.len() as u8,
        0,
        command,
        handle,
    ]);
    report[6..6 + selector.len()].copy_from_slice(selector);
    report
}

fn decode_serial(reply: &[u8]) -> Option<UsbSerial> {
    if reply.len() != REPORT_SIZE
        || reply[..7]
            != [
                REPORT_ID,
                MARKER,
                0x10,
                0,
                SERIAL_COMMAND,
                SERIAL_HANDLE,
                0x0c,
            ]
    {
        return None;
    }
    let serial = &reply[7..7 + SERIAL_LENGTH];
    if serial == b"000000000000"
        || !serial
            .iter()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
    {
        return None;
    }
    UsbSerial::parse(std::str::from_utf8(serial).ok()?)
}

fn serial_on_handle(transport: &mut Native) -> Result<UsbSerial, String> {
    let mut response = [0; REPORT_SIZE];
    transport
        .exchange_matching(
            &request(SERIAL_COMMAND, SERIAL_HANDLE, &[]),
            &mut response,
            TIMEOUT,
            |reply| decode_serial(reply).is_some(),
        )
        .map_err(|error| error.to_string())?;
    decode_serial(&response).ok_or_else(|| "Invalid ASTRO A50 serial reply".into())
}

#[derive(Clone, Copy)]
enum Query {
    Battery,
    Firmware,
    Volume,
    Sidetone,
    BoomArm,
    GameVoice,
    StreamMix,
    HeadphoneEq,
    MicrophoneEq,
    BaseLights,
    NoiseGate,
    SleepTimeout,
    AlertSounds,
    Bluetooth,
    BluetoothName,
}

impl Query {
    // Handles for the same command can address different properties.
    fn route(self) -> (u8, u8, &'static [u8]) {
        match self {
            Self::Battery => (0x06, GET_HANDLE, &[]),
            Self::Firmware => (FIRMWARE_COMMAND, FIRMWARE_HANDLE, &[0]),
            Self::Volume => (0x08, GET_HANDLE, &[]),
            Self::Sidetone => (0x09, GET_HANDLE, &[]),
            Self::BoomArm => (0x0c, 0x2b, &[]),
            Self::GameVoice => (0x0a, GET_HANDLE, &[]),
            // StreamPort layout: HeadsetControlA50Gui a50gui.py, hid_get_transmission.
            Self::StreamMix => (0x0c, 0x5e, &[0]),
            Self::HeadphoneEq => (EQ_COMMAND, 0x1b, &[1, 3]),
            Self::MicrophoneEq => (EQ_COMMAND, 0x1b, &[0, 3]),
            Self::BaseLights => (0x0f, GET_HANDLE, &[]),
            Self::NoiseGate => (0x14, 0x1b, &[]),
            Self::SleepTimeout => (0x07, GET_HANDLE, &[]),
            Self::AlertSounds => (0x10, GET_HANDLE, &[]),
            Self::Bluetooth => (0x0e, GET_HANDLE, &[]),
            Self::BluetoothName => (0x0e, 0x2d, &[0]),
        }
    }

    fn request(self) -> [u8; REPORT_SIZE] {
        let (command, handle, selector) = self.route();
        request(command, handle, selector)
    }

    fn decode(self, reply: &[u8]) -> Option<Reading> {
        if reply.len() != REPORT_SIZE {
            return None;
        }
        let length = usize::from(reply[2]);
        let (command, handle, _) = self.route();
        let accepts_push = matches!(self, Self::Battery | Self::Volume | Self::GameVoice);
        if reply[0] != REPORT_ID
            || reply[1] != MARKER
            || reply[3] != 0
            || reply[4] != command
            || !(reply[5] == handle || accepts_push && reply[5] == 0)
            || length > REPORT_SIZE - 3
        {
            return None;
        }

        match self {
            Self::Firmware => {
                let component = decode_firmware_component(reply)?;
                (component.name == "main" && component.type_id == 0 && component.has_version())
                    .then(|| {
                        Reading::new("Main firmware", "Firmware principal", component.version())
                    })
            }
            Self::Battery if length >= 6 && reply[6] <= 100 => {
                let (english, spanish) = if reply[8] != 0 {
                    (
                        "Battery (docked / charging)",
                        "Batería (en la base / cargando)",
                    )
                } else {
                    ("Battery", "Batería")
                };
                Some(Reading::new(english, spanish, format!("{}%", reply[6])))
            }
            Self::Volume if length >= 6 && reply[8] <= 21 => Some(Reading::new(
                "Headset volume step",
                "Nivel de volumen de los auriculares",
                format!("{}/21", reply[8]),
            )),
            Self::Sidetone if length == 7 && reply[6..9] == [1, 1, 0xff] && reply[9] <= 6 => {
                Some(Reading::new(
                    "Microphone monitoring",
                    "Retorno del micrófono",
                    format!("{}/6", reply[9]),
                ))
            }
            Self::GameVoice if length >= 4 && reply[6] <= 12 => {
                let [game, voice] = game_voice_levels(reply[6]);
                Some(Reading::new(
                    "Game / voice mix",
                    "Mezcla de juego / voz",
                    format!("{game}% / {voice}%"),
                ))
            }
            Self::StreamMix if length == 18 => decode_stream_mix(&reply[6..21]),
            Self::BaseLights if length == 4 && reply[6] <= 100 => Some(Reading::new(
                "Base LED brightness",
                "Brillo LED de la base",
                format!("{}%", reply[6]),
            )),
            Self::NoiseGate if length == 4 => {
                let (english, spanish) = match reply[6] {
                    0 => ("Off", "Apagado"),
                    1 => ("Home", "Casa"),
                    2 => ("Night", "Noche"),
                    4 => ("Tournament", "Torneo"),
                    _ => return None,
                };
                Some(Reading::localized(
                    "Microphone noise gate",
                    "Puerta de ruido del micrófono",
                    english,
                    spanish,
                ))
            }
            Self::HeadphoneEq | Self::MicrophoneEq if length == 54 && reply[6] == 0 => {
                let curve = decode_eq_curve(&reply[7..7 + EQ_BAND_BYTES])?;
                let (english, spanish) = if matches!(self, Self::HeadphoneEq) {
                    ("Headphone EQ", "Ecualizador de auriculares")
                } else {
                    ("Microphone EQ", "Ecualizador del micrófono")
                };
                Some(Reading::new(english, spanish, curve))
            }
            Self::SleepTimeout if length == 5 && reply[6] == 60 => match reply[7] {
                0 => Some(Reading::localized(
                    "Auto sleep",
                    "Suspensión automática",
                    "Off",
                    "Desactivada",
                )),
                minutes @ (15 | 30 | 60) => Some(Reading::new(
                    "Auto sleep",
                    "Suspensión automática",
                    format!("{minutes} min"),
                )),
                _ => None,
            },
            Self::AlertSounds if length == 4 => {
                let (english, spanish) = match reply[6] {
                    0 => ("Off", "Desactivados"),
                    1 => ("All", "Todos"),
                    2 => ("Minimal", "Mínimos"),
                    _ => return None,
                };
                Some(Reading::localized(
                    "Alert sounds",
                    "Avisos sonoros",
                    english,
                    spanish,
                ))
            }
            Self::BoomArm if length == 7 && reply[6..9] == [0; 3] => {
                let (english, spanish) = match boom_arm_raised(reply[9]) {
                    Some(true) => ("Raised", "Levantado"),
                    Some(false) => ("Lowered", "Bajado"),
                    None => ("Unavailable", "No disponible"),
                };
                Some(Reading::localized(
                    "Microphone boom arm",
                    "Brazo del micrófono",
                    english,
                    spanish,
                ))
            }
            Self::Bluetooth if length == 4 => {
                let (english, spanish) = match reply[6] {
                    0 => ("Disconnected", "Desconectado"),
                    1 => ("Connected", "Conectado"),
                    _ => return None,
                };
                Some(Reading::localized(
                    "Bluetooth connection",
                    "Conexión Bluetooth",
                    english,
                    spanish,
                ))
            }
            Self::BluetoothName if length >= 5 => {
                let count = usize::from(reply[7]);
                let name = std::str::from_utf8(reply.get(8..3 + length)?.get(..count)?)
                    .ok()?
                    .trim_end_matches('\0');
                if name.trim().is_empty() || name.chars().any(char::is_control) {
                    return None;
                }
                Some(Reading::new(
                    "Bluetooth device",
                    "Dispositivo Bluetooth",
                    name,
                ))
            }
            _ => None,
        }
    }

    fn read(self, transport: &mut Native) -> Result<Reading, String> {
        self.decode(&self.read_reply(transport)?)
            .ok_or_else(|| "Invalid ASTRO A50 status reply".into())
    }

    fn read_reply(self, transport: &mut Native) -> Result<[u8; REPORT_SIZE], String> {
        let mut response = [0; REPORT_SIZE];
        transport
            .exchange_matching(&self.request(), &mut response, TIMEOUT, |reply| {
                self.decode(reply).is_some()
            })
            .map_err(|error| error.to_string())?;
        Ok(response)
    }
}

fn boom_arm_raised(status: u8) -> Option<bool> {
    // Bit 2 followed Bluetooth in both physical tests on firmware 1.3.24.
    match status {
        0x0a | 0x0e => Some(true),
        0x0b | 0x0f => Some(false),
        _ => None,
    }
}

pub(crate) fn game_voice_levels(balance: u8) -> [u16; 2] {
    // Both channels play at full level in the center. Only the opposite channel is attenuated.
    let level = u16::from(balance.min(12));
    [
        ((level * 100 + 3) / 6).min(100),
        (((12 - level) * 100 + 3) / 6).min(100),
    ]
}

fn decode_stream_mix(payload: &[u8]) -> Option<Reading> {
    // The five StreamPort channels use a 0–32 gain and an independent mute flag.
    let channels = [
        (0, "StreamPort output", "Salida StreamPort"),
        (4, "Microphone", "Micrófono"),
        (7, "Game", "Juego"),
        (10, "Bluetooth", "Bluetooth"),
        (13, "Voice", "Voz"),
    ];
    let mut english = Vec::new();
    let mut spanish = Vec::new();
    for (offset, channel, canal) in channels {
        let [gain, mute] = *payload.get(offset..)?.first_chunk::<2>()?;
        if gain > 32 || mute > 1 {
            return None;
        }
        let percent = (u16::from(gain) * 100 + 16) / 32;
        let (state, estado) = if mute == 1 {
            (" (muted)", " (silenciado)")
        } else {
            ("", "")
        };
        english.push(format!("{channel} · {percent}%{state}"));
        spanish.push(format!("{canal} · {percent}%{estado}"));
    }
    Some(Reading::localized(
        "StreamPort mix",
        "Mezcla de StreamPort",
        english.join("\n"),
        spanish.join("\n"),
    ))
}

fn read_bluetooth(interface: &Interface, serial: &UsbSerial) -> Option<Reading> {
    let mut transport = open(interface).ok()?;
    if serial_on_handle(&mut transport).ok()? != *serial {
        return None;
    }
    let response = Query::Bluetooth.read_reply(&mut transport).ok()?;
    let status = Query::Bluetooth.decode(&response)?;
    if serial_on_handle(&mut transport).ok()? != *serial {
        return None;
    }
    if response[6] == 1
        && let Ok(name) = Query::BluetoothName.read(&mut transport)
        && serial_on_handle(&mut transport).ok().as_ref() == Some(serial)
    {
        return Some(Reading::localized(
            status.english,
            status.spanish,
            format!("Connected · {}", name.value),
            format!("Conectado · {}", name.value),
        ));
    }
    Some(status)
}

struct FirmwareComponent<'a> {
    name: &'a str,
    type_id: u8,
    major: u8,
    minor: u8,
    patch: u16,
}

impl FirmwareComponent<'_> {
    fn version(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    fn has_version(&self) -> bool {
        !matches!((self.major, self.minor, self.patch), (0 | 0xf0, 0, 0))
    }
}

fn decode_firmware_component(reply: &[u8]) -> Option<FirmwareComponent<'_>> {
    if reply.len() != REPORT_SIZE
        || [reply[0], reply[1], reply[3], reply[4], reply[5]]
            != [REPORT_ID, MARKER, 0, FIRMWARE_COMMAND, FIRMWARE_HANDLE]
    {
        return None;
    }
    let [major, minor, patch_hi, patch_low, name_len, info @ ..] =
        reply.get(6..3 + usize::from(reply[2]))?
    else {
        return None;
    };
    let (name, &[type_id]) = info.split_at_checked(usize::from(*name_len))? else {
        return None;
    };
    if name.len() > 16 || !name.iter().all(u8::is_ascii_alphabetic) {
        return None;
    }
    Some(FirmwareComponent {
        name: std::str::from_utf8(name).ok()?,
        type_id,
        major: *major,
        minor: *minor,
        patch: u16::from_be_bytes([*patch_hi, *patch_low]),
    })
}

fn read_firmware_components(interface: &Interface, serial: &UsbSerial) -> Option<Reading> {
    let mut transport = open(interface).ok()?;
    if serial_on_handle(&mut transport).ok()? != *serial {
        return None;
    }
    let mut reply = [0; REPORT_SIZE];
    let mut english = Vec::new();
    let mut spanish = Vec::new();
    // All indices in this table answered on the registered base. Entries
    // with an unavailable version are ignored, including reserved ones.
    for selector in 1..=8 {
        transport
            .exchange_matching(
                &request(FIRMWARE_COMMAND, FIRMWARE_HANDLE, &[selector]),
                &mut reply,
                TIMEOUT,
                |reply| decode_firmware_component(reply).is_some(),
            )
            .ok()?;
        let component = decode_firmware_component(&reply)?;
        if component.has_version() {
            let version = component.version();
            let label = if component.name.is_empty() {
                String::new()
            } else {
                format!("{}, ", component.name)
            };
            english.push(format!(
                "{selector:02X} · {version} ({label}code {:02X})",
                component.type_id
            ));
            spanish.push(format!(
                "{selector:02X} · {version} ({label}código {:02X})",
                component.type_id
            ));
        }
    }
    let same_unit = serial_on_handle(&mut transport).ok()? == *serial;
    (same_unit && !english.is_empty()).then(|| {
        Reading::localized(
            "Additional firmware versions",
            "Versiones adicionales de firmware",
            english.join("\n"),
            spanish.join("\n"),
        )
    })
}

fn decode_eq_curve(data: &[u8]) -> Option<String> {
    Some(format_eq_curve(settings::parse_eq_bands(data)?))
}

fn format_eq_curve(bands: [AstroEqBand; 10]) -> String {
    let labels = bands.map(
        |AstroEqBand {
             frequency,
             q_steps,
             gain_steps,
         }| {
            let gain = f32::from(gain_steps) / 20.0;
            let mut label = format!("{frequency} Hz {gain:+.2} dB");
            if q_steps > 0 {
                let q = f32::from(q_steps) / 32.0;
                label.push_str(&format!(" (Q {q:.2})"));
            }
            label
        },
    );
    labels.join(" · ")
}

fn decode_eq_last_slot(reply: &[u8]) -> Option<u8> {
    let limit = *reply.get(6)?;
    (reply.len() == REPORT_SIZE
        && reply[..6] == [REPORT_ID, MARKER, 4, 0, EQ_COMMAND, 0x3b]
        && limit <= 3)
        .then_some(limit)
}

fn decode_eq_slot(reply: &[u8]) -> Option<[u8; EQ_BAND_BYTES]> {
    if reply.len() != REPORT_SIZE || reply[..6] != [REPORT_ID, MARKER, 53, 0, EQ_COMMAND, 0x5b] {
        return None;
    }
    let data: [u8; EQ_BAND_BYTES] = reply[6..6 + EQ_BAND_BYTES].try_into().ok()?;
    settings::parse_eq_bands(&data)?;
    Some(data)
}

fn read_eq_bank(
    interface: &Interface,
    serial: &UsbSerial,
    channel: u8,
) -> Option<[Option<[u8; EQ_BAND_BYTES]>; 4]> {
    let mut transport = open(interface).ok()?;
    if serial_on_handle(&mut transport).ok()? != *serial {
        return None;
    }
    let mut reply = [0; REPORT_SIZE];
    transport
        .exchange_matching(
            &request(EQ_COMMAND, 0x3b, &[channel]),
            &mut reply,
            TIMEOUT,
            |reply| decode_eq_last_slot(reply).is_some(),
        )
        .ok()?;
    let last = decode_eq_last_slot(&reply)?;
    let mut bank = [None; 4];
    for (slot, entry) in bank.iter_mut().enumerate().take(usize::from(last) + 1) {
        transport
            .exchange_matching(
                &request(EQ_COMMAND, 0x5b, &[channel, slot as u8]),
                &mut reply,
                TIMEOUT,
                |reply| decode_eq_slot(reply).is_some(),
            )
            .ok()?;
        *entry = decode_eq_slot(&reply);
    }
    (serial_on_handle(&mut transport).ok()? == *serial).then_some(bank)
}

fn describe_eq_slots(
    channel: u8,
    active: Option<[AstroEqBand; 10]>,
    bank: [Option<[AstroEqBand; 10]>; 4],
) -> (Vec<Reading>, Reading) {
    let mut slots = Vec::new();
    let mut matching_slots = Vec::new();
    for ((english, spanish), stored) in [
        ("Slot 1", "Ranura 1"),
        ("Slot 2", "Ranura 2"),
        ("Slot 3", "Ranura 3"),
        ("Slot 4", "Ranura 4"),
    ]
    .into_iter()
    .zip(bank)
    {
        let Some(bands) = stored else {
            continue;
        };
        let curve = format_eq_curve(bands);
        let flat = bands.iter().all(|band| band.gain_steps == 0);
        slots.push(if flat {
            Reading::localized(
                english,
                spanish,
                format!("Flat curve\n{curve}"),
                format!("Curva plana\n{curve}"),
            )
        } else {
            Reading::new(english, spanish, curve)
        });
        if active == Some(bands) {
            matching_slots.push((english, spanish));
        }
    }
    let matches = eq_match_reading(
        channel,
        (active.is_some() && !slots.is_empty()).then_some(matching_slots.as_slice()),
    );
    (slots, matches)
}

impl AstroSettings {
    pub(crate) fn describe_eq_slots(&self) -> HeadsetEqSlots {
        let (headphones, headphone_match) =
            describe_eq_slots(1, self.headphone_eq, self.headphone_eq_slots);
        let (microphone, microphone_match) =
            describe_eq_slots(0, self.microphone_eq, self.microphone_eq_slots);
        HeadsetEqSlots {
            headphones,
            microphone,
            matches: vec![headphone_match, microphone_match],
        }
    }
}

fn eq_match_reading(channel: u8, matches: Option<&[(&str, &str)]>) -> Reading {
    let (english, spanish) = if channel == 1 {
        ("Headphone EQ match", "Coincidencia de EQ de auriculares")
    } else {
        ("Microphone EQ match", "Coincidencia de EQ del micrófono")
    };
    match matches {
        Some(slots) if !slots.is_empty() => Reading::localized(
            english,
            spanish,
            slots
                .iter()
                .map(|slot| slot.0)
                .collect::<Vec<_>>()
                .join(" · "),
            slots
                .iter()
                .map(|slot| slot.1)
                .collect::<Vec<_>>()
                .join(" · "),
        ),
        Some(_) => Reading::localized(
            english,
            spanish,
            "No matching slot",
            "Sin ranura coincidente",
        ),
        None => Reading::localized(english, spanish, "Unavailable", "No disponible"),
    }
}

fn open(interface: &Interface) -> Result<Native, String> {
    if (interface.vid, interface.pid) != DEVICE
        || (interface.usage_page, interface.usage) != COLLECTION
    {
        return Err("ASTRO A50 HID collection mismatch".into());
    }
    let caps = corsair_hid::inspect(interface).map_err(|error| error.to_string())?;
    if (caps.vid, caps.pid) != DEVICE
        || (caps.usage_page, caps.usage) != COLLECTION
        || usize::from(caps.input_bytes) != REPORT_SIZE
        || usize::from(caps.output_bytes) != REPORT_SIZE
    {
        return Err("ASTRO A50 HID report layout mismatch".into());
    }
    Native::open(interface, caps).map_err(|error| error.to_string())
}

pub(super) fn identify(interface: &Interface) -> Result<UsbSerial, String> {
    serial_on_handle(&mut open(interface)?)
}

fn read_verified_reply(
    interface: &Interface,
    serial: &UsbSerial,
    query: Query,
) -> Option<[u8; REPORT_SIZE]> {
    let mut transport = open(interface).ok()?;
    if serial_on_handle(&mut transport).ok()? != *serial {
        return None;
    }
    let reply = query.read_reply(&mut transport).ok()?;
    (serial_on_handle(&mut transport).ok()? == *serial).then_some(reply)
}

pub(super) fn read(
    interface: &Interface,
    serial: &UsbSerial,
    include_details: bool,
) -> Result<PeripheralSnapshot, String> {
    if !serial.is_valid() {
        return Err("Invalid registered ASTRO A50 serial".into());
    }
    if identify(interface)? != *serial {
        return Err("ASTRO A50 serial mismatch".into());
    }

    // A timeout closes its HID session. Query each value on its own verified
    // session so a missing reply cannot suppress the other values.
    let battery = read_verified_reply(interface, serial, Query::Battery);
    let mut readings: Vec<_> = battery
        .as_ref()
        .and_then(|reply| Query::Battery.decode(reply))
        .into_iter()
        .collect();
    readings.extend(
        [Query::Volume, Query::GameVoice]
            .into_iter()
            .filter_map(|query| query.decode(&read_verified_reply(interface, serial, query)?)),
    );
    if readings.is_empty() && identify(interface)? != *serial {
        return Err("ASTRO A50 serial changed during the read".into());
    }
    let details = include_details.then(|| {
        let mut readings = [
            Query::Firmware,
            Query::Sidetone,
            Query::BoomArm,
            Query::StreamMix,
            Query::BaseLights,
            Query::NoiseGate,
            Query::SleepTimeout,
            Query::AlertSounds,
            Query::Bluetooth,
            Query::HeadphoneEq,
            Query::MicrophoneEq,
        ]
        .into_iter()
        .filter_map(|query| {
            if matches!(query, Query::Bluetooth) {
                return read_bluetooth(interface, serial);
            }
            query.decode(&read_verified_reply(interface, serial, query)?)
        })
        .collect::<Vec<_>>();
        if let Some(reply) = battery {
            let [primary, secondary, dock] = [reply[6], reply[7], reply[8]];
            readings.push(Reading::localized(
                "Battery report",
                "Informe de batería",
                format!("{primary}% · secondary byte {secondary} · dock flag 0x{dock:02X}"),
                format!(
                    "{primary}% · byte secundario {secondary} · indicador de base 0x{dock:02X}"
                ),
            ));
        }
        readings.extend(windows_connection_readings(interface, serial));
        if let Some(components) = read_firmware_components(interface, serial) {
            readings.push(components);
        }
        readings
    });
    Ok(PeripheralSnapshot {
        readings,
        profiles: None,
        details,
        mouse_profile_memory: None,
    })
}

fn windows_connection_readings(interface: &Interface, serial: &UsbSerial) -> Vec<Reading> {
    use corsair_hid::audio::DefaultRole;

    let read = || {
        let mut transport = open(interface).ok()?;
        if serial_on_handle(&mut transport).ok()? != *serial {
            return None;
        }
        let endpoints = corsair_hid::audio::endpoints(interface);
        let usb = super::usb_connection_reading(
            interface,
            ("Base station USB connection", "Conexión USB de la base"),
        );
        (serial_on_handle(&mut transport).ok()? == *serial).then_some((endpoints, usb))
    };
    let describe = |endpoints: &[corsair_hid::audio::Endpoint], spanish| {
        endpoints
            .iter()
            .map(|endpoint| {
                let direction = match (endpoint.capture, spanish) {
                    (true, false) => "Capture",
                    (true, true) => "Grabación",
                    (false, false) => "Playback",
                    (false, true) => "Reproducción",
                };
                let mut row = format!("{} · {direction}", endpoint.name);
                if !endpoint.default_roles.is_empty() {
                    let roles: Vec<_> = endpoint
                        .default_roles
                        .iter()
                        .map(|role| match (role, spanish) {
                            (DefaultRole::System, false) => "system",
                            (DefaultRole::System, true) => "sistema",
                            (DefaultRole::Multimedia, _) => "multimedia",
                            (DefaultRole::Communications, false) => "communications",
                            (DefaultRole::Communications, true) => "comunicaciones",
                        })
                        .collect();
                    let label = if spanish { "Predeterminado" } else { "Default" };
                    row.push_str(&format!(" · {label} ({})", roles.join(", ")));
                }
                if let Some(format) = &endpoint.format {
                    let channels = if spanish { "can." } else { "ch" };
                    row.push_str(&format!(
                        " · {} Hz / {} bit / {} {channels}",
                        format.samples_per_second, format.bits_per_sample, format.channels
                    ));
                }
                if let Some(volume) = endpoint.volume_percent {
                    row.push_str(&format!(" · {volume}%"));
                }
                if let Some(muted) = endpoint.muted {
                    row.push_str(match (muted, spanish) {
                        (true, false) => " · Muted",
                        (true, true) => " · Silenciado",
                        (false, false) => " · Unmuted",
                        (false, true) => " · Sin silenciar",
                    });
                }
                row
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (endpoints, usb) = read().unwrap_or_default();
    let (english, spanish) = match endpoints {
        Some(endpoints) if !endpoints.is_empty() => {
            (describe(&endpoints, false), describe(&endpoints, true))
        }
        Some(_) => ("No active channels".into(), "Sin canales activos".into()),
        None => ("Unavailable".into(), "No disponible".into()),
    };
    let mut readings = vec![Reading::localized(
        "Windows audio channels",
        "Canales de audio de Windows",
        english,
        spanish,
    )];
    readings.extend(usb);
    readings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8]) -> [u8; REPORT_SIZE] {
        let mut report = [0; REPORT_SIZE];
        report[..bytes.len()].copy_from_slice(bytes);
        report
    }

    #[test]
    fn requests_have_only_get_headers() {
        assert_eq!(
            request(SERIAL_COMMAND, SERIAL_HANDLE, &[]),
            frame(&[0x02, 0x0c, 3, 0, 0x04, 0x2b])
        );
        assert_eq!(
            Query::Firmware.request(),
            frame(&[0x02, 0x0c, 4, 0, 0x04, 0x1b, 0])
        );
        for (query, command) in [
            (Query::Battery, 0x06),
            (Query::Volume, 0x08),
            (Query::GameVoice, 0x0a),
            (Query::Sidetone, 0x09),
            (Query::BaseLights, 0x0f),
            (Query::SleepTimeout, 0x07),
            (Query::AlertSounds, 0x10),
            (Query::Bluetooth, 0x0e),
        ] {
            assert_eq!(
                query.request(),
                frame(&[0x02, 0x0c, 3, 0, command, GET_HANDLE])
            );
        }
        assert_eq!(
            Query::NoiseGate.request(),
            frame(&[0x02, 0x0c, 3, 0, 0x14, 0x1b])
        );
        assert_eq!(
            Query::BoomArm.request(),
            frame(&[0x02, 0x0c, 3, 0, 0x0c, 0x2b])
        );
        assert_eq!(
            Query::HeadphoneEq.request(),
            frame(&[0x02, 0x0c, 5, 0, 0x0d, 0x1b, 1, 3])
        );
        assert_eq!(
            Query::MicrophoneEq.request(),
            frame(&[0x02, 0x0c, 5, 0, 0x0d, 0x1b, 0, 3])
        );
        assert_eq!(
            Query::BluetoothName.request(),
            frame(&[0x02, 0x0c, 4, 0, 0x0e, 0x2d, 0])
        );
    }

    #[test]
    fn decodes_boom_arm_with_and_without_bluetooth() {
        let mut reply = frame(&[2, 12, 7, 0, 0x0c, 0x2b, 0, 0, 0, 0]);
        for (raw, expected) in [
            (0x0a, "Raised"),
            (0x0b, "Lowered"),
            (0x0e, "Raised"),
            (0x0f, "Lowered"),
            (0x08, "Unavailable"),
        ] {
            reply[9] = raw;
            assert_eq!(Query::BoomArm.decode(&reply).unwrap().value, expected);
        }
        reply[5] = 0;
        assert!(Query::BoomArm.decode(&reply).is_none());
        reply[5] = 0x2b;
        reply[8] = 1;
        assert!(Query::BoomArm.decode(&reply).is_none());
    }

    #[test]
    fn decodes_streamport_levels_and_independent_mutes() {
        assert_eq!(
            Query::StreamMix.request(),
            frame(&[0x02, 0x0c, 4, 0, 0x0c, 0x5e, 0])
        );
        let mut reply = frame(&[
            2, 12, 18, 0, 0x0c, 0x5e, 32, 0, 1, 2, 8, 1, 3, 16, 0, 4, 24, 1, 5, 0, 0,
        ]);
        let mix = Query::StreamMix.decode(&reply).unwrap();
        assert_eq!(
            mix.value,
            "StreamPort output · 100%\nMicrophone · 25% (muted)\nGame · 50%\nBluetooth · 75% (muted)\nVoice · 0%"
        );
        assert!(
            mix.value(crate::language::Language::Spanish)
                .contains("Micrófono · 25% (silenciado)")
        );
        reply[14] = 2;
        assert!(Query::StreamMix.decode(&reply).is_none());
        reply[14] = 0;
        reply[13] = 33;
        assert!(Query::StreamMix.decode(&reply).is_none());
        reply[13] = 16;
        reply[5] = 0;
        assert!(Query::StreamMix.decode(&reply).is_none());
    }

    #[test]
    fn decodes_captured_audio_getters_and_ignores_other_properties() {
        let sidetone = frame(&[2, 12, 7, 0, 9, 0x0b, 1, 1, 0xff, 5]);
        assert_eq!(Query::Sidetone.decode(&sidetone).unwrap().value, "5/6");
        let brightness = frame(&[2, 12, 4, 0, 0x0f, 0x0b, 40]);
        assert_eq!(Query::BaseLights.decode(&brightness).unwrap().value, "40%");
        let noise = frame(&[2, 12, 4, 0, 0x14, 0x1b, 4]);
        assert_eq!(Query::NoiseGate.decode(&noise).unwrap().value, "Tournament");
        let noise = frame(&[2, 12, 4, 0, 0x14, 0x1b, 2]);
        assert_eq!(Query::NoiseGate.decode(&noise).unwrap().value, "Night");
        let capabilities = frame(&[2, 12, 4, 0, 0x14, 0x0b, 0x40]);
        assert!(Query::NoiseGate.decode(&capabilities).is_none());
        let mut eq = frame(&[2, 12, 54, 0, 0x0d, 0x1b, 0]);
        for (index, band) in eq[7..57].as_chunks_mut::<5>().0.iter_mut().enumerate() {
            band.copy_from_slice(&[0, 80 + index as u8, 0, 0, 70]);
        }
        let reading = Query::MicrophoneEq.decode(&eq).unwrap();
        assert_eq!(reading.english, "Microphone EQ");
        assert_eq!(reading.value.split(" · ").count(), 10);
        assert!(reading.value.starts_with("80 Hz -2.50 dB"));
        eq[10] = 1;
        assert!(
            Query::MicrophoneEq
                .decode(&eq)
                .unwrap()
                .value
                .starts_with("80 Hz -2.50 dB (Q 8.00)")
        );
        eq[10] = 0;
        eq[9] = 0x16;
        assert!(
            Query::HeadphoneEq
                .decode(&eq)
                .unwrap()
                .value
                .starts_with("80 Hz -2.50 dB (Q 0.69)")
        );
        eq[11] = 241;
        assert!(Query::HeadphoneEq.decode(&eq).is_none());
    }

    #[test]
    fn decodes_captured_base_settings() {
        let sleep = frame(&[2, 12, 5, 0, 0x07, GET_HANDLE, 60, 15]);
        assert_eq!(Query::SleepTimeout.decode(&sleep).unwrap().value, "15 min");
        let wrong_time = frame(&[2, 12, 5, 0, 0x07, GET_HANDLE, 60, 22]);
        assert!(Query::SleepTimeout.decode(&wrong_time).is_none());
        let alerts = frame(&[2, 12, 4, 0, 0x10, GET_HANDLE, 1]);
        assert_eq!(Query::AlertSounds.decode(&alerts).unwrap().value, "All");
        let bluetooth = frame(&[2, 12, 4, 0, 0x0e, GET_HANDLE, 0]);
        assert_eq!(
            Query::Bluetooth.decode(&bluetooth).unwrap().value,
            "Disconnected"
        );
        let wrong_status = frame(&[2, 12, 4, 0, 0x0e, GET_HANDLE, 2]);
        assert!(Query::Bluetooth.decode(&wrong_status).is_none());
    }

    #[test]
    fn reads_saved_eq_records_and_rejects_live_reply_layout() {
        assert_eq!(
            decode_eq_last_slot(&frame(&[2, 12, 4, 0, 13, 0x3b, 3])),
            Some(3)
        );
        assert!(decode_eq_last_slot(&frame(&[2, 12, 4, 0, 13, 0x3b, 4])).is_none());
        let mut saved = frame(&[2, 12, 53, 0, 13, 0x5b]);
        let frequencies = [80_u16, 150, 250, 400, 800, 1500, 2500, 5000, 10000, 19000];
        for (index, band) in saved[6..56].as_chunks_mut::<5>().0.iter_mut().enumerate() {
            let [high, low] = frequencies[index].to_be_bytes();
            band.copy_from_slice(&[high, low, 0, 0, 60]);
        }
        let bands = decode_eq_slot(&saved).unwrap();
        let curve = decode_eq_curve(&bands).unwrap();
        assert!(
            settings::parse_eq_bands(&bands)
                .unwrap()
                .iter()
                .all(|band| band.gain_steps == -60)
        );
        assert_eq!(curve.split(" · ").count(), 10);
        assert!(curve.starts_with("80 Hz -3.00 dB"));
        assert!(curve.ends_with("19000 Hz -3.00 dB"));
        for band in saved[6..56].as_chunks_mut::<5>().0 {
            band[4] = 120;
        }
        saved[6..8].copy_from_slice(&220_u16.to_be_bytes());
        let bands = decode_eq_slot(&saved).unwrap();
        let curve = decode_eq_curve(&bands).unwrap();
        assert!(
            settings::parse_eq_bands(&bands)
                .unwrap()
                .iter()
                .all(|band| band.gain_steps == 0)
        );
        assert!(curve.starts_with("220 Hz +0.00 dB · 150 Hz +0.00 dB"));
        let flat = settings::parse_eq_bands(&bands).unwrap();
        let mut different = flat;
        different[0].q_steps = 32;
        let summary = AstroSettings {
            headphone_eq: Some(flat),
            headphone_eq_slots: [Some(flat), Some(different), None, Some(flat)],
            microphone_eq: Some(flat),
            ..Default::default()
        }
        .describe_eq_slots();
        assert_eq!(summary.headphones.len(), 3);
        assert!(summary.headphones[0].value.starts_with("Flat curve\n"));
        assert_eq!(summary.matches[0].value, "Slot 1 · Slot 4");
        assert_eq!(summary.matches[1].value, "Unavailable");
        saved[5] = 0x1b;
        saved[2] = 54;
        assert!(decode_eq_slot(&saved).is_none());
    }

    #[test]
    fn eq_match_keeps_all_identical_slots_and_distinguishes_unavailable_data() {
        let matches = [("Slot 1", "Ranura 1"), ("Slot 3", "Ranura 3")];
        let reading = eq_match_reading(1, Some(&matches));
        assert_eq!(reading.value, "Slot 1 · Slot 3");
        assert_eq!(
            reading.value(crate::language::Language::Spanish),
            "Ranura 1 · Ranura 3"
        );
        assert_eq!(eq_match_reading(0, Some(&[])).value, "No matching slot");
        assert_eq!(eq_match_reading(0, None).value, "Unavailable");
    }

    #[test]
    fn reads_bluetooth_peer_name_from_its_declared_length() {
        let mut reply = frame(b"\x02\x0c\x1c\x00\x0e\x2d\x00\x09Test A50\0");
        assert_eq!(
            Query::BluetoothName.decode(&reply).unwrap().value,
            "Test A50"
        );
        reply[7] = 24;
        assert!(Query::BluetoothName.decode(&reply).is_none());
        reply[7] = 9;
        reply[8] = 0xff;
        assert!(Query::BluetoothName.decode(&reply).is_none());
        let state = frame(&[2, 12, 4, 0, 0x0e, GET_HANDLE, 1]);
        assert!(Query::BluetoothName.decode(&state).is_none());
        // The registered headset returns a shorter report for an 11-byte name.
        let short = frame(b"\x02\x0c\x10\x00\x0e\x2d\x30\x0bPhone ABCDE");
        assert_eq!(
            Query::BluetoothName.decode(&short).unwrap().value,
            "Phone ABCDE"
        );
    }

    #[test]
    fn reads_main_firmware_version_and_rejects_other_identity_getters() {
        let captured = frame(b"\x02\x0c\x0d\x00\x04\x1b\x01\x03\x00\x18\x04main\0");
        assert_eq!(Query::Firmware.decode(&captured).unwrap().value, "1.3.24");
        let serial = frame(b"\x02\x0c\x10\x00\x04\x2b\x0c1234ABCD5678");
        assert!(Query::Firmware.decode(&serial).is_none());
        let mut other_layer = captured;
        other_layer[11..15].copy_from_slice(b"boot");
        assert!(Query::Firmware.decode(&other_layer).is_none());
    }

    #[test]
    fn distinguishes_additional_versions_from_reserved_component_entries() {
        let auxiliary = frame(&[2, 12, 9, 0, 4, 0x1b, 1, 2, 0, 0x0b, 0, 2]);
        let component = decode_firmware_component(&auxiliary).unwrap();
        assert!(component.has_version());
        assert_eq!(component.type_id, 2);
        assert_eq!(component.version(), "1.2.11");
        assert!(Query::Firmware.decode(&auxiliary).is_none());
        let unnamed = frame(&[2, 12, 9, 0, 4, 0x1b, 0xf0, 0, 0, 0, 0, 5]);
        assert!(!decode_firmware_component(&unnamed).unwrap().has_version());
        let truncated = frame(&[2, 12, 8, 0, 4, 0x1b, 1, 2, 0, 0x0b, 0]);
        assert!(decode_firmware_component(&truncated).is_none());
    }

    #[test]
    fn validates_factory_serial_reply() {
        let valid = frame(b"\x02\x0c\x10\x00\x04\x2b\x0c1234ABCD5678");
        assert_eq!(decode_serial(&valid), UsbSerial::parse("1234ABCD5678"));
        assert!(decode_serial(&valid[..18]).is_none());
        for (index, invalid) in [(0, 0), (2, 15), (4, 6), (5, 0), (6, 11), (7, b'a'), (18, 0)] {
            let mut reply = valid;
            reply[index] = invalid;
            assert!(decode_serial(&reply).is_none());
        }
        let empty = frame(b"\x02\x0c\x10\x00\x04\x2b\x0c000000000000");
        assert!(decode_serial(&empty).is_none());
    }

    #[test]
    fn decodes_battery_volume_and_mix() {
        let battery = Query::Battery
            .decode(&frame(&[0x02, 0x0c, 6, 0, 0x06, 0, 73, 73, 1]))
            .unwrap();
        assert_eq!(battery.english, "Battery (docked / charging)");
        assert_eq!(battery.value, "73%");
        let volume = Query::Volume
            .decode(&frame(&[0x02, 0x0c, 6, 0, 0x08, GET_HANDLE, 15, 0, 11]))
            .unwrap();
        assert_eq!(volume.value, "11/21");
        for (level, mix) in [(0, "0% / 100%"), (6, "100% / 100%"), (12, "100% / 0%")] {
            let reading = Query::GameVoice
                .decode(&frame(&[0x02, 0x0c, 4, 0, 0x0a, GET_HANDLE, level]))
                .unwrap();
            assert_eq!(reading.value, mix);
        }
    }

    #[test]
    fn rejects_other_commands_invalid_values_and_short_payloads() {
        assert!(
            Query::Battery
                .decode(&frame(&[2, 12, 6, 0, 8, 0, 50, 0, 1]))
                .is_none()
        );
        assert!(
            Query::Battery
                .decode(&frame(&[2, 12, 6, 0, 6, 0, 101, 0, 1]))
                .is_none()
        );
        assert!(
            Query::Volume
                .decode(&frame(&[2, 12, 5, 0, 8, 0, 11, 0, 0]))
                .is_none()
        );
    }
}

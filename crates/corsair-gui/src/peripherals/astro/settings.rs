use super::{Native, Query, REPORT_SIZE, TIMEOUT, boom_arm_raised, decode_serial, open, request};
use corsair_hid::{
    Interface, UsbSerial,
    audio::{self, Endpoint, EndpointChange, EndpointEdit},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AstroSection {
    Listening,
    Microphone,
    Equalizer,
    StreamPort,
    Base,
    WindowsAudio,
}

type EqBank = [Option<[AstroEqBand; 10]>; 4];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AstroSettings {
    pub volume: Option<u8>,
    pub balance: Option<u8>,
    pub sidetone: Option<u8>,
    pub boom_raised: Option<bool>,
    pub brightness: Option<u8>,
    pub noise_gate: Option<u8>,
    pub sleep_timeout: Option<u8>,
    pub alert_sounds: Option<u8>,
    pub stream_mix: Option<[AstroStreamChannel; 5]>,
    pub headphone_eq: Option<[AstroEqBand; 10]>,
    pub microphone_eq: Option<[AstroEqBand; 10]>,
    pub headphone_eq_slots: EqBank,
    pub microphone_eq_slots: EqBank,
    pub windows_endpoints: Vec<Endpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AstroStreamChannel {
    pub level: u8,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct AstroEqBand {
    pub frequency: u16,
    pub q_steps: u16,
    pub gain_steps: i8,
}

impl AstroEqBand {
    pub(crate) fn can_replace(self, previous: Self) -> bool {
        (20..=20_000).contains(&self.frequency)
            && (-120..=120).contains(&self.gain_steps)
            && (self.q_steps <= 255 || self.q_steps == previous.q_steps)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AstroEdit {
    Volume {
        expected: u8,
        value: u8,
    },
    Microphone {
        sidetone: Option<(u8, u8)>,
        noise_gate: Option<(u8, u8)>,
    },
    Base {
        brightness: Option<(u8, u8)>,
        sleep: Option<(u8, u8)>,
        alerts: Option<(u8, u8)>,
    },
    StreamMix {
        expected: [AstroStreamChannel; 5],
        value: [AstroStreamChannel; 5],
    },
    HeadphoneEq {
        expected: [AstroEqBand; 10],
        value: [AstroEqBand; 10],
    },
    MicrophoneEq {
        expected: [AstroEqBand; 10],
        value: [AstroEqBand; 10],
    },
    WindowsEndpoint {
        id: String,
        capture: bool,
        change: EndpointEdit,
    },
    WindowsEndpoints(Vec<EndpointChange>),
}

type Report = [u8; REPORT_SIZE];

trait SettingsTransport {
    fn exchange(
        &mut self,
        report: &Report,
        accepts: impl Fn(&[u8]) -> bool,
    ) -> Result<Report, String>;
}

impl SettingsTransport for Native {
    fn exchange(
        &mut self,
        report: &Report,
        accepts: impl Fn(&[u8]) -> bool,
    ) -> Result<Report, String> {
        let mut reply = [0; REPORT_SIZE];
        self.exchange_matching(report, &mut reply, TIMEOUT, accepts)
            .map_err(|error| error.to_string())?;
        Ok(reply)
    }
}

fn verify_serial(transport: &mut impl SettingsTransport, serial: &UsbSerial) -> Result<(), String> {
    let reply = transport.exchange(
        &request(super::SERIAL_COMMAND, super::SERIAL_HANDLE, &[]),
        |reply| decode_serial(reply).is_some(),
    )?;
    if decode_serial(&reply).as_ref() != Some(serial) {
        return Err("ASTRO A50 factory serial mismatch".into());
    }
    Ok(())
}

fn read_value<T>(
    transport: &mut impl SettingsTransport,
    query: Query,
    decode: impl Fn(&[u8]) -> Option<T>,
) -> Result<T, String> {
    let (_, reply_handle, _) = query.route();
    let reply = transport.exchange(&query.request(), |reply| {
        reply.get(5) == Some(&reply_handle) && decode(reply).is_some()
    })?;
    decode(&reply).ok_or_else(|| "Invalid ASTRO A50 settings reply".into())
}

fn decode_scalar(query: Query, reply: &[u8]) -> Option<u8> {
    query.decode(reply)?;
    let offset = match query {
        Query::Volume => 8,
        Query::Sidetone => 9,
        Query::SleepTimeout => 7,
        _ => 6,
    };
    Some(reply[offset])
}

fn decode_stream(reply: &[u8]) -> Option<[AstroStreamChannel; 5]> {
    Query::StreamMix.decode(reply)?;
    Some([6, 10, 13, 16, 19].map(|offset| AstroStreamChannel {
        level: reply[offset],
        muted: reply[offset + 1] == 1,
    }))
}

fn decode_eq(query: Query, reply: &[u8]) -> Option<[AstroEqBand; 10]> {
    query.decode(reply)?;
    parse_eq_bands(&reply[7..7 + super::EQ_BAND_BYTES])
}

pub(super) fn parse_eq_bands(data: &[u8]) -> Option<[AstroEqBand; 10]> {
    let &[first, rest @ ..] = <&[[u8; 5]; 10]>::try_from(data.as_chunks::<5>().0).ok()?;
    if data.len() != super::EQ_BAND_BYTES {
        return None;
    }
    let decode = |[hi, lo, q_lo, q_hi, gain]: [u8; 5]| {
        let frequency = u16::from_be_bytes([hi, lo]);
        if !(20..=20_000).contains(&frequency) || gain > 240 {
            return None;
        }
        Some(AstroEqBand {
            frequency,
            q_steps: u16::from_le_bytes([q_lo, q_hi]),
            gain_steps: (i16::from(gain) - 120) as i8,
        })
    };
    let mut bands = [decode(first)?; 10];
    for (band, raw) in bands[1..].iter_mut().zip(rest) {
        *band = decode(raw)?;
    }
    Some(bands)
}

fn verified_read<T>(
    interface: &Interface,
    serial: &UsbSerial,
    query: Query,
    decode: impl Fn(&[u8]) -> Option<T>,
) -> Option<T> {
    let mut transport = open(interface).ok()?;
    verify_serial(&mut transport, serial).ok()?;
    let value = read_value(&mut transport, query, decode).ok()?;
    verify_serial(&mut transport, serial).ok()?;
    Some(value)
}

pub(in crate::peripherals) fn read_editable(
    interface: &Interface,
    serial: &UsbSerial,
    section: AstroSection,
) -> Result<AstroSettings, String> {
    if !serial.is_valid() {
        return Err("Invalid registered ASTRO A50 serial".into());
    }
    verify_serial(&mut open(interface)?, serial)?;
    let settings = read_section(
        section,
        |query| {
            verified_read(interface, serial, query, |reply| {
                query.decode(reply)?;
                reply.try_into().ok()
            })
        },
        |channel| {
            super::read_eq_bank(interface, serial, channel)
                .unwrap_or_default()
                .map(|band| parse_eq_bands(&band?))
        },
        || audio::endpoints(interface).unwrap_or_default(),
    );
    verify_serial(&mut open(interface)?, serial)?;
    Ok(settings)
}

fn read_section(
    section: AstroSection,
    read: impl Fn(Query) -> Option<Report>,
    bank: impl Fn(u8) -> EqBank,
    endpoints: impl FnOnce() -> Vec<Endpoint>,
) -> AstroSettings {
    let scalar = |query| decode_scalar(query, &read(query)?);
    let eq = |query| decode_eq(query, &read(query)?);
    match section {
        AstroSection::Listening => AstroSettings {
            volume: scalar(Query::Volume),
            balance: scalar(Query::GameVoice),
            windows_endpoints: endpoints(),
            ..Default::default()
        },
        AstroSection::Microphone => AstroSettings {
            sidetone: scalar(Query::Sidetone),
            boom_raised: read(Query::BoomArm).and_then(|reply| boom_arm_raised(reply[9])),
            noise_gate: scalar(Query::NoiseGate),
            windows_endpoints: endpoints(),
            ..Default::default()
        },
        AstroSection::Equalizer => AstroSettings {
            headphone_eq: eq(Query::HeadphoneEq),
            microphone_eq: eq(Query::MicrophoneEq),
            headphone_eq_slots: bank(1),
            microphone_eq_slots: bank(0),
            ..Default::default()
        },
        AstroSection::StreamPort => AstroSettings {
            stream_mix: read(Query::StreamMix)
                .as_ref()
                .and_then(|reply| decode_stream(reply)),
            ..Default::default()
        },
        AstroSection::Base => AstroSettings {
            brightness: scalar(Query::BaseLights),
            sleep_timeout: scalar(Query::SleepTimeout),
            alert_sounds: scalar(Query::AlertSounds),
            ..Default::default()
        },
        AstroSection::WindowsAudio => AstroSettings {
            windows_endpoints: endpoints(),
            ..Default::default()
        },
    }
}

pub(in crate::peripherals) fn apply_edit(
    interface: &Interface,
    serial: &UsbSerial,
    edit: AstroEdit,
) -> Result<(), String> {
    if !serial.is_valid() {
        return Err("Invalid registered ASTRO A50 serial".into());
    }
    let mut transport = open(interface)?;
    match edit {
        AstroEdit::WindowsEndpoint {
            id,
            capture,
            change,
        } => {
            verify_serial(&mut transport, serial)?;
            let result = audio::apply_endpoint_edit(interface, &id, capture, change, || {
                verify_serial(&mut transport, serial)
            });
            verify_serial(&mut transport, serial)?;
            result
        }
        AstroEdit::WindowsEndpoints(changes) => {
            verify_serial(&mut transport, serial)?;
            audio::apply_endpoint_edits(interface, &changes, || {
                verify_serial(&mut transport, serial)
            })?;
            verify_serial(&mut transport, serial)
        }
        change => apply(&mut transport, serial, change),
    }
}

fn apply(
    transport: &mut impl SettingsTransport,
    serial: &UsbSerial,
    edit: AstroEdit,
) -> Result<(), String> {
    match edit {
        AstroEdit::StreamMix { expected, value } => compare_and_set(
            transport,
            serial,
            Query::StreamMix,
            (expected, value),
            build_stream_report(value)?,
            decode_stream,
        ),
        AstroEdit::HeadphoneEq { expected, value }
        | AstroEdit::MicrophoneEq { expected, value } => {
            let (query, target) = if matches!(edit, AstroEdit::HeadphoneEq { .. }) {
                (Query::HeadphoneEq, 1)
            } else {
                (Query::MicrophoneEq, 0)
            };
            compare_and_set(
                transport,
                serial,
                query,
                (expected, value),
                build_eq_report(target, expected, value)?,
                |reply| decode_eq(query, reply),
            )
        }
        AstroEdit::Volume { expected, value } => {
            let query = Query::Volume;
            build_scalar_report(query, expected)?;
            compare_and_set(
                transport,
                serial,
                query,
                (expected, value),
                build_scalar_report(query, value)?,
                |reply| decode_scalar(query, reply),
            )
        }
        AstroEdit::Base {
            brightness,
            sleep,
            alerts,
        } => apply_scalar_group(
            transport,
            serial,
            [
                (Query::BaseLights, brightness),
                (Query::SleepTimeout, sleep),
                (Query::AlertSounds, alerts),
            ],
        ),
        AstroEdit::Microphone {
            sidetone,
            noise_gate,
        } => apply_scalar_group(
            transport,
            serial,
            [(Query::Sidetone, sidetone), (Query::NoiseGate, noise_gate)],
        ),
        AstroEdit::WindowsEndpoint { .. } | AstroEdit::WindowsEndpoints(_) => {
            unreachable!("Windows endpoint edits use Core Audio")
        }
    }
}

fn apply_scalar_group<const N: usize>(
    transport: &mut impl SettingsTransport,
    serial: &UsbSerial,
    settings: [(Query, Option<(u8, u8)>); N],
) -> Result<(), String> {
    verify_serial(transport, serial)?;
    let mut pending = Vec::new();
    for (query, change) in settings {
        let Some((expected, value)) = change else {
            continue;
        };
        build_scalar_report(query, expected)?;
        let report = build_scalar_report(query, value)?;
        let current = read_value(transport, query, |reply| decode_scalar(query, reply))?;
        if current == value {
            continue;
        }
        if current != expected {
            return Err("An ASTRO A50 setting changed since it was read. Review the current values before applying.".into());
        }
        pending.push((query, (expected, value), report));
    }
    let total = pending.len();
    for (verified, (query, change, report)) in pending.into_iter().enumerate() {
        compare_and_set(transport, serial, query, change, report, |reply| {
            decode_scalar(query, reply)
        })
        .map_err(|error| {
            format!(
                "Verified {verified} of {total} pending ASTRO A50 changes before an error: {error}"
            )
        })?;
    }
    verify_serial(transport, serial)
}

fn compare_and_set<T: Eq>(
    transport: &mut impl SettingsTransport,
    serial: &UsbSerial,
    query: Query,
    (expected, value): (T, T),
    report: Report,
    decode: impl Fn(&[u8]) -> Option<T>,
) -> Result<(), String> {
    verify_serial(transport, serial)?;
    let current = read_value(transport, query, &decode)?;
    if current != expected {
        return Err("ASTRO A50 setting changed since it was read. Refresh and retry.".into());
    }
    if current == value {
        return verify_serial(transport, serial);
    }

    // Bare SET acknowledgements echo the command and handle, with zero status.
    // An unsolicited push or GET reply must never be treated as an acknowledgement.
    let mut ack = [0; 7];
    ack[..6].copy_from_slice(&report[..6]);
    ack[2] = 3;
    let acknowledged = transport
        .exchange(&report, |reply| {
            reply.len() == REPORT_SIZE && reply[..6] == ack[..6]
        })
        .map_err(|error| format!("ASTRO A50 write could not be confirmed: {error}"))?;
    if acknowledged[..7] != ack {
        return Err("ASTRO A50 rejected the setting".into());
    }

    let result = read_value(transport, query, decode).and_then(|actual| {
        verify_serial(transport, serial)?;
        if actual != value {
            return Err("Device returned a different value".into());
        }
        Ok(())
    });
    result.map_err(|error| format!("ASTRO A50 write was acknowledged but readback failed: {error}"))
}

// HeadsetControl's ASTRO A50 definitions document volume, sidetone and noise
// gate. astro-a50-linux/scripts/a50_base_station.py captures these base setters.
fn build_scalar_report(query: Query, value: u8) -> Result<Report, String> {
    let (command, _, _) = query.route();
    let report = match query {
        Query::Volume if value <= 21 => request(command, 0x1b, &[0xff, value]),
        Query::Sidetone if value <= 6 => request(command, 0x1c, &[1, 0xff, value]),
        Query::BaseLights if value <= 100 => request(command, 0x1d, &[value]),
        Query::NoiseGate if matches!(value, 0 | 1 | 2 | 4) => request(command, 0x2d, &[value]),
        Query::SleepTimeout if matches!(value, 0 | 15 | 30 | 60) => {
            request(command, 0x1d, &[60, value])
        }
        Query::AlertSounds if value <= 2 => request(command, 0x1d, &[value]),
        _ => return Err("Invalid ASTRO A50 setting value".into()),
    };
    Ok(report)
}

// HeadsetControlA50Gui a50gui.py documents the bulk SET including the selectors
// for output, microphone, game, Bluetooth and voice.
fn build_stream_report(channels: [AstroStreamChannel; 5]) -> Result<Report, String> {
    let mut data = [0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 2, 0, 0, 3, 0, 0];
    for (offset, channel) in [1, 5, 8, 11, 14].into_iter().zip(channels) {
        if channel.level > 32 {
            return Err("Invalid ASTRO A50 StreamPort level".into());
        }
        data[offset] = channel.level;
        data[offset + 1] = u8::from(channel.muted);
    }
    Ok(request(0x0c, 0x6d, &data))
}

// HeadsetControlA50Gui documents both live EQ targets. No stored-slot selector
// is issued. Preserve existing wire values exactly, including raw Q zero.
fn build_eq_report(
    target: u8,
    expected: [AstroEqBand; 10],
    value: [AstroEqBand; 10],
) -> Result<Report, String> {
    let mut data = [0; 3 + super::EQ_BAND_BYTES];
    data[..3].copy_from_slice(&[target, 3, 0]);
    for (index, band) in value.into_iter().enumerate() {
        if !band.can_replace(expected[index]) {
            return Err("Invalid ASTRO A50 EQ band".into());
        }
        let offset = 3 + 5 * index;
        data[offset..offset + 2].copy_from_slice(&band.frequency.to_be_bytes());
        data[offset + 2..offset + 4].copy_from_slice(&band.q_steps.to_le_bytes());
        data[offset + 4] = (120 + i16::from(band.gain_steps)) as u8;
    }
    Ok(request(super::EQ_COMMAND, 0x2c, &data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headset_editor_reads_only_its_section() {
        use std::cell::{Cell, RefCell};

        let cases: &[(AstroSection, &[Query], &[u8], bool)] = &[
            (
                AstroSection::Listening,
                &[Query::Volume, Query::GameVoice],
                &[],
                true,
            ),
            (
                AstroSection::Microphone,
                &[Query::Sidetone, Query::BoomArm, Query::NoiseGate],
                &[],
                true,
            ),
            (
                AstroSection::Equalizer,
                &[Query::HeadphoneEq, Query::MicrophoneEq],
                &[1, 0],
                false,
            ),
            (AstroSection::StreamPort, &[Query::StreamMix], &[], false),
            (
                AstroSection::Base,
                &[Query::BaseLights, Query::SleepTimeout, Query::AlertSounds],
                &[],
                false,
            ),
            (AstroSection::WindowsAudio, &[], &[], true),
        ];
        for &(section, expected_queries, expected_banks, windows) in cases {
            let queries = RefCell::new(Vec::new());
            let banks = RefCell::new(Vec::new());
            let read_windows = Cell::new(false);
            read_section(
                section,
                |query| {
                    queries.borrow_mut().push(query.route());
                    None
                },
                |channel| {
                    banks.borrow_mut().push(channel);
                    [None; 4]
                },
                || {
                    read_windows.set(true);
                    Vec::new()
                },
            );
            assert_eq!(
                queries.into_inner(),
                expected_queries
                    .iter()
                    .map(|query| query.route())
                    .collect::<Vec<_>>(),
                "{section:?}"
            );
            assert_eq!(banks.into_inner(), expected_banks, "{section:?}");
            assert_eq!(read_windows.get(), windows, "{section:?}");
        }
    }
    use std::collections::VecDeque;

    fn frame(bytes: &[u8]) -> Report {
        let mut report = [0; REPORT_SIZE];
        report[..bytes.len()].copy_from_slice(bytes);
        report
    }

    struct Mock {
        exchanges: VecDeque<(Report, Vec<Report>)>,
    }

    impl SettingsTransport for Mock {
        fn exchange(
            &mut self,
            report: &Report,
            accepts: impl Fn(&[u8]) -> bool,
        ) -> Result<Report, String> {
            let (expected, replies) = self.exchanges.pop_front().expect("unexpected HID request");
            assert_eq!(report, &expected);
            replies
                .into_iter()
                .find(|reply| accepts(reply))
                .ok_or_else(|| "No matching HID reply".into())
        }
    }

    fn serial_exchange(matching: bool) -> (Report, Vec<Report>) {
        let serial = if matching {
            b"1234ABCD5678"
        } else {
            b"9876ABCD1234"
        };
        let mut reply = frame(&[2, 12, 16, 0, 4, 0x2b, 12]);
        reply[7..19].copy_from_slice(serial);
        (frame(&[2, 12, 3, 0, 4, 0x2b]), vec![reply])
    }

    fn volume_exchange(level: u8) -> (Report, Vec<Report>) {
        (
            frame(&[2, 12, 3, 0, 8, 0x0b]),
            vec![
                frame(&[2, 12, 6, 0, 8, 0, 10, 0, 9]),
                frame(&[2, 12, 6, 0, 8, 0x0b, 0x11, 0, level]),
            ],
        )
    }

    fn brightness_exchange(level: u8) -> (Report, Vec<Report>) {
        (
            Query::BaseLights.request(),
            vec![frame(&[2, 12, 4, 0, 15, 0x0b, level])],
        )
    }

    fn sleep_exchange(minutes: u8) -> (Report, Vec<Report>) {
        (
            Query::SleepTimeout.request(),
            vec![frame(&[2, 12, 5, 0, 7, 0x0b, 60, minutes])],
        )
    }

    #[test]
    fn grouped_base_edits_preflight_every_setting_before_sending_a_write() {
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        let mut transport = Mock {
            exchanges: [
                serial_exchange(true),
                brightness_exchange(50),
                sleep_exchange(60),
            ]
            .into(),
        };
        let result = apply(
            &mut transport,
            &serial,
            AstroEdit::Base {
                brightness: Some((50, 40)),
                sleep: Some((15, 30)),
                alerts: None,
            },
        );
        assert!(result.unwrap_err().contains("changed since it was read"));
        assert!(transport.exchanges.is_empty());
    }

    #[test]
    fn grouped_base_retry_skips_the_change_that_already_reached_the_device() {
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        let brightness_write = frame(&[2, 12, 4, 0, 15, 0x1d, 40]);
        let sleep_write = frame(&[2, 12, 5, 0, 7, 0x1d, 60, 30]);
        let change = AstroEdit::Base {
            brightness: Some((50, 40)),
            sleep: Some((15, 30)),
            alerts: None,
        };
        let mut first = Mock {
            exchanges: [
                serial_exchange(true),
                brightness_exchange(50),
                sleep_exchange(15),
                serial_exchange(true),
                brightness_exchange(50),
                (brightness_write, vec![frame(&[2, 12, 3, 0, 15, 0x1d, 0])]),
                brightness_exchange(40),
                serial_exchange(true),
                serial_exchange(true),
                sleep_exchange(15),
                (sleep_write, vec![]),
            ]
            .into(),
        };
        let error = apply(&mut first, &serial, change.clone()).unwrap_err();
        assert!(error.contains("Verified 1 of 2"), "{error}");
        assert!(first.exchanges.is_empty());

        let mut retry = Mock {
            exchanges: [
                serial_exchange(true),
                brightness_exchange(40),
                sleep_exchange(15),
                serial_exchange(true),
                sleep_exchange(15),
                (sleep_write, vec![frame(&[2, 12, 3, 0, 7, 0x1d, 0])]),
                sleep_exchange(30),
                serial_exchange(true),
                serial_exchange(true),
            ]
            .into(),
        };
        apply(&mut retry, &serial, change).unwrap();
        assert!(retry.exchanges.is_empty());
    }

    #[test]
    fn volume_requires_fresh_get_ack_readback_and_matching_factory_serial() {
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        let edit = AstroEdit::Volume {
            expected: 10,
            value: 11,
        };
        for (status, readback, same_serial, succeeds) in [
            (0, 11, true, true),
            (0, 10, true, false),
            (0, 11, false, false),
            (1, 11, true, false),
        ] {
            let mut transport = Mock {
                exchanges: VecDeque::from([
                    serial_exchange(true),
                    volume_exchange(10),
                    (
                        frame(&[2, 12, 5, 0, 8, 0x1b, 0xff, 11]),
                        vec![
                            frame(&[2, 12, 3, 0, 8, 0]),
                            frame(&[2, 12, 6, 0, 8, 0x1b, 0x11, 0, 11]),
                            frame(&[2, 12, 3, 0, 8, 0x1b, status]),
                        ],
                    ),
                ]),
            };
            if status == 0 {
                transport
                    .exchanges
                    .extend([volume_exchange(readback), serial_exchange(same_serial)]);
            }
            assert_eq!(
                apply(&mut transport, &serial, edit.clone()).is_ok(),
                succeeds
            );
            assert!(transport.exchanges.is_empty());
        }
    }

    #[test]
    fn volume_never_writes_with_stale_value_wrong_serial_or_invalid_range() {
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        for (exchanges, value) in [
            (VecDeque::from([serial_exchange(false)]), 11),
            (
                VecDeque::from([serial_exchange(true), volume_exchange(12)]),
                11,
            ),
            (VecDeque::new(), 22),
        ] {
            let mut transport = Mock { exchanges };
            let edit = AstroEdit::Volume {
                expected: 10,
                value,
            };
            assert!(apply(&mut transport, &serial, edit).is_err());
            assert!(transport.exchanges.is_empty());
        }
    }

    #[test]
    fn volume_does_not_retry_write_or_report_success_without_an_ack() {
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        let mut transport = Mock {
            exchanges: VecDeque::from([
                serial_exchange(true),
                volume_exchange(10),
                (
                    frame(&[2, 12, 5, 0, 8, 0x1b, 0xff, 11]),
                    vec![frame(&[2, 12, 6, 0, 8, 0, 0x11, 0, 11])],
                ),
            ]),
        };
        let edit = AstroEdit::Volume {
            expected: 10,
            value: 11,
        };
        let error = apply(&mut transport, &serial, edit).unwrap_err();
        assert!(error.contains("write could not be confirmed"));
        assert!(transport.exchanges.is_empty());
    }

    #[test]
    fn constructs_only_documented_scalar_packets() {
        for (query, value, bytes) in [
            (Query::Sidetone, 5, &[2, 12, 6, 0, 9, 0x1c, 1, 0xff, 5][..]),
            (Query::BaseLights, 40, &[2, 12, 4, 0, 15, 0x1d, 40]),
            (Query::NoiseGate, 2, &[2, 12, 4, 0, 20, 0x2d, 2]),
            (Query::SleepTimeout, 30, &[2, 12, 5, 0, 7, 0x1d, 60, 30]),
            (Query::AlertSounds, 2, &[2, 12, 4, 0, 16, 0x1d, 2]),
        ] {
            assert_eq!(build_scalar_report(query, value).unwrap(), frame(bytes));
        }
        assert!(build_scalar_report(Query::GameVoice, 6).is_err());
        assert!(build_scalar_report(Query::Sidetone, 7).is_err());
        assert!(build_scalar_report(Query::BaseLights, 101).is_err());
        assert!(build_scalar_report(Query::NoiseGate, 3).is_err());
        assert!(build_scalar_report(Query::SleepTimeout, 22).is_err());
        assert!(build_scalar_report(Query::AlertSounds, 3).is_err());
    }

    #[test]
    fn stream_edit_keeps_other_channels_and_uses_bulk_set_selectors() {
        let reply = frame(&[
            2, 12, 18, 0, 12, 0x5e, 32, 0, 1, 2, 8, 1, 3, 16, 0, 4, 24, 1, 5, 0, 0,
        ]);
        let expected = decode_stream(&reply).unwrap();
        let mut value = expected;
        value[2].level = 19;
        let mut readback = reply;
        readback[13] = 19;
        let get = frame(&[2, 12, 4, 0, 12, 0x5e, 0]);
        let mut transport = Mock {
            exchanges: VecDeque::from([
                serial_exchange(true),
                (get, vec![reply]),
                (
                    frame(&[
                        2, 12, 19, 0, 12, 0x6d, 0, 32, 0, 4, 0, 8, 1, 1, 19, 0, 2, 24, 1, 3, 0, 0,
                    ]),
                    vec![frame(&[2, 12, 3, 0, 12, 0x6d])],
                ),
                (get, vec![readback]),
                serial_exchange(true),
            ]),
        };
        let serial = UsbSerial::parse("1234ABCD5678").unwrap();
        apply(
            &mut transport,
            &serial,
            AstroEdit::StreamMix { expected, value },
        )
        .unwrap();
        assert!(transport.exchanges.is_empty());
    }

    #[test]
    fn eq_edits_preserve_identical_bands_and_use_separate_live_targets() {
        let mut expected = [AstroEqBand {
            frequency: 150,
            q_steps: 0,
            gain_steps: 0,
        }; 10];
        expected[1].q_steps = 300;
        let mut value = expected;
        value[0] = AstroEqBand {
            frequency: 400,
            q_steps: 22,
            gain_steps: -120,
        };
        for target in [0, 1] {
            let report = build_eq_report(target, expected, value).unwrap();
            assert_eq!(report[..9], [2, 12, 56, 0, 13, 0x2c, target, 3, 0]);
            assert_eq!(
                report[9..24],
                [1, 144, 22, 0, 0, 0, 150, 44, 1, 120, 0, 150, 0, 0, 120]
            );
            assert_eq!(report[59..], [0; 5]);
        }
        value[0].gain_steps = -121;
        assert!(build_eq_report(0, expected, value).is_err());
        value[0].gain_steps = 120;
        value[0].q_steps = 256;
        assert!(build_eq_report(0, expected, value).is_err());
    }
}

#![forbid(unsafe_code)]

use corsair_hid::Transport;
use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};
use thiserror::Error;

pub const REPORT_BYTES: usize = 257;
const DATA: usize = 4;
pub type Report = [u8; REPORT_BYTES];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Firmware {
    pub major: u8,
    pub minor: u8,
    pub build: u16,
}

impl fmt::Display for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Read {
    Vendor,
    Product,
    Firmware,
    BootloaderVersion,
    Region,
    PollingRate,
    Brightness,
    DeviceMode,
    ActiveProfileIndex,
    GameMode,
    WinLock,
    ShortcutMask,
    GamePollingRate,
    GamePollingOverride,
    GameLightingOverride,
    GameLightingColor,
    GameBrightness,
    GameWinLockOverride,
    GameSwitchAnimation,
    GameActuationOverride,
    GameFlashTapOverride,
    GameFlashTapPriority,
    GameFlashTapColor,
    GameFlashTapKeyOne,
    GameFlashTapKeyTwo,
    MaxPollingRate,
    FlashTapState,
    FlashTapPriority,
    FlashTapKeyOne,
    FlashTapKeyTwo,
    SensorRest,
    SensorBottom,
    SensorSnapshot,
}

impl Read {
    pub fn report(self) -> Report {
        let (property, sub): (u16, u8) = match self {
            Self::Vendor => (0x11, 0),
            Self::Product => (0x12, 0),
            Self::Firmware => (0x13, 0),
            Self::BootloaderVersion => (0x14, 0),
            Self::Region => (0x41, 0),
            Self::PollingRate => (0x01, 0),
            Self::Brightness => (0x02, 0),
            Self::DeviceMode => (0x03, 0),
            Self::ActiveProfileIndex => (0x6e, 0),
            Self::GameMode => (0xe1, 0),
            Self::WinLock => (0x45, 0),
            Self::ShortcutMask => (0x4a, 0),
            Self::GamePollingRate => (0xe5, 0),
            Self::GamePollingOverride => (0xef, 0),
            Self::GameLightingOverride => (0xe3, 0),
            Self::GameLightingColor => (0xe4, 0),
            Self::GameBrightness => (0xea, 0),
            Self::GameWinLockOverride => (0xeb, 0),
            Self::GameSwitchAnimation => (0xee, 0),
            Self::GameActuationOverride => (0xfa, 0),
            Self::GameFlashTapOverride => (0x100, 0),
            Self::GameFlashTapPriority => (0x101, 0),
            Self::GameFlashTapColor => (0x102, 0),
            Self::GameFlashTapKeyOne => (0x103, 0),
            Self::GameFlashTapKeyTwo => (0x104, 0),
            Self::MaxPollingRate => (0x96, 0),
            Self::FlashTapState => (0xfb, 0),
            Self::FlashTapPriority => (0xfc, 0),
            Self::FlashTapKeyOne => (0xfe, 0),
            Self::FlashTapKeyTwo => (0xff, 0),
            Self::SensorRest => (0xc6, 3),
            Self::SensorBottom => (0xc6, 2),
            Self::SensorSnapshot => (0xc7, 0),
        };
        let mut report = [0; REPORT_BYTES];
        let [low, high] = property.to_le_bytes();
        report[..6].copy_from_slice(&[0, 0x08, 0x02, low, high, sub]);
        report
    }

    fn deadline(self) -> Duration {
        Duration::from_millis(if self == Self::SensorSnapshot {
            100
        } else {
            250
        })
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Hid(#[from] corsair_hid::Error),
    #[error("Reopen the session after an error")]
    BrokenSession,
    #[error("Received a {0}-byte HID response. Expected {REPORT_BYTES} bytes")]
    Length(usize),
    #[error("Unexpected Bragi header {0:02x?}")]
    Header([u8; 4]),
    #[error("Bragi returned status 0x{0:02x}")]
    Status(u8),
    #[error("Bragi resource 0x{resource:04x} declares {size} bytes (read limit {max})")]
    ResourceSize { resource: u16, size: u32, max: u16 },
    #[error("Bragi resource 0x{resource:04x} has {actual} bytes, expected {expected}")]
    ResourceWriteSize {
        resource: u16,
        expected: usize,
        actual: u32,
    },
    #[error("Bragi resource 0x{0:04x} is outside the available user allocation range")]
    InvalidCreationResource(u16),
    #[error("Sensor data is out of range or has the wrong length")]
    SensorData,
    #[error("Unknown polling rate code: {0}")]
    UnknownRate(u32),
    #[error("{0} Hz is not a documented polling rate")]
    InvalidRate(u16),
    #[error("Brightness must be between 0 and 1000 tenths of a percent")]
    InvalidBrightness(u16),
    #[error("Unsupported Game Mode property or value: {0:?} = {1}")]
    InvalidGameModeSetting(Read, u32),
    #[error("Onboard profile index {0} is outside the range 0–4")]
    InvalidProfileIndex(u8),
    #[error("Unexpected Boolean value {0} in a Bragi performance property")]
    Boolean(u32),
}

pub struct Reply(Report);

impl Reply {
    pub fn parse(frame: &[u8]) -> Result<Self, Error> {
        Self::for_opcode(frame, 0x02)
    }

    fn for_opcode(frame: &[u8], opcode: u8) -> Result<Self, Error> {
        let report: Report = frame.try_into().map_err(|_| Error::Length(frame.len()))?;
        let header = [report[0], report[1], report[2], report[3]];
        if header[..3] != [0, 0, opcode] {
            return Err(Error::Header(header));
        }
        if header[3] != 0 {
            return Err(Error::Status(header[3]));
        }
        Ok(Self(report))
    }

    pub fn value(&self) -> u32 {
        u32::from_le_bytes([self.0[4], self.0[5], self.0[6], self.0[7]])
    }

    pub fn boolean(&self) -> Result<bool, Error> {
        match self.value() {
            0 => Ok(false),
            1 => Ok(true),
            value => Err(Error::Boolean(value)),
        }
    }

    pub fn firmware(&self) -> Firmware {
        let [major, minor, lo, hi] = self.value().to_le_bytes();
        Firmware {
            major,
            minor,
            build: u16::from_le_bytes([lo, hi]),
        }
    }

    pub fn words(&self, count: usize) -> Result<Vec<u16>, Error> {
        if count > (REPORT_BYTES - DATA) / 2 {
            return Err(Error::SensorData);
        }
        let end = DATA + count * 2;
        if self.0[end..].iter().any(|&byte| byte != 0) {
            return Err(Error::SensorData);
        }
        self.0[DATA..end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&bytes| {
                let raw = u16::from_le_bytes(bytes);
                if raw < 0x4000 {
                    Ok(raw)
                } else {
                    Err(Error::SensorData)
                }
            })
            .collect()
    }
}

pub struct Session<T> {
    transport: Option<T>,
}

impl<T: Transport> Session<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport: Some(transport),
        }
    }

    pub fn read(&mut self, command: Read) -> Result<Reply, Error> {
        self.exchange(command.report(), command.deadline())
    }

    pub fn set_brightness(&mut self, brightness: u16) -> Result<(), Error> {
        if brightness > 1000 {
            return Err(Error::InvalidBrightness(brightness));
        }
        let [lo, hi] = brightness.to_le_bytes();
        let mut report = [0; REPORT_BYTES];
        report[..7].copy_from_slice(&[0, 0x08, 0x01, 0x02, 0, lo, hi]);
        self.exchange(report, Duration::from_millis(250))?;
        Ok(())
    }

    pub fn set_active_profile_index(&mut self, index: u8) -> Result<(), Error> {
        if index >= 5 {
            return Err(Error::InvalidProfileIndex(index));
        }
        let mut report = [0; REPORT_BYTES];
        report[..6].copy_from_slice(&[0, 0x08, 0x01, 0x6e, 0, index]);
        self.exchange(report, Duration::from_millis(250))?;
        Ok(())
    }

    pub fn set_polling_rate(&mut self, hz: u16) -> Result<(), Error> {
        self.exchange(polling_write_preview(hz)?, Duration::from_millis(650))?;
        Ok(())
    }

    pub fn set_game_polling_rate(&mut self, hz: u16) -> Result<(), Error> {
        self.exchange(polling_rate_write(0xe5, hz)?, Duration::from_millis(650))?;
        Ok(())
    }

    pub fn set_game_polling_override(&mut self, enabled: bool) -> Result<(), Error> {
        self.set_switch(0xef, enabled)
    }

    pub fn set_game_mode(&mut self, enabled: bool) -> Result<(), Error> {
        self.set_switch(0xe1, enabled)
    }

    pub fn set_win_lock(&mut self, enabled: bool) -> Result<(), Error> {
        self.set_switch(0x45, enabled)
    }

    pub fn set_game_mode_setting(&mut self, property: Read, value: u32) -> Result<(), Error> {
        let property_id = match property {
            Read::GameLightingOverride if value <= 1 => 0x00e3_u16,
            Read::GameLightingColor if value <= 0x00ff_ffff => 0x00e4,
            Read::GameBrightness if value <= 1000 && value.is_multiple_of(10) => 0x00ea,
            Read::GameWinLockOverride if value <= 1 => 0x00eb,
            Read::GameSwitchAnimation if value <= 1 => 0x00ee,
            Read::GameActuationOverride if value <= 1 => 0x00fa,
            Read::GameFlashTapOverride if value <= 1 => 0x0100,
            Read::GameFlashTapPriority if value <= 2 => 0x0101,
            Read::GameFlashTapColor if value <= 0x00ff_ffff => 0x0102,
            Read::GameFlashTapKeyOne if value <= 0xff => 0x0103,
            Read::GameFlashTapKeyTwo if value <= 0xff => 0x0104,
            _ => return Err(Error::InvalidGameModeSetting(property, value)),
        };
        let mut report = [0; REPORT_BYTES];
        report[..3].copy_from_slice(&[0, 0x08, 0x01]);
        report[3..5].copy_from_slice(&property_id.to_le_bytes());
        report[5..9].copy_from_slice(&value.to_le_bytes());
        self.exchange(report, Duration::from_millis(250))?;
        Ok(())
    }

    fn set_switch(&mut self, property: u8, enabled: bool) -> Result<(), Error> {
        let mut report = [0; REPORT_BYTES];
        report[..6].copy_from_slice(&[0, 0x08, 0x01, property, 0, u8::from(enabled)]);
        self.exchange(report, Duration::from_millis(650))?;
        Ok(())
    }

    /// Read an existing resource through Bragi's transient handle 0.
    pub fn read_resource(&mut self, resource: u16, max: u16) -> Result<Vec<u8>, Error> {
        let [lo, hi] = resource.to_le_bytes();
        self.resource_request(&[0x0d, 0x00, lo, hi])?;
        let reading = self.read_resource_contents(resource, max);
        let close = self.resource_request(&[0x05, 0x01, 0x00]);
        let data = reading?;
        close?;
        Ok(data)
    }

    /// Probe an ID with OPEN only. A definitive absent reply invalidates this session.
    pub fn probe_resource_exists(&mut self, resource: u16) -> Result<bool, Error> {
        let [lo, hi] = resource.to_le_bytes();
        match self.resource_request(&[0x0d, 0x00, lo, hi]) {
            Ok(_) => {
                self.resource_request(&[0x05, 0x01, 0x00])?;
                Ok(true)
            }
            Err(Error::Status(6)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Replace a small, existing resource without changing its length.
    pub fn replace_small_resource(&mut self, resource: u16, bytes: &[u8]) -> Result<(), Error> {
        const MAX_PAYLOAD: usize = REPORT_BYTES - 8;
        Self::validate_resource_write_size(resource, bytes, MAX_PAYLOAD)?;
        self.write_resource_contents(resource, bytes, bytes.len())
    }

    /// Resize an existing small resource using one WRITE_BEGIN payload.
    ///
    /// The caller must compare the complete old contents and validate the
    /// proposed format before resizing it. OPEN/STAT checks its old length again.
    pub fn resize_small_resource(
        &mut self,
        resource: u16,
        expected_len: usize,
        bytes: &[u8],
    ) -> Result<(), Error> {
        const MAX_PAYLOAD: usize = REPORT_BYTES - 8;
        const MAX_PREVIOUS_BYTES: usize = REPORT_BYTES - 1;
        Self::validate_resource_write_size(resource, bytes, MAX_PAYLOAD)?;
        if !(1..=MAX_PREVIOUS_BYTES).contains(&expected_len) {
            return Err(Error::ResourceSize {
                resource,
                size: u32::try_from(expected_len).unwrap_or(u32::MAX),
                max: MAX_PREVIOUS_BYTES as u16,
            });
        }
        self.write_resource_contents(resource, bytes, expected_len)
    }

    /// Replace an existing resource of up to two blocks without changing its length.
    pub fn replace_resource(&mut self, resource: u16, bytes: &[u8]) -> Result<(), Error> {
        const MAX_PAYLOAD: usize = (REPORT_BYTES - 8) + (REPORT_BYTES - 4);
        Self::validate_resource_write_size(resource, bytes, MAX_PAYLOAD)?;
        self.write_resource_contents(resource, bytes, bytes.len())
    }

    /// Create and write a small user resource.
    ///
    /// The caller must establish that the ID is unused by a definitive OPEN
    /// probe on a separate, discarded session. CREATE can acknowledge an
    /// existing ID and must never be used to probe for availability.
    /// An acknowledged CREATE may leave an allocated resource if a later
    /// step fails. The caller must read back the bytes before linking it.
    pub fn create_small_resource(&mut self, resource: u16, bytes: &[u8]) -> Result<(), Error> {
        const FIRST_USER_ID: u16 = 28_000;
        const LAST_USER_ID: u16 = 32_767;
        const RESERVED_COLOR_ID: u16 = 28_049;
        const MAX_PAYLOAD: usize = REPORT_BYTES - 8;
        if !(FIRST_USER_ID..=LAST_USER_ID).contains(&resource) || resource == RESERVED_COLOR_ID {
            return Err(Error::InvalidCreationResource(resource));
        }
        Self::validate_resource_write_size(resource, bytes, MAX_PAYLOAD)?;
        let [lo, hi] = resource.to_le_bytes();
        self.resource_request(&[0x0b, lo, hi])?;
        self.write_resource_contents(resource, bytes, 0)
    }

    fn validate_resource_write_size(
        resource: u16,
        bytes: &[u8],
        limit: usize,
    ) -> Result<(), Error> {
        if bytes.is_empty() || bytes.len() > limit {
            return Err(Error::ResourceSize {
                resource,
                size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                max: limit as u16,
            });
        }
        Ok(())
    }

    fn write_resource_contents(
        &mut self,
        resource: u16,
        bytes: &[u8],
        expected_len: usize,
    ) -> Result<(), Error> {
        const HANDLE: u8 = 2;
        let [lo, hi] = resource.to_le_bytes();
        self.resource_request(&[0x0d, HANDLE, lo, hi])?;
        let write = (|| {
            let reply = self.resource_request(&[0x09, HANDLE])?.0;
            let actual = u32::from_le_bytes([reply[6], reply[7], reply[8], reply[9]]);
            if actual != expected_len as u32 {
                return Err(Error::ResourceWriteSize {
                    resource,
                    expected: expected_len,
                    actual,
                });
            }
            let (first, continuation) = bytes.split_at(bytes.len().min(REPORT_BYTES - 8));
            let mut command = Vec::with_capacity(6 + first.len());
            command.extend_from_slice(&[0x06, HANDLE]);
            command.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            command.extend_from_slice(first);
            self.resource_request(&command)?;
            if !continuation.is_empty() {
                command.clear();
                command.extend_from_slice(&[0x07, HANDLE]);
                command.extend_from_slice(continuation);
                self.resource_request(&command)?;
            }
            Ok(())
        })();
        let close = self.resource_request(&[0x05, 0x01, HANDLE]);
        write?;
        close?;
        Ok(())
    }

    fn read_resource_contents(&mut self, resource: u16, max: u16) -> Result<Vec<u8>, Error> {
        let status = self.resource_request(&[0x09, 0x00])?.0;
        let size = u32::from_le_bytes([status[6], status[7], status[8], status[9]]);
        if size > u32::from(max) {
            return Err(Error::ResourceSize {
                resource,
                size,
                max,
            });
        }
        let size = size as usize;
        let mut data = Vec::with_capacity(size);
        while data.len() < size {
            let report = self.resource_request(&[0x08, 0x00])?.0;
            let count = (size - data.len()).min(REPORT_BYTES - DATA);
            data.extend_from_slice(&report[DATA..DATA + count]);
        }
        Ok(data)
    }

    fn resource_request(&mut self, command: &[u8]) -> Result<Reply, Error> {
        let mut report = [0; REPORT_BYTES];
        report[1] = 0x08;
        report[2..2 + command.len()].copy_from_slice(command);
        self.exchange(report, Duration::from_millis(500))
    }

    fn exchange(&mut self, report: Report, timeout: Duration) -> Result<Reply, Error> {
        let transport = self.transport.as_mut().ok_or(Error::BrokenSession)?;
        let mut reply = [0; REPORT_BYTES];
        let result = transport
            .exchange(&report, &mut reply, timeout)
            .map_err(Error::from)
            .and_then(|()| Reply::for_opcode(&reply, report[2]));
        if result.is_err() {
            // Bragi replies lack a request sequence ID. Never reuse a failed stream.
            self.transport = None;
        }
        result
    }
}

pub const POLLING_RATES: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn rate_hz(code: u32) -> Result<u16, Error> {
    code.checked_sub(1)
        .and_then(|index| POLLING_RATES.get(index as usize))
        .copied()
        .ok_or(Error::UnknownRate(code))
}

/// OpenLinkHub packet for research. Callers can render this report offline.
pub fn polling_write_preview(hz: u16) -> Result<Report, Error> {
    polling_rate_write(0x01, hz)
}

fn polling_rate_write(property: u8, hz: u16) -> Result<Report, Error> {
    let code = POLLING_RATES
        .iter()
        .position(|&rate| rate == hz)
        .ok_or(Error::InvalidRate(hz))? as u8
        + 1;
    let mut report = [0; REPORT_BYTES];
    report[..6].copy_from_slice(&[0, 0x08, 0x01, property, 0, code]);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct Mock(VecDeque<(Report, Result<Report, corsair_hid::Error>)>);

    impl Transport for Mock {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            timeout: Duration,
        ) -> Result<(), corsair_hid::Error> {
            let (expected, response) = self.0.pop_front().unwrap();
            assert_eq!(request, expected);
            let expected_timeout = match expected[2] {
                2 if expected[3] == 0xc7 => 100,
                1 if expected[4] == 0
                    && matches!(expected[3], 0x01 | 0x45 | 0xe1 | 0xe5 | 0xef) =>
                {
                    650
                }
                1 | 2 => 250,
                _ => 500,
            };
            assert_eq!(timeout, Duration::from_millis(expected_timeout));
            reply.copy_from_slice(&response?);
            Ok(())
        }
    }

    fn firmware_mock() -> Mock {
        let mut reply = [0; REPORT_BYTES];
        reply[..8].copy_from_slice(&[0, 0, 2, 0, 1, 12, 54, 0]);
        Mock([(Read::Firmware.report(), Ok(reply))].into())
    }

    #[test]
    fn request_and_response_shape() {
        let report = Read::SensorRest.report();
        assert_eq!(&report[..6], &[0, 8, 2, 0xc6, 0, 3]);
        assert!(report[6..].iter().all(|&byte| byte == 0));
        let report = Read::GameFlashTapKeyTwo.report();
        assert_eq!(&report[..6], &[0, 8, 2, 0x04, 0x01, 0]);
        assert!(report[6..].iter().all(|&byte| byte == 0));
        let version = Session::new(firmware_mock())
            .read(Read::Firmware)
            .unwrap()
            .firmware();
        assert_eq!(version.to_string(), "1.12.54");
    }

    #[test]
    fn sets_validated_brightness_and_requires_a_successful_reply() {
        let accepted = resource_exchange(&[1, 2, 0, 0x58, 0x02], 4, &[]);
        let rejected = resource_exchange(&[1, 2, 0, 0x20, 0x03], 3, &[5]);
        let mut session = Session::new(Mock([accepted, rejected].into()));
        assert!(matches!(
            session.set_brightness(1001),
            Err(Error::InvalidBrightness(1001))
        ));
        session.set_brightness(600).unwrap();
        assert!(matches!(session.set_brightness(800), Err(Error::Status(5))));
        assert!(matches!(
            session.set_brightness(800),
            Err(Error::BrokenSession)
        ));
    }

    #[test]
    fn edits_only_the_requested_performance_property() {
        let polling = resource_exchange(&[1, 0x01, 0, 7], 4, &[]);
        let game_polling = resource_exchange(&[1, 0xe5, 0, 6], 4, &[]);
        let override_enabled = resource_exchange(&[1, 0xef, 0, 1], 4, &[]);
        let game = resource_exchange(&[1, 0xe1, 0, 1], 4, &[]);
        let lock = resource_exchange(&[1, 0x45, 0, 0], 4, &[]);
        let rejected = resource_exchange(&[1, 0x01, 0, 4], 3, &[5]);
        let mut session = Session::new(Mock(
            [
                polling,
                game_polling,
                override_enabled,
                game,
                lock,
                rejected,
            ]
            .into(),
        ));
        assert!(matches!(
            session.set_polling_rate(750),
            Err(Error::InvalidRate(750))
        ));
        session.set_polling_rate(8000).unwrap();
        session.set_game_polling_rate(4000).unwrap();
        session.set_game_polling_override(true).unwrap();
        session.set_game_mode(true).unwrap();
        session.set_win_lock(false).unwrap();
        assert!(matches!(
            session.set_polling_rate(1000),
            Err(Error::Status(5))
        ));
    }

    fn resource_exchange(
        command: &[u8],
        offset: usize,
        payload: &[u8],
    ) -> (Report, Result<Report, corsair_hid::Error>) {
        let mut request = [0; REPORT_BYTES];
        request[1] = 8;
        request[2..2 + command.len()].copy_from_slice(command);
        let mut reply = [0; REPORT_BYTES];
        reply[2] = command[0];
        reply[offset..offset + payload.len()].copy_from_slice(payload);
        (request, Ok(reply))
    }

    #[test]
    fn game_mode_setters_address_only_the_native_override_properties() {
        let fields = [
            (Read::GameLightingOverride, 0x00e3_u16, 1_u32),
            (Read::GameLightingColor, 0x00e4, 0x0012_3456),
            (Read::GameBrightness, 0x00ea, 990),
            (Read::GameWinLockOverride, 0x00eb, 1),
            (Read::GameSwitchAnimation, 0x00ee, 0),
            (Read::GameActuationOverride, 0x00fa, 1),
            (Read::GameFlashTapOverride, 0x0100, 0),
            (Read::GameFlashTapPriority, 0x0101, 2),
            (Read::GameFlashTapColor, 0x0102, 0x0065_4321),
            (Read::GameFlashTapKeyOne, 0x0103, 0x04),
            (Read::GameFlashTapKeyTwo, 0x0104, 0x07),
        ];
        let steps = fields.map(|(_, id, value)| {
            let [lo, hi] = id.to_le_bytes();
            let [a, b, c, d] = value.to_le_bytes();
            resource_exchange(&[1, lo, hi, a, b, c, d], 4, &[])
        });
        let mut session = Session::new(Mock(steps.into()));
        for (field, _, value) in fields {
            session.set_game_mode_setting(field, value).unwrap();
        }
        for (field, value) in [
            (Read::GameBrightness, 999),
            (Read::FlashTapState, 1),
            (Read::GameFlashTapPriority, 3),
            (Read::GameLightingColor, 0x0100_0000),
        ] {
            assert!(matches!(
                session.set_game_mode_setting(field, value),
                Err(Error::InvalidGameModeSetting(..))
            ));
        }
        assert!(session.transport.unwrap().0.is_empty());
    }

    #[test]
    fn resource_probe_only_treats_open_status_six_as_absence() {
        let open = [0x0d, 0, 0xfc, 0x7f];
        let close = [0x05, 0x01, 0];
        let mut present = Session::new(Mock(
            [
                resource_exchange(&open, 4, &[]),
                resource_exchange(&close, 4, &[]),
            ]
            .into(),
        ));
        assert!(present.probe_resource_exists(0x7ffc).unwrap());
        assert!(present.transport.unwrap().0.is_empty());

        let mut absent = Session::new(Mock([resource_exchange(&open, 3, &[6])].into()));
        assert!(!absent.probe_resource_exists(0x7ffc).unwrap());
        assert!(absent.transport.is_none());

        let mut failed_close = Session::new(Mock(
            [
                resource_exchange(&open, 4, &[]),
                resource_exchange(&close, 3, &[6]),
            ]
            .into(),
        ));
        assert!(matches!(
            failed_close.probe_resource_exists(0x7ffc),
            Err(Error::Status(6))
        ));
        assert!(failed_close.transport.is_none());
    }

    #[test]
    fn resizes_an_existing_descriptor_with_one_write_block() {
        for (old_length, new_bytes) in [(2_u32, &[1, 2, 3][..]), (4_u32, &[5][..])] {
            let mut write = vec![0x06, 2];
            write.extend((new_bytes.len() as u32).to_le_bytes());
            write.extend(new_bytes);
            let mut session = Session::new(Mock(
                [
                    resource_exchange(&[0x0d, 2, 0x60, 0x6d], 4, &[]),
                    resource_exchange(&[0x09, 2], 6, &old_length.to_le_bytes()),
                    resource_exchange(&write, 4, &[]),
                    resource_exchange(&[0x05, 0x01, 2], 4, &[]),
                ]
                .into(),
            ));
            session
                .resize_small_resource(0x6d60, old_length as usize, new_bytes)
                .unwrap();
            assert!(session.transport.unwrap().0.is_empty());
        }
    }

    #[test]
    fn descriptor_resize_checks_old_length_and_never_uses_a_continuation() {
        let mut session = Session::new(Mock(
            [
                resource_exchange(&[0x0d, 2, 0x60, 0x6d], 4, &[]),
                resource_exchange(&[0x09, 2], 6, &64_u32.to_le_bytes()),
                resource_exchange(&[0x05, 0x01, 2], 4, &[]),
            ]
            .into(),
        ));
        assert!(matches!(
            session.resize_small_resource(0x6d60, 63, &[1, 2, 3]),
            Err(Error::ResourceWriteSize {
                actual: 64,
                expected: 63,
                ..
            })
        ));
        assert!(session.transport.unwrap().0.is_empty());

        let mut session = Session::new(Mock(Default::default()));
        assert!(matches!(
            session.resize_small_resource(0x6d60, 64, &[0; REPORT_BYTES - 7]),
            Err(Error::ResourceSize { .. })
        ));
    }

    #[test]
    fn static_resource_replacement_checks_existing_length_and_closes_handle() {
        let open = resource_exchange(&[0x0d, 2, 0x91, 0x6d], 4, &[]);
        let size = resource_exchange(&[0x09, 2], 6, &[3, 0, 0, 0]);
        let write = resource_exchange(&[0x06, 2, 3, 0, 0, 0, 0x8e, 0x29, 0xd4], 4, &[]);
        let close = resource_exchange(&[0x05, 0x01, 2], 4, &[]);
        let mut session = Session::new(Mock([open, size, write, close].into()));
        session
            .replace_small_resource(0x6d91, &[0x8e, 0x29, 0xd4])
            .unwrap();

        let open = resource_exchange(&[0x0d, 2, 0x91, 0x6d], 4, &[]);
        let size = resource_exchange(&[0x09, 2], 6, &[9, 0, 0, 0]);
        let close = resource_exchange(&[0x05, 0x01, 2], 4, &[]);
        let mut session = Session::new(Mock([open, size, close].into()));
        assert!(matches!(
            session.replace_small_resource(0x6d91, &[0x8e, 0x29, 0xd4]),
            Err(Error::ResourceWriteSize {
                actual: 9,
                expected: 3,
                ..
            })
        ));
    }

    #[test]
    fn creation_opens_and_writes_only_an_empty_user_resource() {
        let steps = [
            resource_exchange(&[0x0b, 0x00, 0x70], 4, &[]),
            resource_exchange(&[0x0d, 2, 0x00, 0x70], 4, &[]),
            resource_exchange(&[0x09, 2], 6, &0_u32.to_le_bytes()),
            resource_exchange(&[0x06, 2, 3, 0, 0, 0, 0x11, 0x22, 0x33], 4, &[]),
            resource_exchange(&[0x05, 0x01, 2], 4, &[]),
        ];
        let mut session = Session::new(Mock(steps.into()));
        session
            .create_small_resource(0x7000, &[0x11, 0x22, 0x33])
            .unwrap();
        assert!(session.transport.unwrap().0.is_empty());
    }

    #[test]
    fn acknowledged_creation_cannot_overwrite_nonempty_resource() {
        let steps = [
            resource_exchange(&[0x0b, 0x00, 0x70], 4, &[]),
            resource_exchange(&[0x0d, 2, 0x00, 0x70], 4, &[]),
            resource_exchange(&[0x09, 2], 6, &42_u32.to_le_bytes()),
            resource_exchange(&[0x05, 0x01, 2], 4, &[]),
        ];
        let mut session = Session::new(Mock(steps.into()));
        assert!(matches!(
            session.create_small_resource(0x7000, &[0x11]),
            Err(Error::ResourceWriteSize {
                resource: 0x7000,
                expected: 0,
                actual: 42,
            })
        ));
        assert!(session.transport.unwrap().0.is_empty());
    }

    #[test]
    fn invalid_creation_parameters_do_not_send_reports() {
        let mut session = Session::new(Mock(Default::default()));
        for resource in [27_999, 28_049, 32_768] {
            assert!(matches!(
                session.create_small_resource(resource, &[1]),
                Err(Error::InvalidCreationResource(id)) if resource == id
            ));
        }
        for bytes in [&[][..], &[0; REPORT_BYTES - 7]] {
            assert!(matches!(
                session.create_small_resource(0x7000, bytes),
                Err(Error::ResourceSize { .. })
            ));
        }
    }

    #[test]
    fn rejected_creation_breaks_the_session() {
        let steps = [resource_exchange(&[0x0b, 0x00, 0x70], 3, &[6])];
        let mut session = Session::new(Mock(steps.into()));
        assert!(matches!(
            session.create_small_resource(0x7000, &[1]),
            Err(Error::Status(6))
        ));
        assert!(matches!(
            session.read_resource(0x7000, 10),
            Err(Error::BrokenSession)
        ));
    }

    #[test]
    fn primary_resource_replacement_uses_total_length_and_a_raw_continuation() {
        let mut bytes = vec![0x11; 249];
        bytes.extend([0x22; 138]);
        let mut first = vec![0x06, 2];
        first.extend(387_u32.to_le_bytes());
        first.extend([0x11; 249]);
        let mut continuation = vec![0x07, 2];
        continuation.extend([0x22; 138]);
        let steps = [
            resource_exchange(&[0x0d, 2, 0x69, 0x6d], 4, &[]),
            resource_exchange(&[0x09, 2], 6, &387_u32.to_le_bytes()),
            resource_exchange(&first, 4, &[]),
            resource_exchange(&continuation, 4, &[]),
            resource_exchange(&[0x05, 0x01, 2], 4, &[]),
        ];
        let mut session = Session::new(Mock(steps.into()));
        session.replace_resource(0x6d69, &bytes).unwrap();
    }

    #[test]
    fn resource_read_uses_declared_length_and_closes_handle() {
        let steps = [
            resource_exchange(&[0x0d, 0, 0x69, 0x6d], 4, &[]),
            resource_exchange(&[0x09, 0], 6, &387_u32.to_le_bytes()),
            resource_exchange(&[0x08, 0], 4, &[0x11; 253]),
            resource_exchange(&[0x08, 0], 4, &[0x22; 253]),
            resource_exchange(&[0x05, 1, 0], 4, &[]),
        ];
        let mut session = Session::new(Mock(steps.into()));
        let data = session.read_resource(0x6d69, 387).unwrap();
        assert_eq!(data[..253], [0x11; 253]);
        assert_eq!(data[253..], [0x22; 134]);
        assert!(session.transport.unwrap().0.is_empty());
    }

    #[test]
    fn oversized_resource_is_closed_without_reading_payload() {
        let steps = [
            resource_exchange(&[0x0d, 0, 0x0f, 0], 4, &[]),
            resource_exchange(&[0x09, 0], 6, &15_u32.to_le_bytes()),
            resource_exchange(&[0x05, 1, 0], 4, &[]),
        ];
        let mut session = Session::new(Mock(steps.into()));
        assert!(matches!(
            session.read_resource(0x000f, 14),
            Err(Error::ResourceSize { size: 15, .. })
        ));
        assert!(session.transport.unwrap().0.is_empty());
    }
    #[test]
    fn timeout_requires_reconnection() {
        let mock = Mock(
            [(
                Read::Firmware.report(),
                Err(corsair_hid::Error::Timeout("read")),
            )]
            .into(),
        );
        let mut session = Session::new(mock);
        assert!(matches!(
            session.read(Read::Firmware),
            Err(Error::Hid(corsair_hid::Error::Timeout(_)))
        ));
        assert!(matches!(
            session.read(Read::Firmware),
            Err(Error::BrokenSession)
        ));
        assert!(Session::new(firmware_mock()).read(Read::Firmware).is_ok());
    }

    #[test]
    fn disconnect_and_short_frames_stop_a_session() {
        let disconnected = corsair_hid::Error::Windows {
            operation: "ReadFile",
            source: std::io::Error::from(std::io::ErrorKind::NotConnected),
        };
        let mut session = Session::new(Mock([(Read::Firmware.report(), Err(disconnected))].into()));
        assert!(matches!(session.read(Read::Firmware), Err(Error::Hid(_))));
        assert!(matches!(
            session.read(Read::Firmware),
            Err(Error::BrokenSession)
        ));
        assert!(matches!(Reply::parse(&[0; 5]), Err(Error::Length(5))));
    }

    #[test]
    fn unexpected_replies_and_sensor_ranges() {
        let mut data = [0; REPORT_BYTES];
        assert!(matches!(Reply::parse(&data), Err(Error::Header(_))));
        data[2] = 2;
        data[3] = 4;
        assert!(matches!(Reply::parse(&data), Err(Error::Status(4))));
        data[3] = 0;
        data[5] = 0x40;
        assert!(matches!(
            Reply::parse(&data).unwrap().words(1),
            Err(Error::SensorData)
        ));
        data[5] = 0x3f;
        assert_eq!(Reply::parse(&data).unwrap().words(1).unwrap(), [0x3f00]);
        assert!(matches!(
            Reply::parse(&data).unwrap().words(0),
            Err(Error::SensorData)
        ));
    }

    #[test]
    fn polling_uses_only_documented_values() {
        assert_eq!(rate_hz(7).unwrap(), 8000);
        assert!(rate_hz(0).is_err());
        assert!(rate_hz(8).is_err());
        assert!(polling_write_preview(750).is_err());
        assert_eq!(
            &polling_write_preview(1000).unwrap()[..6],
            &[0, 8, 1, 1, 0, 4]
        );
    }
}

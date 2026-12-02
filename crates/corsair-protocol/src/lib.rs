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
    Region,
    PollingRate,
    GameMode,
    SensorRest,
    SensorBottom,
    SensorSnapshot,
}

impl Read {
    pub fn report(self) -> Report {
        let (property, sub) = match self {
            Self::Vendor => (0x11, 0),
            Self::Product => (0x12, 0),
            Self::Firmware => (0x13, 0),
            Self::Region => (0x41, 0),
            Self::PollingRate => (0x01, 0),
            Self::GameMode => (0xe1, 0),
            Self::SensorRest => (0xc6, 3),
            Self::SensorBottom => (0xc6, 2),
            Self::SensorSnapshot => (0xc7, 0),
        };
        let mut report = [0; REPORT_BYTES];
        report[..6].copy_from_slice(&[0, 0x08, 0x02, property, 0, sub]);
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
    #[error("Sensor data is out of range or has the wrong length")]
    SensorData,
    #[error("Unknown polling rate code: {0}")]
    UnknownRate(u32),
    #[error("{0} Hz is not a documented polling rate")]
    InvalidRate(u16),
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

const RATES: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

pub fn rate_hz(code: u32) -> Result<u16, Error> {
    code.checked_sub(1)
        .and_then(|index| RATES.get(index as usize))
        .copied()
        .ok_or(Error::UnknownRate(code))
}

/// OpenLinkHub packet for research. Callers can render this report offline.
pub fn polling_write_preview(hz: u16) -> Result<Report, Error> {
    let code = RATES
        .iter()
        .position(|&rate| rate == hz)
        .ok_or(Error::InvalidRate(hz))? as u8
        + 1;
    let mut report = [0; REPORT_BYTES];
    report[..6].copy_from_slice(&[0, 0x08, 0x01, 0x01, 0, code]);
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
                2 => 250,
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
        let version = Session::new(firmware_mock())
            .read(Read::Firmware)
            .unwrap()
            .firmware();
        assert_eq!(version.to_string(), "1.12.54");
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

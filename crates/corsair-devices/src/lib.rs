#![forbid(unsafe_code)]

mod digital;
mod mapper;
mod memory;

use corsair_hid::{Caps, Interface, Native, Transport};
use corsair_protocol::{Firmware, REPORT_BYTES, Read, Session, rate_hz};
pub use digital::{ConsumerControl, ConsumerControls, DigitalKeys, StandardKeys};
use mapper::{Calibration, Map};
pub use memory::{
    ActuationEntry, ActuationTable, ProfileSlot, iso_actuation_key_id, iso_actuation_usage,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

pub const VID: u16 = 0x1b1c;
pub const PID: u16 = 0x2b14;
pub const MODEL: &str = "Corsair K70 PRO TKL";
pub const APP_VERSION: &str = env!("CORSAIR_APP_VERSION");
pub const KNOWN_FIRMWARE: Firmware = Firmware {
    major: 1,
    minor: 12,
    build: 54,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Ansi,
    Iso,
    Jis,
    Other(u32),
}

impl Region {
    fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Ansi,
            2 => Self::Iso,
            4 => Self::Jis,
            _ => Self::Other(code),
        }
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ansi => f.write_str("ANSI"),
            Self::Iso => f.write_str("ISO"),
            Self::Jis => f.write_str("JIS"),
            Self::Other(code) => write!(f, "Layout code {code}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub vid: u16,
    pub pid: u16,
    pub firmware: Firmware,
    pub region: Region,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct KeyTravel {
    pub usage: u16,
    pub raw_adc: u16,
    pub tenths_mm: u8,
}

#[derive(Debug, Serialize)]
pub struct InterfaceReport {
    #[serde(flatten)]
    pub interface: Interface,
    pub caps: Option<Caps>,
    pub error: Option<String>,
    pub control: bool,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Hid(#[from] corsair_hid::Error),
    #[error(transparent)]
    Protocol(#[from] corsair_protocol::Error),
    #[error(transparent)]
    Calibration(#[from] mapper::CalibrationError),
    #[error("{MODEL} (1B1C:2B14) was not found on USB")]
    NoDevice,
    #[error("Expected exactly one IF1 FF42:0001 control collection with 257-byte reports")]
    Control,
    #[error("The Bragi identity does not match 1B1C:2B14")]
    WrongIdentity,
    #[error("This operation requires firmware {KNOWN_FIRMWARE}. Detected {0}")]
    Firmware(Firmware),
    #[error("The analog map is unavailable for {0}")]
    Region(Region),
    #[error("Digital key reads are verified for ISO. Detected {0}")]
    DigitalRegion(Region),
    #[error("Expected exactly one MI_02 FF42:0002 collection with 65-byte reports")]
    DigitalCollection,
    #[error("Expected exactly one MI_00 consumer collection with 3-byte reports")]
    ConsumerCollection,
    #[error("Received a {0}-byte key notification. Expected 64 bytes")]
    DigitalLength(usize),
    #[error("Onboard memory reads are verified for ISO. Detected {0}")]
    MemoryRegion(Region),
    #[error("Slot {0} is outside the range 1–5")]
    InvalidSlot(u8),
    #[error("Unexpected onboard memory format in resource 0x{0:04x}")]
    MemoryFormat(u16),
    #[error("Close the applications that may be using the control collection: {0}")]
    Conflict(String),
}

fn approved_caps(caps: Caps) -> bool {
    caps.vid == VID
        && caps.pid == PID
        && caps.usage_page == 0xff42
        && caps.usage == 1
        && usize::from(caps.input_bytes) == REPORT_BYTES
        && usize::from(caps.output_bytes) == REPORT_BYTES
}

pub fn interfaces() -> Result<Vec<InterfaceReport>, Error> {
    Ok(corsair_hid::enumerate(VID, PID)?
        .into_iter()
        .map(|interface| match corsair_hid::inspect(&interface) {
            Ok(caps) => InterfaceReport {
                control: interface.interface_number == Some(1) && approved_caps(caps),
                interface,
                caps: Some(caps),
                error: None,
            },
            Err(error) => InterfaceReport {
                interface,
                caps: None,
                error: Some(error.to_string()),
                control: false,
            },
        })
        .collect())
}

pub struct Device<T = Native> {
    session: Session<T>,
    identity: Identity,
}

impl Device<Native> {
    pub fn connect() -> Result<Self, Error> {
        let interfaces = interfaces()?;
        if interfaces.is_empty() {
            return Err(Error::NoDevice);
        }
        let mut possible = interfaces.iter().filter(|item| item.control);
        let candidate = possible.next().ok_or(Error::Control)?;
        if possible.next().is_some() {
            return Err(Error::Control);
        }
        let conflicts = corsair_hid::conflicting_processes()?;
        if !conflicts.is_empty() {
            return Err(Error::Conflict(conflicts.join(", ")));
        }
        tracing::debug!("Opening exact IF1 HID control collection");
        let device = Native::open(&candidate.interface, candidate.caps.ok_or(Error::Control)?)?;
        Self::identify(device)
    }
}

impl<T: Transport> Device<T> {
    fn identify(transport: T) -> Result<Self, Error> {
        let mut session = Session::new(transport);
        let vid = session.read(Read::Vendor)?.value();
        let pid = session.read(Read::Product)?.value();
        if vid != u32::from(VID) || pid != u32::from(PID) {
            return Err(Error::WrongIdentity);
        }
        let firmware = session.read(Read::Firmware)?.firmware();
        let region = Region::from_code(session.read(Read::Region)?.value());
        Ok(Self {
            session,
            identity: Identity {
                vid: VID,
                pid: PID,
                firmware,
                region,
            },
        })
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    fn require_firmware(&self) -> Result<(), Error> {
        if self.identity.firmware != KNOWN_FIRMWARE {
            return Err(Error::Firmware(self.identity.firmware));
        }
        Ok(())
    }

    pub fn polling_rate(&mut self) -> Result<u16, Error> {
        self.require_firmware()?;
        Ok(rate_hz(self.session.read(Read::PollingRate)?.value())?)
    }

    pub fn analog(mut self) -> Result<Analog<T>, Error> {
        self.require_firmware()?;
        let map =
            Map::for_region(self.identity.region).ok_or(Error::Region(self.identity.region))?;
        let len = map.hid.len();
        let rest = self.session.read(Read::SensorRest)?.words(len)?;
        let bottom = self.session.read(Read::SensorBottom)?.words(len)?;
        let check = self.session.read(Read::SensorRest)?.words(len)?;
        let calibration = Calibration::new(map, rest, bottom, check)?;
        Ok(Analog {
            device: Some(self),
            calibration,
        })
    }
}

pub struct Analog<T = Native> {
    device: Option<Device<T>>,
    calibration: Calibration,
}

impl<T: Transport> Analog<T> {
    pub fn game_mode(&mut self) -> Result<Option<bool>, Error> {
        let device = self
            .device
            .as_mut()
            .ok_or(corsair_protocol::Error::BrokenSession)?;
        Ok(match device.session.read(Read::GameMode)?.value() {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    }

    pub fn sample(&mut self) -> Result<Vec<KeyTravel>, Error> {
        let count = self.calibration.map.hid.len();
        let device = self
            .device
            .as_mut()
            .ok_or(corsair_protocol::Error::BrokenSession)?;
        let result = device
            .session
            .read(Read::SensorSnapshot)
            .and_then(|reply| reply.words(count));
        match result {
            Ok(samples) => Ok(samples
                .into_iter()
                .zip(self.calibration.map.hid)
                .enumerate()
                .filter(|&(_, (_, &usage))| usage != 0)
                .map(|(index, (raw_adc, &usage))| KeyTravel {
                    usage,
                    raw_adc,
                    tenths_mm: self.calibration.steps(index, raw_adc),
                })
                .collect()),
            Err(error) => {
                self.device = None;
                Err(error.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, time::Duration};

    struct Fake(VecDeque<(Read, Vec<u8>)>);

    impl Transport for Fake {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            let (cmd, data) = self.0.pop_front().unwrap();
            assert_eq!(request, cmd.report());
            reply[..4].copy_from_slice(&[0, 0, 2, 0]);
            reply[4..4 + data.len()].copy_from_slice(&data);
            Ok(())
        }
    }

    fn identity(firmware: u32, pid: u16) -> VecDeque<(Read, Vec<u8>)> {
        [
            (Read::Vendor, VID.into()),
            (Read::Product, pid.into()),
            (Read::Firmware, firmware),
            (Read::Region, 2),
        ]
        .into_iter()
        .map(|(cmd, value)| (cmd, value.to_le_bytes().to_vec()))
        .collect()
    }

    #[test]
    fn gates_wrong_identity_and_unverified_firmware() {
        assert!(matches!(
            Device::identify(Fake(identity(0x00360c01, 0x2b15))),
            Err(Error::WrongIdentity)
        ));
        let mut device = Device::identify(Fake(identity(0x002a0801, PID))).unwrap();
        assert!(matches!(device.polling_rate(), Err(Error::Firmware(_))));
    }

    #[test]
    fn reads_iso_travel_with_the_real_session_sequence() {
        let mut mock = identity(0x00360c01, PID);
        let words = |value: u16| value.to_le_bytes().repeat(64);
        mock.extend([
            (Read::PollingRate, 4_u32.to_le_bytes().to_vec()),
            (Read::SensorRest, words(2000)),
            (Read::SensorBottom, words(3000)),
            (Read::SensorRest, words(2000)),
            (Read::SensorSnapshot, words(2700)),
            (Read::SensorSnapshot, words(2000)),
            (Read::SensorSnapshot, words(0x4000)),
        ]);
        let mut device = Device::identify(Fake(mock)).unwrap();
        assert_eq!(device.identity().region, Region::Iso);
        assert_eq!(device.polling_rate().unwrap(), 1000);
        let mut stream = device.analog().unwrap();
        let keys = stream.sample().unwrap();
        assert_eq!(keys.len(), 62);
        assert!(keys.iter().all(|key| key.tenths_mm > 0));
        assert!(
            stream
                .sample()
                .unwrap()
                .iter()
                .all(|key| key.tenths_mm == 0)
        );
        assert!(stream.sample().is_err());
        assert!(matches!(
            stream.sample(),
            Err(Error::Protocol(corsair_protocol::Error::BrokenSession))
        ));
    }
}

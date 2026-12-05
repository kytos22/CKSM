#![cfg_attr(not(windows), forbid(unsafe_code))]

use serde::{Deserialize, Serialize};
use std::{fmt, io, time::Duration};
use thiserror::Error;

#[cfg(windows)]
pub mod audio;
#[cfg(all(windows, feature = "desktop-dialog"))]
pub mod file_dialog;
#[cfg(windows)]
mod pnp;
#[cfg(windows)]
mod raw_keys;
#[cfg(windows)]
pub mod usb;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub use raw_keys::KeyboardInput;
#[cfg(windows)]
pub use win32::{
    InputReports, Native, conflicting_processes, enumerate, init_selective_discovery, inspect,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Interface {
    pub vid: u16,
    pub pid: u16,
    pub interface_number: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
    pub usb_release: u16,
    pub product: Option<String>,
    #[serde(skip_serializing)]
    pub serial: Option<UsbSerial>,
    #[serde(skip_serializing)]
    pub path: String,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UsbSerial(String);

impl UsbSerial {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()
            && value.encode_utf16().count() <= 126
            && !value.chars().any(char::is_control))
        .then(|| Self(value.to_owned()))
    }

    pub fn is_valid(&self) -> bool {
        Self::parse(&self.0).as_ref() == Some(self)
    }

    pub fn masked(&self) -> String {
        let count = self.0.chars().count();
        let suffix: String = self
            .0
            .chars()
            .skip(count.saturating_sub(4).max(1))
            .collect();
        format!("••••{suffix}")
    }
}

impl fmt::Debug for UsbSerial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UsbSerial([redacted])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Caps {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_bytes: u16,
    pub output_bytes: u16,
    pub feature_bytes: u16,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("The native HID transport is available on Windows")]
    UnsupportedOs,
    #[error("HID enumeration: {0}")]
    Enumeration(String),
    #[error("{operation}: {details}")]
    InputReport {
        operation: &'static str,
        details: String,
    },
    #[error("{operation}: {source}")]
    Windows {
        operation: &'static str,
        source: io::Error,
    },
    #[error("{0}: timed out")]
    Timeout(&'static str),
    #[error("{operation}: received {actual} bytes, expected {expected}")]
    Short {
        operation: &'static str,
        actual: usize,
        expected: usize,
    },
    #[error("The handle does not match the selected HID collection")]
    WrongCollection,
    #[error("Invalid HID path")]
    InvalidPath,
    #[error("Reopen the HID session after an error")]
    Closed,
}

pub trait Transport {
    fn exchange(
        &mut self,
        request: &[u8],
        reply: &mut [u8],
        timeout: Duration,
    ) -> Result<(), Error>;
}

#[cfg(not(windows))]
pub struct Native;

#[cfg(not(windows))]
pub struct InputReports;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanKey {
    pub code: u16,
    pub down: bool,
}

#[cfg(not(windows))]
pub struct KeyboardInput;

#[cfg(not(windows))]
impl KeyboardInput {
    pub fn open(_: &[Interface]) -> Result<Self, Error> {
        Err(Error::UnsupportedOs)
    }

    pub fn sample(&self) -> Vec<ScanKey> {
        Vec::new()
    }
}

#[cfg(not(windows))]
impl InputReports {
    pub fn open(_: &Interface) -> Result<Self, Error> {
        Err(Error::UnsupportedOs)
    }

    pub fn read_pending(&self, _: &mut [u8]) -> Result<usize, Error> {
        Err(Error::UnsupportedOs)
    }
}
#[cfg(not(windows))]
impl Native {
    pub fn open(_: &Interface, _: Caps) -> Result<Self, Error> {
        Err(Error::UnsupportedOs)
    }

    pub fn open_shared(_: &Interface, _: Caps) -> Result<Self, Error> {
        Err(Error::UnsupportedOs)
    }

    pub fn serial_number(&self) -> Result<Option<UsbSerial>, Error> {
        Err(Error::UnsupportedOs)
    }

    pub fn exchange_matching(
        &mut self,
        _: &[u8],
        _: &mut [u8],
        _: Duration,
        _: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), Error> {
        Err(Error::UnsupportedOs)
    }
}
#[cfg(not(windows))]
impl Transport for Native {
    fn exchange(&mut self, _: &[u8], _: &mut [u8], _: Duration) -> Result<(), Error> {
        Err(Error::UnsupportedOs)
    }
}
#[cfg(not(windows))]
pub fn enumerate(_: u16, _: u16) -> Result<Vec<Interface>, Error> {
    Err(Error::UnsupportedOs)
}
#[cfg(not(windows))]
pub fn inspect(_: &Interface) -> Result<Caps, Error> {
    Err(Error::UnsupportedOs)
}
#[cfg(not(windows))]
pub fn conflicting_processes() -> Result<Vec<String>, Error> {
    Err(Error::UnsupportedOs)
}
#[cfg(not(windows))]
pub fn init_selective_discovery() {}

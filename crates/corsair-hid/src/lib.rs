#![cfg_attr(not(windows), forbid(unsafe_code))]

use serde::Serialize;
use std::{io, time::Duration};
use thiserror::Error;

#[cfg(windows)]
mod raw_keys;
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
    pub path: String,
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

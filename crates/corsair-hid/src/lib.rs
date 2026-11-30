#![cfg_attr(not(windows), forbid(unsafe_code))]

use serde::Serialize;
use std::{io, time::Duration};
use thiserror::Error;

#[cfg(windows)]
mod win32;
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
    #[error("el transporte HID nativo está disponible en Windows")]
    UnsupportedOs,
    #[error("enumeración HID: {0}")]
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
    #[error("{0}: tiempo de espera agotado")]
    Timeout(&'static str),
    #[error("{operation}: se recibieron {actual} bytes, se esperaban {expected}")]
    Short {
        operation: &'static str,
        actual: usize,
        expected: usize,
    },
    #[error("el handle no coincide con la colección HID seleccionada")]
    WrongCollection,
    #[error("la ruta HID no es válida")]
    InvalidPath,
    #[error("la sesión HID debe reabrirse después de un error")]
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

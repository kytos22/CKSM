use super::{Caps, Error, Interface, Transport, UsbSerial};
use std::{
    ffi::CString,
    io,
    mem::{size_of, size_of_val},
    ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FlushQueue, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetPreparsedData, HidD_GetSerialNumberString, HidP_GetCaps,
    },
    Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
    },
};

fn error(operation: &'static str) -> Error {
    Error::Windows {
        operation,
        source: io::Error::last_os_error(),
    }
}

struct Handle(HANDLE);

impl Handle {
    fn file(interface: &Interface, access: u32, sharing: u32) -> Result<Self, Error> {
        if interface.path.contains('\0') {
            return Err(Error::InvalidPath);
        }
        let path = interface.path.encode_utf16().chain([0]).collect::<Vec<_>>();
        // The path is NUL-terminated; Windows copies it during this call.
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                sharing,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(error("CreateFileW"));
        }
        Ok(Self(raw))
    }

    fn event() -> Result<Self, Error> {
        // This unnamed manual-reset event is owned by the returned handle.
        let raw = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if raw.is_null() {
            return Err(error("CreateEventW"));
        }
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Handle owns the successful Win32 result and closes it once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Applications call this once, before their first HidApi context is constructed.
pub fn init_selective_discovery() {
    hidapi::HidApi::disable_device_discovery();
}

pub fn enumerate(vid: u16, pid: u16) -> Result<Vec<Interface>, Error> {
    let mut api = hidapi::HidApi::new().map_err(|err| Error::Enumeration(err.to_string()))?;
    api.reset_devices()
        .map_err(|err| Error::Enumeration(err.to_string()))?;
    api.add_devices(vid, pid)
        .map_err(|err| Error::Enumeration(err.to_string()))?;
    let mut interfaces = api
        .device_list()
        .filter(|device| device.vendor_id() == vid && device.product_id() == pid)
        .map(|device| {
            let path = device
                .path()
                .to_str()
                .map_err(|_| Error::InvalidPath)?
                .to_owned();
            Ok(Interface {
                vid,
                pid,
                interface_number: u8::try_from(device.interface_number())
                    .ok()
                    .or_else(|| interface_from_path(&path)),
                usage_page: device.usage_page(),
                usage: device.usage(),
                usb_release: device.release_number(),
                product: device.product_string().map(str::to_owned),
                serial: device.serial_number().and_then(UsbSerial::parse),
                path,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    interfaces.sort_by(|left, right| left.path.cmp(&right.path));
    interfaces.dedup_by(|left, right| left.path == right.path);
    Ok(interfaces)
}

fn interface_from_path(path: &str) -> Option<u8> {
    let path = path.to_ascii_lowercase();
    let (_, suffix) = path.split_once("&mi_")?;
    let (number, separator) = suffix.split_at_checked(2)?;
    if !separator.starts_with(['&', '#']) {
        return None;
    }
    u8::from_str_radix(number, 16).ok()
}

fn caps(handle: &Handle) -> Result<Caps, Error> {
    let mut attributes = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    let mut preparsed = 0;
    let mut caps = HIDP_CAPS::default();
    // Windows fills the initialized output structures. The preparsed data is freed
    // immediately after querying it, including when HidP_GetCaps returns an error.
    unsafe {
        if !HidD_GetAttributes(handle.0, &mut attributes) {
            return Err(error("HidD_GetAttributes"));
        }
        if !HidD_GetPreparsedData(handle.0, &mut preparsed) {
            return Err(error("HidD_GetPreparsedData"));
        }
        let status = HidP_GetCaps(preparsed, &mut caps);
        HidD_FreePreparsedData(preparsed);
        if status != HIDP_STATUS_SUCCESS {
            return Err(Error::Enumeration(format!(
                "HidP_GetCaps: NTSTATUS 0x{:08x}",
                status as u32
            )));
        }
    }
    Ok(Caps {
        vid: attributes.VendorID,
        pid: attributes.ProductID,
        usage_page: caps.UsagePage,
        usage: caps.Usage,
        input_bytes: caps.InputReportByteLength,
        output_bytes: caps.OutputReportByteLength,
        feature_bytes: caps.FeatureReportByteLength,
    })
}

pub fn inspect(interface: &Interface) -> Result<Caps, Error> {
    let handle = Handle::file(interface, 0, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
    caps(&handle)
}

pub struct InputReports(hidapi::HidDevice);

impl InputReports {
    pub fn open(interface: &Interface) -> Result<Self, Error> {
        let path = CString::new(interface.path.as_str()).map_err(|_| Error::InvalidPath)?;
        let api = hidapi::HidApi::new().map_err(|err| Error::Enumeration(err.to_string()))?;
        let device = api.open_path(&path).map_err(|err| Error::InputReport {
            operation: "Open the HID notification collection",
            details: err.to_string(),
        })?;
        if let Some(serial) = &interface.serial {
            let actual = device
                .get_serial_number_string()
                .map_err(|err| Error::InputReport {
                    operation: "Read the HID notification collection serial",
                    details: err.to_string(),
                })?
                .as_deref()
                .and_then(UsbSerial::parse);
            if actual.as_ref() != Some(serial) {
                return Err(Error::WrongCollection);
            }
        }
        Ok(Self(device))
    }

    /// The Windows backend leaves the read pending when the queue is empty.
    pub fn read_pending(&self, report: &mut [u8]) -> Result<usize, Error> {
        self.0
            .read_timeout(report, 0)
            .map_err(|err| Error::InputReport {
                operation: "Read the HID notification",
                details: err.to_string(),
            })
    }
}

pub struct Native {
    handle: Option<Handle>,
    caps: Caps,
    event: Handle,
}

impl Native {
    pub fn open(interface: &Interface, expected: Caps) -> Result<Self, Error> {
        Self::open_with_share(interface, expected, 0)
    }

    /// For protocols that match replies to a distinct software address.
    pub fn open_shared(interface: &Interface, expected: Caps) -> Result<Self, Error> {
        Self::open_with_share(interface, expected, FILE_SHARE_READ | FILE_SHARE_WRITE)
    }

    fn open_with_share(interface: &Interface, expected: Caps, share: u32) -> Result<Self, Error> {
        let handle = Handle::file(interface, GENERIC_READ | GENERIC_WRITE, share)?;
        if caps(&handle)? != expected {
            return Err(Error::WrongCollection);
        }
        // The exclusive handle was verified. This only clears its input queue.
        if share == 0 && !unsafe { HidD_FlushQueue(handle.0) } {
            return Err(error("HidD_FlushQueue"));
        }
        Ok(Self {
            handle: Some(handle),
            caps: expected,
            event: Handle::event()?,
        })
    }

    pub fn serial_number(&self) -> Result<Option<UsbSerial>, Error> {
        let handle = self.handle.as_ref().ok_or(Error::Closed)?;
        let mut serial = [0u16; 127];
        // The initialized buffer holds the maximum USB string and its terminator.
        if !unsafe {
            HidD_GetSerialNumberString(
                handle.0,
                serial.as_mut_ptr().cast(),
                size_of_val(&serial) as u32,
            )
        } {
            return Err(error("HidD_GetSerialNumberString"));
        }
        let end = serial
            .iter()
            .position(|&unit| unit == 0)
            .ok_or(Error::WrongCollection)?;
        let value = String::from_utf16(&serial[..end]).map_err(|_| Error::WrongCollection)?;
        Ok(UsbSerial::parse(&value))
    }
}

enum Buffer<'a> {
    Write(&'a [u8]),
    Read(&'a mut [u8]),
}

fn transfer(
    handle: &Handle,
    event: &Handle,
    buffer: Buffer<'_>,
    deadline: Instant,
) -> Result<(), Error> {
    // The previous operation is complete. Clear its event before reusing it.
    if unsafe { ResetEvent(event.0) } == 0 {
        return Err(error("ResetEvent"));
    }
    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    let mut bytes = 0;
    // Each operation borrows its buffer for the full call and is completed or
    // canceled and drained before the buffer and OVERLAPPED leave this stack frame.
    let (operation, expected, started) = unsafe {
        match buffer {
            Buffer::Write(data) => (
                "WriteFile",
                data.len(),
                WriteFile(
                    handle.0,
                    data.as_ptr(),
                    data.len() as u32,
                    &mut bytes,
                    &mut overlapped,
                ),
            ),
            Buffer::Read(data) => (
                "ReadFile",
                data.len(),
                ReadFile(
                    handle.0,
                    data.as_mut_ptr(),
                    data.len() as u32,
                    &mut bytes,
                    &mut overlapped,
                ),
            ),
        }
    };
    if started == 0 {
        let source = io::Error::last_os_error();
        if source.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(Error::Windows { operation, source });
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ticks = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(u128::from(u32::MAX - 1)) as u32;
        // The operation owns exclusive use of this event until the wait completes.
        let wait = unsafe { WaitForSingleObject(event.0, ticks) };
        if wait != WAIT_OBJECT_0 {
            let failure = if wait == WAIT_TIMEOUT {
                Error::Timeout(operation)
            } else {
                error(operation)
            };
            // Even if cancellation races with completion, GetOverlappedResult waits
            // until the kernel is no longer using this stack frame or its buffer.
            unsafe {
                CancelIoEx(handle.0, &overlapped);
                GetOverlappedResult(handle.0, &overlapped, &mut bytes, 1);
            }
            return Err(failure);
        }
        // A signaled event indicates an operation result is ready.
        if unsafe { GetOverlappedResult(handle.0, &overlapped, &mut bytes, 0) } == 0 {
            return Err(error(operation));
        }
    }
    if bytes as usize != expected {
        return Err(Error::Short {
            operation,
            expected,
            actual: bytes as usize,
        });
    }
    Ok(())
}

impl Native {
    /// Sends one output report and discards unrelated input reports until a reply matches.
    pub fn exchange_matching(
        &mut self,
        request: &[u8],
        reply: &mut [u8],
        timeout: Duration,
        mut matches: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), Error> {
        let handle = self.handle.as_ref().ok_or(Error::Closed)?;
        if request.len() != usize::from(self.caps.output_bytes) {
            return Err(Error::Short {
                operation: "output report",
                expected: self.caps.output_bytes.into(),
                actual: request.len(),
            });
        }
        if reply.len() != usize::from(self.caps.input_bytes) {
            return Err(Error::Short {
                operation: "input report",
                expected: self.caps.input_bytes.into(),
                actual: reply.len(),
            });
        }
        let deadline = Instant::now() + timeout;
        let result =
            transfer(handle, &self.event, Buffer::Write(request), deadline).and_then(|()| {
                loop {
                    transfer(handle, &self.event, Buffer::Read(reply), deadline)?;
                    if matches(reply) {
                        return Ok(());
                    }
                    if Instant::now() >= deadline {
                        return Err(Error::Timeout("Match input report"));
                    }
                }
            });
        if result.is_err() {
            self.handle = None;
        }
        result
    }
}

impl Transport for Native {
    fn exchange(
        &mut self,
        request: &[u8],
        reply: &mut [u8],
        timeout: Duration,
    ) -> Result<(), Error> {
        self.exchange_matching(request, reply, timeout, |_| true)
    }
}

pub fn conflicting_processes() -> Result<Vec<String>, Error> {
    // Snapshot and PROCESSENTRY32W are owned by this function.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(error("CreateToolhelp32Snapshot"));
    }
    let snapshot = Handle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return Err(error("Process32FirstW"));
    }
    let mut conflicts = Vec::new();
    loop {
        let name = String::from_utf16_lossy(
            entry
                .szExeFile
                .split(|&unit| unit == 0)
                .next()
                .unwrap_or(&[]),
        );
        let lower = name.to_ascii_lowercase();
        if [
            "icue.exe",
            "icueservice.exe",
            "icue launcher.exe",
            "signalrgb.exe",
            "signalrgblauncher.exe",
            "openrgb.exe",
            "halljoy.exe",
        ]
        .contains(&lower.as_str())
        {
            conflicts.push(name);
        }
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            break;
        }
    }
    conflicts.sort();
    conflicts.dedup();
    Ok(conflicts)
}

#[cfg(test)]
mod tests {
    use super::interface_from_path;

    #[test]
    fn matches_only_an_interface_component() {
        assert_eq!(
            interface_from_path(r"\\?\HID#VID_1B1C&PID_2B14&MI_01#..."),
            Some(1)
        );
        assert_eq!(interface_from_path("x&MI_010#"), None);
        assert_eq!(interface_from_path("x&MI_"), None);
    }
}

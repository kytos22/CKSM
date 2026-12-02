use crate::{Error, Interface, ScanKey};
use std::{io, mem::size_of, ptr};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND},
    UI::{
        Input::{
            GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUT,
            RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RAWKEYBOARD, RID_INPUT,
            RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME, RIM_TYPEKEYBOARD,
            RegisterRawInputDevices,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, MSG, PM_REMOVE,
            PeekMessageW, RI_KEY_BREAK, RI_KEY_E0, RI_KEY_E1, WM_INPUT,
        },
    },
};

/// Open and poll on the same thread. Each source handle belongs to the selected USB device.
pub struct KeyboardInput {
    window: HWND,
    devices: Vec<HANDLE>,
}

impl KeyboardInput {
    pub fn open(interfaces: &[Interface]) -> Result<Self, Error> {
        let mut count = 0;
        let item_size = size_of::<RAWINPUTDEVICELIST>() as u32;
        // The first call supplies the capacity for the second call.
        if unsafe { GetRawInputDeviceList(ptr::null_mut(), &mut count, item_size) } == u32::MAX {
            return Err(last_error("GetRawInputDeviceList"));
        }
        let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let received = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, item_size) };
        if received == u32::MAX {
            return Err(last_error("GetRawInputDeviceList"));
        }
        let devices = list
            .into_iter()
            .take(received as usize)
            .filter(|device| device.dwType == RIM_TYPEKEYBOARD)
            .filter(|device| {
                name(device.hDevice).is_some_and(|path| {
                    interfaces
                        .iter()
                        .any(|interface| same_collection(&interface.path, &path))
                })
            })
            .map(|device| device.hDevice)
            .collect::<Vec<_>>();
        if devices.is_empty() {
            return Err(Error::InputReport {
                operation: "Find the selected keyboard in Windows Raw Input",
                details: "No matching keyboard collection".into(),
            });
        }
        let class = windows_sys::w!("STATIC");
        // A message-only window has no visible UI and belongs to the polling thread.
        let window = unsafe {
            CreateWindowExW(
                0,
                class,
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if window.is_null() {
            return Err(last_error("CreateWindowExW"));
        }
        if let Err(error) = register(window, RIDEV_INPUTSINK) {
            unsafe { DestroyWindow(window) };
            return Err(error);
        }
        Ok(Self { window, devices })
    }

    pub fn sample(&self) -> Vec<ScanKey> {
        let mut changes = Vec::new();
        let mut message = MSG::default();
        for _ in 0..128 {
            // Only dispatch raw input messages for the thread's own input window.
            if unsafe { PeekMessageW(&mut message, self.window, WM_INPUT, WM_INPUT, PM_REMOVE) }
                == 0
            {
                break;
            }
            if let Some(key) = self.key(message.lParam as _) {
                changes.push(key);
            }
            unsafe { DefWindowProcW(self.window, WM_INPUT, message.wParam, message.lParam) };
        }
        changes
    }

    fn key(&self, input: HANDLE) -> Option<ScanKey> {
        let mut header = RAWINPUTHEADER::default();
        let header_size = size_of::<RAWINPUTHEADER>() as u32;
        let mut size = header_size;
        // Read only the header until the source device is known to match.
        let read = unsafe {
            GetRawInputData(
                input,
                windows_sys::Win32::UI::Input::RID_HEADER,
                (&mut header as *mut RAWINPUTHEADER).cast(),
                &mut size,
                header_size,
            )
        };
        if read != header_size
            || header.dwType != RIM_TYPEKEYBOARD
            || !self.devices.contains(&header.hDevice)
        {
            return None;
        }
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let read = unsafe {
            GetRawInputData(
                input,
                RID_INPUT,
                (&mut raw as *mut RAWINPUT).cast(),
                &mut size,
                header_size,
            )
        };
        if read == u32::MAX || read < header_size + size_of::<RAWKEYBOARD>() as u32 {
            return None;
        }
        // The input header identifies the initialized member of this union.
        let key = unsafe { raw.data.keyboard };
        if !(1..=0x7f).contains(&key.MakeCode) || key.Flags & RI_KEY_E1 as u16 != 0 {
            return None;
        }
        let extended = if key.Flags & RI_KEY_E0 as u16 != 0 {
            0xe000
        } else {
            0
        };
        Some(ScanKey {
            code: extended | key.MakeCode,
            down: key.Flags & RI_KEY_BREAK as u16 == 0,
        })
    }
}

impl Drop for KeyboardInput {
    fn drop(&mut self) {
        let _ = register(ptr::null_mut(), RIDEV_REMOVE);
        unsafe { DestroyWindow(self.window) };
    }
}

fn register(window: HWND, flags: u32) -> Result<(), Error> {
    let keyboard = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: flags,
        hwndTarget: window,
    };
    // The requested collection is valid for the duration of the call.
    if unsafe { RegisterRawInputDevices(&keyboard, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        return Err(last_error("RegisterRawInputDevices"));
    }
    Ok(())
}

fn name(device: HANDLE) -> Option<String> {
    #[repr(align(4))]
    struct Name([u16; 512]);
    let mut buffer = Name([0; 512]);
    let mut length = buffer.0.len() as u32;
    let read = unsafe {
        GetRawInputDeviceInfoW(
            device,
            RIDI_DEVICENAME,
            buffer.0.as_mut_ptr().cast(),
            &mut length,
        )
    };
    let text = buffer.0.get(..usize::try_from(read).ok()?)?;
    Some(
        String::from_utf16_lossy(text)
            .trim_end_matches('\0')
            .to_owned(),
    )
}

fn last_error(operation: &'static str) -> Error {
    Error::Windows {
        operation,
        source: io::Error::last_os_error(),
    }
}

fn same_collection(hid_path: &str, raw_path: &str) -> bool {
    // The paths can end with different interface class suffixes. Their device
    // ID, collection number and instance ID identify the same HID collection.
    hid_path
        .rsplit_once('#')
        .zip(raw_path.rsplit_once('#'))
        .is_some_and(|((hid, _), (raw, _))| hid.eq_ignore_ascii_case(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_device_and_collection_with_different_interface_suffixes() {
        let hid = r"\\?\HID#VID_1B1C&PID_2B14&MI_00&Col01#instance&0&0000#{hid}";
        let raw = r"\\?\hid#vid_1b1c&pid_2b14&mi_00&col01#INSTANCE&0&0000#{kbd}";
        assert!(same_collection(hid, raw));
        assert!(!same_collection(hid, &raw.replace("col01", "col02")));
        assert!(!same_collection(hid, &raw.replace("INSTANCE", "OTHER")));
    }
}

use crate::pnp::interface_devnode;
use std::{
    mem::{offset_of, size_of},
    ptr,
};
use windows::{
    Win32::Devices::{
        DeviceAndDriverInstallation::{
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW,
            CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Parent,
            CR_SUCCESS, MAX_DEVICE_ID_LEN,
        },
        Properties::{DEVPKEY_Device_Address, DEVPROP_TYPE_UINT32, DEVPROPTYPE},
        Usb::{
            DeviceConnected, GUID_DEVINTERFACE_USB_HUB,
            IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, USB_NODE_CONNECTION_INFORMATION_EX,
            USB_PIPE_INFO,
        },
    },
    core::PCWSTR,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::IO::DeviceIoControl,
};

const HEADER_BYTES: usize = offset_of!(USB_NODE_CONNECTION_INFORMATION_EX, PipeList);
const PIPE_BYTES: usize = size_of::<USB_PIPE_INFO>();
const MAX_PIPES: usize = 32;

pub struct UsbConnection {
    pub speed: UsbSpeed,
    pub pipes: Vec<UsbPipe>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UsbSpeed {
    Low,
    Full,
    High,
    Super,
    Other(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsbPipe {
    pub address: u8,
    pub transfer: Transfer,
    pub max_packet_bytes: u16,
    pub interval: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transfer {
    Control,
    Isochronous,
    Bulk,
    Interrupt,
}

impl UsbPipe {
    pub fn advertised_interval_us(self, speed: UsbSpeed) -> Option<u32> {
        match (speed, self.transfer, self.interval) {
            (UsbSpeed::High, Transfer::Isochronous | Transfer::Interrupt, interval @ 1..=16) => {
                Some(125 * (1 << (interval - 1)))
            }
            (UsbSpeed::Full, Transfer::Interrupt, interval @ 1..=255) => {
                Some(1000 * u32::from(interval))
            }
            (UsbSpeed::Full, Transfer::Isochronous, 1) => Some(1000),
            _ => None,
        }
    }
}

/// Read the live USB hub connection for a HID collection already identified by the caller.
pub fn connection(path: &str, vid: u16, pid: u16) -> Option<UsbConnection> {
    let node = interface_devnode(path)?;
    let (parent, port) = physical_usb_port(node, vid, pid)?;
    let hub = open_hub(parent)?;
    let mut buffer = [0; HEADER_BYTES + MAX_PIPES * PIPE_BYTES];
    buffer[..4].copy_from_slice(&port.to_le_bytes());
    let mut returned = 0;
    let length = buffer.len() as u32;
    // This buffered IOCTL reads the connection and active pipe descriptors for this port.
    let request = buffer.as_mut_ptr().cast();
    let ok = unsafe {
        DeviceIoControl(
            hub.0,
            IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX,
            request,
            length,
            request,
            length,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok == 0 || interface_devnode(path)? != node {
        return None;
    }
    decode_connection(buffer.get(..returned as usize)?, vid, pid)
}

fn physical_usb_port(mut node: u32, vid: u16, pid: u16) -> Option<(u32, u32)> {
    let prefix = format!("USB\\VID_{vid:04X}&PID_{pid:04X}\\");
    // The HID collection and a composite USB interface can both precede the physical node.
    for _ in 0..8 {
        let id = device_id(node)?;
        let end = id.iter().position(|&word| word == 0)?;
        let mut parent = 0;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            return None;
        }
        if String::from_utf16(&id[..end])
            .ok()?
            .to_ascii_uppercase()
            .starts_with(&prefix)
        {
            let mut address = 0u32;
            let mut bytes = size_of::<u32>() as u32;
            let mut kind = DEVPROPTYPE::default();
            let result = unsafe {
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_Address,
                    &mut kind,
                    Some((&raw mut address).cast()),
                    &mut bytes,
                    0,
                )
            };
            return (result == CR_SUCCESS
                && kind == DEVPROP_TYPE_UINT32
                && bytes == size_of::<u32>() as u32
                && (1..=127).contains(&address))
            .then_some((parent, address));
        }
        node = parent;
    }
    None
}

fn device_id(node: u32) -> Option<[u16; MAX_DEVICE_ID_LEN as usize]> {
    let mut id = [0; MAX_DEVICE_ID_LEN as usize];
    (unsafe { CM_Get_Device_IDW(node, &mut id, 0) } == CR_SUCCESS && id.contains(&0)).then_some(id)
}

struct Hub(HANDLE);

impl Drop for Hub {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn open_hub(node: u32) -> Option<Hub> {
    let id = device_id(node)?;
    let mut chars = 0;
    let parent = PCWSTR(id.as_ptr());
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    if unsafe {
        CM_Get_Device_Interface_List_SizeW(&mut chars, &GUID_DEVINTERFACE_USB_HUB, parent, flags)
    } != CR_SUCCESS
        || !(3..=4096).contains(&chars)
    {
        return None;
    }
    let mut paths = vec![0; chars as usize];
    if unsafe {
        CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_USB_HUB, parent, &mut paths, flags)
    } != CR_SUCCESS
    {
        return None;
    }
    let end = paths.iter().position(|&word| word == 0)?;
    // Exactly one hub interface is expected for this parent.
    if end == 0 || paths.get(end + 1) != Some(&0) {
        return None;
    }
    let handle = unsafe {
        CreateFileW(
            paths.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    (handle != INVALID_HANDLE_VALUE).then(|| Hub(handle))
}

fn decode_connection(buffer: &[u8], vid: u16, pid: u16) -> Option<UsbConnection> {
    // Layout of USB_NODE_CONNECTION_INFORMATION_EX followed by USB_PIPE_INFO records.
    let header = buffer.get(..HEADER_BYTES)?;
    let identifier = header.get(12..16)?;
    let status = i32::from_le_bytes(header.get(31..35)?.try_into().ok()?);
    if identifier[..2] != vid.to_le_bytes()
        || identifier[2..] != pid.to_le_bytes()
        || status != DeviceConnected.0
        || header[22] == 0
        || header[24] != 0
    {
        return None;
    }
    let speed = match header[23] {
        0 => UsbSpeed::Low,
        1 => UsbSpeed::Full,
        2 => UsbSpeed::High,
        3 => UsbSpeed::Super,
        other => UsbSpeed::Other(other),
    };
    let count = u32::from_le_bytes(header.get(27..31)?.try_into().ok()?) as usize;
    if count > MAX_PIPES {
        return None;
    }
    let pipes = buffer.get(HEADER_BYTES..HEADER_BYTES + PIPE_BYTES * count)?;
    let pipes = pipes
        .as_chunks::<PIPE_BYTES>()
        .0
        .iter()
        .filter(|pipe| pipe[0] >= 7 && pipe[1] == 5)
        .map(|pipe| UsbPipe {
            address: pipe[2],
            transfer: match pipe[3] & 3 {
                0 => Transfer::Control,
                1 => Transfer::Isochronous,
                2 => Transfer::Bulk,
                _ => Transfer::Interrupt,
            },
            max_packet_bytes: u16::from_le_bytes([pipe[4], pipe[5]]) & 0x7ff,
            interval: pipe[6],
        })
        .collect();
    Some(UsbConnection { speed, pipes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_the_active_usb_connection_and_decodes_high_speed_interval() {
        let mut reply = [0; HEADER_BYTES + PIPE_BYTES];
        reply[12..16].copy_from_slice(&[0x1c, 0x1b, 0x14, 0x2b]);
        reply[22] = 1;
        reply[23] = 2;
        reply[27] = 1;
        reply[31] = 1;
        reply[HEADER_BYTES..HEADER_BYTES + 7].copy_from_slice(&[7, 5, 0x81, 3, 64, 0, 3]);
        let connection = decode_connection(&reply, 0x1b1c, 0x2b14).unwrap();
        assert_eq!(connection.speed, UsbSpeed::High);
        assert_eq!(
            connection.pipes,
            vec![UsbPipe {
                address: 0x81,
                transfer: Transfer::Interrupt,
                max_packet_bytes: 64,
                interval: 3
            }]
        );
        assert_eq!(
            connection.pipes[0].advertised_interval_us(connection.speed),
            Some(500)
        );
        let isochronous = UsbPipe {
            address: 0x02,
            transfer: Transfer::Isochronous,
            max_packet_bytes: 196,
            interval: 1,
        };
        assert_eq!(
            isochronous.advertised_interval_us(UsbSpeed::Full),
            Some(1000)
        );
        assert!(decode_connection(&reply[..reply.len() - 1], 0x1b1c, 0x2b14).is_none());
        assert!(decode_connection(&reply, 0x1b1c, 0x2111).is_none());
    }
}

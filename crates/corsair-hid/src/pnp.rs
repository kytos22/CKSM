use std::mem::size_of_val;
use windows::{
    Win32::Devices::{
        DeviceAndDriverInstallation::{
            CM_Get_Device_Interface_PropertyW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
            CR_SUCCESS, MAX_DEVICE_ID_LEN,
        },
        Properties::{DEVPKEY_Device_InstanceId, DEVPROP_TYPE_STRING, DEVPROPTYPE},
    },
    core::PCWSTR,
};

pub(super) fn interface_devnode(interface_path: &str) -> Option<u32> {
    if interface_path.contains('\0') {
        return None;
    }
    let path = interface_path.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut device_id = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut property_type = DEVPROPTYPE::default();
    let mut bytes = size_of_val(&device_id) as u32;
    // Both buffers are live for the call and the interface path is terminated.
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut property_type,
            Some(device_id.as_mut_ptr().cast()),
            &mut bytes,
            0,
        )
    };
    if result != CR_SUCCESS
        || property_type != DEVPROP_TYPE_STRING
        || device_id[0] == 0
        || !device_id.contains(&0)
    {
        return None;
    }
    let mut node = 0;
    let result = unsafe {
        CM_Locate_DevNodeW(
            &mut node,
            PCWSTR(device_id.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    (result == CR_SUCCESS).then_some(node)
}

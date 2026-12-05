use crate::{Interface, pnp::interface_devnode};
use std::{mem::size_of, slice};
use windows::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{CM_Get_DevNode_PropertyW, CR_SUCCESS},
            FunctionDiscovery::{PKEY_Device_ContainerId, PKEY_Device_FriendlyName},
            Properties::{DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID, DEVPROPTYPE},
        },
        Foundation::PROPERTYKEY,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, EDataFlow, Endpoints::IAudioEndpointVolume, Headset, IMMDevice,
            IMMDeviceEnumerator, MMDeviceEnumerator, Microphone, PKEY_AudioEndpoint_FormFactor,
            PKEY_AudioEngine_DeviceFormat, eCapture, eCommunications, eConsole, eMultimedia,
            eRender,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, STGM_READ,
                StructuredStorage::{
                    PROPVARIANT, PropVariantClear, PropVariantToGUID, PropVariantToString,
                    PropVariantToUInt32,
                },
            },
            Variant::{VT_BLOB, VT_UI4},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::GUID,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub capture: bool,
    pub microphone: bool,
    pub format: Option<Format>,
    pub volume_percent: Option<u8>,
    pub level: Option<EndpointLevel>,
    pub muted: Option<bool>,
    pub default_roles: Vec<DefaultRole>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefaultRole {
    System,
    Multimedia,
    Communications,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Format {
    pub channels: u16,
    pub samples_per_second: u32,
    pub bits_per_sample: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EndpointLevel {
    pub scalar_bits: u32,
    pub step: u32,
    pub step_count: u32,
}

impl EndpointLevel {
    pub fn percent(self) -> u8 {
        (f32::from_bits(self.scalar_bits) * 100.0).round() as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndpointEdit {
    Volume {
        expected: EndpointLevel,
        muted: bool,
        percent: u8,
    },
    Mute {
        expected: bool,
        level: EndpointLevel,
        value: bool,
    },
    LevelAndMute {
        expected: EndpointLevel,
        expected_mute: bool,
        percent: u8,
        muted: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EndpointChange {
    pub id: String,
    pub capture: bool,
    pub change: EndpointEdit,
}

/// Read active Windows audio endpoints from the same PnP container as this HID path.
pub fn endpoints(interface: &Interface) -> Option<Vec<Endpoint>> {
    let container = container_id(&interface.path)?;
    // The guard balances both S_OK and S_FALSE on this worker thread.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return None;
    }
    let _apartment = Apartment;
    // All interfaces below are used and dropped in this COM apartment.
    let devices: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let mut matched = Vec::new();
    for flow in [eRender, eCapture] {
        matched.extend(collect(&devices, flow, &container)?);
    }
    Some(matched)
}

/// Apply one Core Audio change on an active endpoint belonging to the target HID container.
pub fn apply_endpoint_edit(
    interface: &Interface,
    id: &str,
    capture: bool,
    change: EndpointEdit,
    verify_device: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    apply_endpoint_edits(
        interface,
        &[EndpointChange {
            id: id.to_owned(),
            capture,
            change,
        }],
        verify_device,
    )
}

/// Check every endpoint before writing. If a later edit fails, earlier verified
/// edits stay applied and the caller can refresh the corresponding drafts.
pub fn apply_endpoint_edits(
    interface: &Interface,
    changes: &[EndpointChange],
    mut verify_device: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let mut unique = std::collections::BTreeSet::new();
    if changes.iter().any(|change| !unique.insert(&change.id)) {
        return Err("The Windows audio batch lists the same endpoint more than once".into());
    }
    let container = container_id(&interface.path)
        .ok_or("Could not identify the Windows audio device container")?;
    // Both successful apartment initialization results require a matching uninitialize.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|error| error.to_string())?;
    let _apartment = Apartment;
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
            .map_err(|error| error.to_string())?;
    let endpoints = changes
        .iter()
        .map(|change| {
            let endpoint = active_endpoint(&enumerator, &change.id, change.capture)?;
            check_endpoint(&endpoint, interface, &container)?;
            Ok(endpoint)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let controls = endpoints
        .iter()
        .zip(changes)
        .map(|(endpoint, change)| {
            let control: IAudioEndpointVolume =
                unsafe { endpoint.Activate(CLSCTX_INPROC_SERVER, None) }
                    .map_err(|error| error.to_string())?;
            Ok((control, change.change))
        })
        .collect::<Result<Vec<_>, String>>()?;
    apply_to_controls(&controls, |index| {
        verify_device()?;
        check_endpoint(&endpoints[index], interface, &container)
    })?;
    for endpoint in &endpoints {
        check_endpoint(endpoint, interface, &container)?;
    }
    Ok(())
}

fn active_endpoint(
    enumerator: &IMMDeviceEnumerator,
    id: &str,
    capture: bool,
) -> Result<IMMDevice, String> {
    let flow = if capture { eCapture } else { eRender };
    let active = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }
        .map_err(|error| error.to_string())?;
    let count = unsafe { active.GetCount() }.map_err(|error| error.to_string())?;
    let mut matched = None;
    for index in 0..count {
        let endpoint = unsafe { active.Item(index) }.map_err(|error| error.to_string())?;
        if endpoint_id(&endpoint).as_deref() != Some(id) {
            continue;
        }
        if matched.is_some() {
            return Err("The Windows audio endpoint ID is ambiguous".into());
        }
        matched = Some(endpoint);
    }
    matched.ok_or_else(|| "The Windows audio endpoint is no longer active".into())
}

fn check_endpoint(
    endpoint: &IMMDevice,
    interface: &Interface,
    container: &GUID,
) -> Result<(), String> {
    let store =
        unsafe { endpoint.OpenPropertyStore(STGM_READ) }.map_err(|error| error.to_string())?;
    if !matches_container(&store, container)
        || container_id(&interface.path).as_ref() != Some(container)
        || unsafe { endpoint.GetState() }.ok() != Some(DEVICE_STATE_ACTIVE)
    {
        return Err("The Windows audio endpoint is no longer active on this device".into());
    }
    Ok(())
}

trait LevelControl {
    fn state(&self) -> Result<(EndpointLevel, bool), String>;
    fn volume(&self, percent: u8) -> Result<(), String>;
    fn mute(&self, muted: bool) -> Result<(), String>;
}

impl LevelControl for IAudioEndpointVolume {
    fn state(&self) -> Result<(EndpointLevel, bool), String> {
        let level = endpoint_level(self).ok_or("Could not read the Windows endpoint volume")?;
        let mute = unsafe { self.GetMute() }.map_err(|error| error.to_string())?;
        Ok((level, mute.as_bool()))
    }

    fn volume(&self, percent: u8) -> Result<(), String> {
        unsafe { self.SetMasterVolumeLevelScalar(f32::from(percent) / 100.0, std::ptr::null()) }
            .map_err(|error| error.to_string())
    }

    fn mute(&self, muted: bool) -> Result<(), String> {
        unsafe { self.SetMute(muted, std::ptr::null()) }.map_err(|error| error.to_string())
    }
}

fn apply_to_control(
    control: &impl LevelControl,
    change: EndpointEdit,
    mut verify_device: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    if let EndpointEdit::LevelAndMute {
        expected,
        expected_mute,
        percent,
        muted,
    } = change
    {
        validate_change(control.state()?, change)?;
        let volume = EndpointEdit::Volume {
            expected,
            muted: expected_mute || muted,
            percent,
        };
        if muted {
            apply_property(
                control,
                EndpointEdit::Mute {
                    expected: expected_mute,
                    level: expected,
                    value: true,
                },
                &mut verify_device,
            )?;
            apply_property(control, volume, &mut verify_device)?;
        } else {
            let (level, _) = apply_property(control, volume, &mut verify_device)?;
            apply_property(
                control,
                EndpointEdit::Mute {
                    expected: expected_mute,
                    level,
                    value: false,
                },
                &mut verify_device,
            )?;
        }
        return validate_applied_edit(control.state()?, change);
    }
    apply_property(control, change, verify_device).map(|_| ())
}

fn apply_property(
    control: &impl LevelControl,
    change: EndpointEdit,
    verify_device: impl FnOnce() -> Result<(), String>,
) -> Result<(EndpointLevel, bool), String> {
    verify_device()?;
    let (level, muted) = control.state()?;
    validate_change((level, muted), change)?;
    match change {
        EndpointEdit::Volume { percent, .. } => {
            if level.percent() == percent {
                return Ok((level, muted));
            }
            control.volume(percent)?;
        }
        EndpointEdit::Mute { value, .. } => {
            if muted == value {
                return Ok((level, muted));
            }
            control.mute(value)?;
        }
        EndpointEdit::LevelAndMute { .. } => {
            unreachable!("combined changes are split before writing")
        }
    }
    let confirmed = control.state()?;
    validate_applied_edit(confirmed, change)?;
    Ok(confirmed)
}

fn validate_applied_edit(current: (EndpointLevel, bool), edit: EndpointEdit) -> Result<(), String> {
    let verified = match edit {
        EndpointEdit::Volume {
            expected,
            muted,
            percent,
        }
        | EndpointEdit::LevelAndMute {
            expected,
            muted,
            percent,
            ..
        } => {
            let (level, current_mute) = current;
            if level.percent() != percent {
                return Err(format!(
                    "Windows returned {}% for the requested endpoint volume of {percent}%. Refresh the endpoint settings.",
                    level.percent()
                ));
            }
            level.step_count == expected.step_count && current_mute == muted
        }
        EndpointEdit::Mute { level, value, .. } => current == (level, value),
    };
    if !verified {
        return Err("Windows audio endpoint returned different settings after the edit".into());
    }
    Ok(())
}

fn validate_change(current: (EndpointLevel, bool), edit: EndpointEdit) -> Result<(), String> {
    let expected = match edit {
        EndpointEdit::Volume {
            expected,
            muted,
            percent,
        }
        | EndpointEdit::LevelAndMute {
            expected,
            expected_mute: muted,
            percent,
            ..
        } => {
            if percent > 100 {
                return Err(
                    "Windows audio endpoint volume must be between 0 and 100 percent".into(),
                );
            }
            (expected, muted)
        }
        EndpointEdit::Mute {
            expected, level, ..
        } => (level, expected),
    };
    if current != expected {
        return Err("Windows audio endpoint settings changed. Refresh and retry.".into());
    }
    Ok(())
}

fn apply_to_controls(
    controls: &[(impl LevelControl, EndpointEdit)],
    mut verify_device: impl FnMut(usize) -> Result<(), String>,
) -> Result<(), String> {
    for (control, change) in controls {
        validate_change(control.state()?, *change)?;
    }
    for (index, (control, change)) in controls.iter().enumerate() {
        if let Err(error) = apply_to_control(control, *change, || verify_device(index)) {
            return Err(if controls.len() == 1 {
                error
            } else {
                format!(
                    "Verified {index} of {} Windows audio edits. {error}",
                    controls.len()
                )
            });
        }
    }
    if controls.len() > 1 {
        for (control, change) in controls {
            control
                .state()
                .and_then(|current| validate_applied_edit(current, *change))
                .map_err(|error| {
                    format!("Could not verify the Windows audio group after writing. {error}")
                })?;
        }
    }
    Ok(())
}

fn container_id(interface_path: &str) -> Option<GUID> {
    let node = interface_devnode(interface_path)?;
    let mut property_type = DEVPROPTYPE::default();
    let mut container = GUID::zeroed();
    let mut bytes = size_of::<GUID>() as u32;
    // Windows writes a DEVPROP_TYPE_GUID into this aligned GUID-sized buffer.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut property_type,
            Some((&mut container as *mut GUID).cast()),
            &mut bytes,
            0,
        )
    };
    (result == CR_SUCCESS
        && property_type == DEVPROP_TYPE_GUID
        && bytes as usize == size_of::<GUID>()
        && container != GUID::zeroed())
    .then_some(container)
}

fn collect(
    devices: &IMMDeviceEnumerator,
    flow: EDataFlow,
    container: &GUID,
) -> Option<Vec<Endpoint>> {
    let defaults: Vec<_> = [
        (DefaultRole::System, eConsole),
        (DefaultRole::Multimedia, eMultimedia),
        (DefaultRole::Communications, eCommunications),
    ]
    .into_iter()
    .filter_map(|(role, kind)| {
        let endpoint = unsafe { devices.GetDefaultAudioEndpoint(flow, kind) }.ok()?;
        Some((role, endpoint_id(&endpoint)?))
    })
    .collect();
    // The enumerator lives in the current thread's initialized apartment.
    let devices = unsafe { devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }.ok()?;
    let count = unsafe { devices.GetCount() }.ok()?;
    Some(
        (0..count)
            .filter_map(|index| {
                let device = unsafe { devices.Item(index) }.ok()?;
                let mut endpoint = read_endpoint(&device, flow == eCapture, container)?;
                endpoint.default_roles = defaults
                    .iter()
                    .filter(|(_, default_id)| default_id == &endpoint.id)
                    .map(|(role, _)| *role)
                    .collect();
                Some(endpoint)
            })
            .collect(),
    )
}

fn endpoint_id(device: &IMMDevice) -> Option<String> {
    // GetId returns a NUL-terminated string owned by the caller.
    let id = unsafe { device.GetId() }.ok()?;
    if id.is_null() {
        return None;
    }
    let text = unsafe { id.to_string() };
    unsafe { CoTaskMemFree(Some(id.0.cast())) };
    text.ok()
}

fn read_endpoint(device: &IMMDevice, capture: bool, container: &GUID) -> Option<Endpoint> {
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    if !matches_container(&store, container) {
        return None;
    }
    let id = endpoint_id(device)?;

    let property = Property::read(&store, &PKEY_Device_FriendlyName)?;
    let mut name = [0; 256];
    unsafe { PropVariantToString(&property.0, &mut name) }.ok()?;
    let end = name.iter().position(|&word| word == 0)?;
    let name = String::from_utf16_lossy(&name[..end]);
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return None;
    }

    let format = Property::read(&store, &PKEY_AudioEngine_DeviceFormat)
        .and_then(|property| property.audio_format());
    let microphone = capture
        && Property::read(&store, &PKEY_AudioEndpoint_FormFactor)
            .and_then(|property| property.uint())
            .is_some_and(|form| form == Microphone.0 as u32 || form == Headset.0 as u32);
    let volume: Option<IAudioEndpointVolume> =
        unsafe { device.Activate(CLSCTX_INPROC_SERVER, None) }.ok();
    let scalar = volume.as_ref().and_then(endpoint_scalar);
    let volume_percent = scalar.map(|value| (value * 100.0).round() as u8);
    let level = volume
        .as_ref()
        .and_then(|volume| level_with_scalar(volume, scalar?));
    let muted = volume
        .as_ref()
        .and_then(|volume| unsafe { volume.GetMute() }.ok())
        .map(|value| value.as_bool());
    Some(Endpoint {
        id,
        name,
        capture,
        microphone,
        format,
        volume_percent,
        level,
        muted,
        default_roles: Vec::new(),
    })
}

fn matches_container(store: &IPropertyStore, container: &GUID) -> bool {
    Property::read(store, &PKEY_Device_ContainerId)
        .and_then(|id| unsafe { PropVariantToGUID(&id.0) }.ok())
        .as_ref()
        == Some(container)
}

fn endpoint_scalar(volume: &IAudioEndpointVolume) -> Option<f32> {
    unsafe { volume.GetMasterVolumeLevelScalar() }
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
}

fn endpoint_level(volume: &IAudioEndpointVolume) -> Option<EndpointLevel> {
    level_with_scalar(volume, endpoint_scalar(volume)?)
}

fn level_with_scalar(volume: &IAudioEndpointVolume, scalar: f32) -> Option<EndpointLevel> {
    let (mut step, mut step_count) = (0, 0);
    unsafe { volume.GetVolumeStepInfo(&mut step, &mut step_count) }.ok()?;
    (step < step_count).then_some(EndpointLevel {
        scalar_bits: scalar.to_bits(),
        step,
        step_count,
    })
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // This thread owns the matching successful CoInitializeEx call.
        unsafe { CoUninitialize() };
    }
}

struct Property(PROPVARIANT);

impl Property {
    fn read(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<Self> {
        // The property store returns an initialized PROPVARIANT to the caller.
        unsafe { store.GetValue(key) }.ok().map(Self)
    }

    fn uint(&self) -> Option<u32> {
        // The property store initializes the variant and this checks its tag.
        let value = unsafe { &*self.0.Anonymous.Anonymous };
        if value.vt != VT_UI4 {
            return None;
        }
        unsafe { PropVariantToUInt32(&self.0) }.ok()
    }

    fn audio_format(&self) -> Option<Format> {
        // A property-store result has a valid discriminant. BLOB is read only
        // for its matching tag, and its memory stays owned by this variant.
        let value = unsafe { &*self.0.Anonymous.Anonymous };
        if value.vt != VT_BLOB {
            return None;
        }
        let blob = unsafe { value.Anonymous.blob };
        if blob.cbSize < 16 || blob.pBlobData.is_null() {
            return None;
        }
        let header = unsafe { slice::from_raw_parts(blob.pBlobData, blob.cbSize.min(40) as usize) };
        let tag = u16::from_le_bytes([header[0], header[1]]);
        let channels = u16::from_le_bytes([header[2], header[3]]);
        let samples_per_second = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let container_bits = u16::from_le_bytes([header[14], header[15]]);
        let mut bits_per_sample = container_bits;
        // WAVEFORMATEXTENSIBLE can carry a smaller sample in a wider container.
        if tag == 0xfffe && header.len() == 40 {
            let valid_bits = u16::from_le_bytes([header[18], header[19]]);
            if (1..=container_bits).contains(&valid_bits) {
                bits_per_sample = valid_bits;
            }
        }
        (channels != 0 && samples_per_second != 0 && bits_per_sample != 0).then_some(Format {
            channels,
            samples_per_second,
            bits_per_sample,
        })
    }
}

impl Drop for Property {
    fn drop(&mut self) {
        // Property takes exclusive ownership of the initialized result.
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn level(percent: u8, step: u32) -> EndpointLevel {
        EndpointLevel {
            scalar_bits: (f32::from(percent) / 100.0).to_bits(),
            step,
            step_count: 21,
        }
    }

    struct Mock {
        state: Cell<(EndpointLevel, bool)>,
        volume_write: Cell<Option<u8>>,
        mute_write: Cell<Option<bool>>,
        after: (EndpointLevel, bool),
    }

    impl Mock {
        fn new(after: (EndpointLevel, bool)) -> Self {
            Self {
                state: Cell::new((level(40, 8), false)),
                volume_write: Cell::new(None),
                mute_write: Cell::new(None),
                after,
            }
        }
    }

    impl LevelControl for Mock {
        fn state(&self) -> Result<(EndpointLevel, bool), String> {
            Ok(self.state.get())
        }

        fn volume(&self, percent: u8) -> Result<(), String> {
            assert!(self.volume_write.replace(Some(percent)).is_none());
            self.state.set(self.after);
            Ok(())
        }

        fn mute(&self, muted: bool) -> Result<(), String> {
            assert!(self.mute_write.replace(Some(muted)).is_none());
            self.state.set(self.after);
            Ok(())
        }
    }

    #[test]
    fn applies_one_volume_change_and_reports_hardware_quantization() {
        let change = EndpointEdit::Volume {
            expected: level(40, 8),
            muted: false,
            percent: 45,
        };
        for (after, result) in [
            ((level(45, 9), false), Ok(())),
            ((level(45, 9), true), Err("different settings")),
            ((level(50, 10), false), Err("Windows returned 50%")),
        ] {
            let control = Mock::new(after);
            let observed = apply_to_control(&control, change, || Ok(()));
            match result {
                Ok(()) => observed.unwrap(),
                Err(expected) => assert!(observed.unwrap_err().contains(expected)),
            }
            assert_eq!(control.volume_write.get(), Some(45));
            assert!(control.mute_write.get().is_none());
        }
    }

    #[test]
    fn mute_write_preserves_raw_volume_and_step() {
        let change = EndpointEdit::Mute {
            expected: false,
            level: level(40, 8),
            value: true,
        };
        for (after, succeeds) in [
            ((level(40, 8), true), true),
            ((level(41, 8), true), false),
            ((level(40, 9), true), false),
            ((level(40, 8), false), false),
        ] {
            let control = Mock::new(after);
            assert_eq!(
                apply_to_control(&control, change, || Ok(())).is_ok(),
                succeeds
            );
            assert_eq!(control.mute_write.get(), Some(true));
            assert!(control.volume_write.get().is_none());
        }
    }

    #[test]
    fn combined_change_sets_the_volume_while_muted() {
        use std::cell::RefCell;

        struct Control {
            state: Cell<(EndpointLevel, bool)>,
            writes: RefCell<Vec<&'static str>>,
            reject_volume: bool,
        }
        impl LevelControl for Control {
            fn state(&self) -> Result<(EndpointLevel, bool), String> {
                Ok(self.state.get())
            }
            fn volume(&self, percent: u8) -> Result<(), String> {
                assert!(self.state.get().1);
                self.writes.borrow_mut().push("volume");
                if self.reject_volume {
                    return Err("test volume failure".into());
                }
                self.state.set((level(percent, 14), true));
                Ok(())
            }
            fn mute(&self, muted: bool) -> Result<(), String> {
                self.writes.borrow_mut().push("mute");
                self.state.set((self.state.get().0, muted));
                Ok(())
            }
        }
        for (start_muted, reject_volume, order) in [
            (false, false, &["mute", "volume"][..]),
            (true, false, &["volume", "mute"][..]),
            (true, true, &["volume"][..]),
        ] {
            let expected = level(40, 8);
            let control = Control {
                state: Cell::new((expected, start_muted)),
                writes: RefCell::default(),
                reject_volume,
            };
            let checks = Cell::new(0);
            let result = apply_to_control(
                &control,
                EndpointEdit::LevelAndMute {
                    expected,
                    expected_mute: start_muted,
                    percent: 70,
                    muted: !start_muted,
                },
                || {
                    checks.set(checks.get() + 1);
                    Ok(())
                },
            );
            assert_eq!(control.writes.borrow().as_slice(), order);
            assert_eq!(checks.get(), order.len());
            assert_eq!(result.is_err(), reject_volume);
            assert_eq!(control.state.get().1, reject_volume || !start_muted);
        }
    }

    #[test]
    fn stale_value_invalid_percent_and_mismatched_device_make_no_write() {
        for (current, muted, percent, verified) in [
            (level(41, 8), false, 50, true),
            (level(40, 8), true, 50, true),
            (level(40, 8), false, 101, true),
            (level(40, 8), false, 50, false),
        ] {
            let control = Mock::new((level(50, 10), false));
            control.state.set((current, muted));
            let change = EndpointEdit::Volume {
                expected: level(40, 8),
                muted: false,
                percent,
            };
            let check_device = || verified.then_some(()).ok_or("Serial changed".into());
            assert!(apply_to_control(&control, change, check_device).is_err());
            assert!(control.volume_write.get().is_none());
            assert!(control.mute_write.get().is_none());
        }
    }

    fn playback_group() -> [(Mock, EndpointEdit); 2] {
        let game = Mock::new((level(65, 13), false));
        let voice = Mock::new((level(30, 6), true));
        voice.state.set((level(55, 11), true));
        [
            (
                game,
                EndpointEdit::Volume {
                    expected: level(40, 8),
                    muted: false,
                    percent: 65,
                },
            ),
            (
                voice,
                EndpointEdit::Volume {
                    expected: level(55, 11),
                    muted: true,
                    percent: 30,
                },
            ),
        ]
    }

    #[test]
    fn playback_group_checks_both_channels_before_writing() {
        let group = playback_group();
        group[1].0.state.set((level(60, 12), true));
        let error =
            apply_to_controls(&group, |_| panic!("group preflight should fail")).unwrap_err();
        assert!(error.contains("settings changed"));
        assert!(
            group
                .iter()
                .all(|(control, _)| control.volume_write.get().is_none())
        );
    }

    #[test]
    fn playback_group_applies_levels_and_preserves_each_mute() {
        let group = playback_group();
        apply_to_controls(&group, |_| Ok(())).unwrap();
        assert_eq!(group[0].0.state.get(), (level(65, 13), false));
        assert_eq!(group[1].0.state.get(), (level(30, 6), true));
        assert!(
            group
                .iter()
                .all(|(control, _)| control.mute_write.get().is_none())
        );
    }

    #[test]
    fn playback_group_reports_partial_completion_and_rechecks_prior_channels() {
        let group = playback_group();
        let error = apply_to_controls(&group, |index| {
            (index == 0)
                .then_some(())
                .ok_or("Device disconnected".into())
        })
        .unwrap_err();
        assert!(error.contains("Verified 1 of 2 Windows audio edits"));
        assert_eq!(group[0].0.volume_write.get(), Some(65));
        assert_eq!(group[1].0.volume_write.get(), None);

        let group = playback_group();
        let error = apply_to_controls(&group, |index| {
            if index == 1 {
                group[0].0.state.set((level(70, 14), false));
            }
            Ok(())
        })
        .unwrap_err();
        assert!(error.contains("Could not verify the Windows audio group after writing"));
        assert!(error.contains("Windows returned 70%"));
    }
}

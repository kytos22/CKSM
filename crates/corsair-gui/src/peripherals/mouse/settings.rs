use super::{
    ANGLE_SNAPPING, BUNNY_HOPPING, DpiRange, EXTENDED_DPI, EXTENDED_REPORT_RATE, GET_PROFILE_MODE,
    HOST_MODE, Mouse, MouseDeviceModes, MouseIdentity, ONBOARD_MODE, ONBOARD_PROFILES, Payload,
    RECEIVER, SET_PROFILE_MODE, device_modes, onboard, sensitivity,
};
use corsair_hid::{Interface, UsbSerial};

pub(super) const REPORT_RATES_HZ: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MouseSettings {
    pub onboard: bool,
    pub wireless: bool,
    pub sensor: Option<MouseSensor>,
    pub report_rate: Option<MouseReportRate>,
    pub device_modes: Option<MouseDeviceModes>,
    pub angle_snapping: Option<bool>,
    /// Raw 10 ms units. Zero is off and 255 has no confirmed interpretation.
    pub bunny_hopping: Option<u8>,
    /// Zero-based active DPI level in the currently loaded onboard profile.
    pub active_dpi_stage: Option<u8>,
    pub onboard_profile: Option<Box<onboard::MouseOnboardSettings>>,
    pub profile_recovery: Option<Box<onboard::MouseProfileRecoverySnapshot>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseSensor {
    pub value: MouseSensorValue,
    pub x_ranges: Vec<MouseDpiRange>,
    pub y_ranges: Option<Vec<MouseDpiRange>>,
    pub lift_off_levels: Vec<MouseLiftOff>,
}

impl MouseSensor {
    pub fn accepts(&self, value: MouseSensorValue) -> bool {
        let valid_y = match (&self.y_ranges, value.y) {
            (None, None) => true,
            (Some(ranges), Some(y)) => ranges.iter().any(|range| range.contains(y)),
            _ => false,
        };
        self.x_ranges.iter().any(|range| range.contains(value.x))
            && valid_y
            && value
                .lift_off
                .map_or(self.lift_off_levels.is_empty(), |level| {
                    self.lift_off_levels.contains(&level)
                })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MouseSensorValue {
    pub x: u16,
    pub y: Option<u16>,
    pub lift_off: Option<MouseLiftOff>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MouseDpiRange {
    pub min: u16,
    pub max: u16,
    pub step: u16,
}

impl MouseDpiRange {
    pub fn contains(&self, value: u16) -> bool {
        self.step != 0
            && (self.min..=self.max).contains(&value)
            && (value - self.min).is_multiple_of(self.step)
    }
}

impl From<DpiRange> for MouseDpiRange {
    fn from(range: DpiRange) -> Self {
        match range {
            DpiRange::Point(value) => Self {
                min: value,
                max: value,
                step: 1,
            },
            DpiRange::Stepped { start, step, end } => Self {
                min: start,
                max: end,
                step,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MouseLiftOff {
    Low = 1,
    Medium = 2,
    High = 3,
}

impl MouseLiftOff {
    pub(super) fn decode(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Low),
            2 => Some(Self::Medium),
            3 => Some(Self::High),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseReportRate {
    pub hz: u16,
    pub supported_hz: Vec<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MouseEdit {
    Software(MouseSoftwareChange),
    Sensor {
        expected: MouseSensorValue,
        target: MouseSensorValue,
        wireless: bool,
    },
    ReportRate {
        expected: u16,
        target: u16,
        wireless: bool,
    },
    DeviceModes {
        expected: MouseDeviceModes,
        target: MouseDeviceModes,
    },
    AngleSnapping {
        expected: bool,
        target: bool,
        wireless: bool,
    },
    BunnyHopping {
        expected: u8,
        target: u8,
        wireless: bool,
    },
    ProfileMode {
        expected_onboard: bool,
        onboard: bool,
    },
    DpiStage {
        expected: Box<onboard::MouseOnboardSettings>,
        expected_stage: u8,
        target_stage: u8,
    },
    Onboard {
        expected: Box<onboard::MouseOnboardSettings>,
        target: onboard::MouseOnboardValues,
    },
    RestoreBackup {
        expected: Box<onboard::MouseProfileRecoverySnapshot>,
        backup: Box<onboard::MouseProfileBackup>,
    },
    SetProfileEnabled {
        expected_active: u16,
        expected: Box<onboard::MouseProfileRecoverySnapshot>,
        enabled: bool,
    },
}

impl MouseEdit {
    fn check_connection(&self, wireless: bool) -> Result<(), String> {
        let expected = match self {
            Self::Software(changes) => changes.wireless,
            Self::Sensor { wireless, .. }
            | Self::ReportRate { wireless, .. }
            | Self::AngleSnapping { wireless, .. }
            | Self::BunnyHopping { wireless, .. } => *wireless,
            _ => return Ok(()),
        };
        (expected == wireless)
            .then_some(())
            .ok_or_else(|| "The Logitech mouse connection changed before saving".into())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MouseSoftwareChange {
    pub wireless: bool,
    pub sensor: Option<(MouseSensorValue, MouseSensorValue)>,
    pub rate: Option<(u16, u16)>,
    pub angle_snapping: Option<(bool, bool)>,
    pub bunny_hopping: Option<(u8, u8)>,
}

impl MouseSoftwareChange {
    fn edits(self) -> impl Iterator<Item = MouseEdit> {
        let wireless = self.wireless;
        [
            self.sensor.map(|(expected, target)| MouseEdit::Sensor {
                expected,
                target,
                wireless,
            }),
            self.angle_snapping
                .map(|(expected, target)| MouseEdit::AngleSnapping {
                    expected,
                    target,
                    wireless,
                }),
            self.bunny_hopping
                .map(|(expected, target)| MouseEdit::BunnyHopping {
                    expected,
                    target,
                    wireless,
                }),
            self.rate.map(|(expected, target)| MouseEdit::ReportRate {
                expected,
                target,
                wireless,
            }),
        ]
        .into_iter()
        .flatten()
    }

    pub(crate) fn validate(self, settings: &MouseSettings) -> Result<(), String> {
        if settings.onboard || settings.wireless != self.wireless {
            return Err("The Logitech mouse mode or connection changed before saving".into());
        }
        if let Some((expected, target)) = self.sensor {
            let sensor = settings
                .sensor
                .as_ref()
                .ok_or("The mouse did not report its sensor settings")?;
            sensor_command(sensor, expected, target)?;
        }
        if let Some((expected, target)) = self.rate {
            let rate = settings
                .report_rate
                .as_ref()
                .ok_or("The mouse did not report its current report rate")?;
            rate_command(rate, expected, target)?;
        }
        if self
            .angle_snapping
            .is_some_and(|(expected, _)| settings.angle_snapping != Some(expected))
        {
            return Err("The Logitech angle snapping setting changed before saving".into());
        }
        if self.bunny_hopping.is_some_and(|(expected, target)| {
            settings.bunny_hopping != Some(expected) || target == u8::MAX
        }) {
            return Err("The Logitech Bunny Hopping setting changed or is unsupported".into());
        }
        Ok(())
    }
}

pub(in super::super) fn read_editable(
    interface: &Interface,
    serial: &UsbSerial,
    expected: &MouseIdentity,
    target: Option<u16>,
    include_macros: bool,
) -> Result<MouseSettings, String> {
    let (mut mouse, unit) = Mouse::open_registered(interface, serial, expected)?;
    let mode = require_feature(&mut mouse, ONBOARD_PROFILES)?;
    let onboard = mouse_onboard(&mut mouse, mode)?;
    let wireless = mouse.pid == RECEIVER;
    let profile_recovery = if onboard {
        onboard::read_recovery(&mut mouse, mode, &unit, target)?.map(Box::new)
    } else {
        None
    };
    if profile_recovery
        .as_ref()
        .is_some_and(|profile| profile.values.is_none())
    {
        // A broken profile can also prevent live setting reads. Keep the
        // verified recovery target usable independently of those settings.
        verify_registered(&mut mouse, serial, &unit)?;
        return Ok(MouseSettings {
            onboard,
            wireless,
            profile_recovery,
            ..Default::default()
        });
    }
    let sensor = mouse
        .feature(EXTENDED_DPI)?
        .map(|index| read_sensor(&mut mouse, index))
        .transpose()?;
    let report_rate = mouse
        .feature(EXTENDED_REPORT_RATE)?
        .map(|index| read_rate(&mut mouse, index, wireless))
        .transpose()?;
    let device_modes = device_modes::read(&mut mouse).ok().flatten();
    let (angle_snapping, bunny_hopping) = if onboard {
        (None, None)
    } else {
        (
            ANGLE_SETTING.read(&mut mouse).map(|value| value == 1),
            BUNNY_SETTING.read(&mut mouse),
        )
    };
    let onboard_profile = if let Some(recovery) = &profile_recovery {
        let mut profile = onboard::read(&mut mouse, mode, recovery, sensor.as_ref())?;
        if include_macros && let Some(profile) = &mut profile {
            profile.read_macros(&mut mouse, mode);
        }
        profile.map(Box::new)
    } else {
        None
    };
    let active_dpi_stage = onboard_profile
        .as_ref()
        .filter(|profile| {
            profile_recovery
                .as_ref()
                .is_some_and(|read| read.active_sector() == profile.sector)
        })
        .and_then(|profile| {
            onboard::read_active_dpi_stage(&mut mouse, mode, profile)
                .ok()
                .flatten()
        });
    if mouse_onboard(&mut mouse, mode)? != onboard {
        return Err("The Logitech mouse mode changed while reading its settings".into());
    }
    verify_registered(&mut mouse, serial, &unit)?;
    Ok(MouseSettings {
        onboard,
        wireless,
        sensor,
        report_rate,
        device_modes,
        angle_snapping,
        bunny_hopping,
        active_dpi_stage,
        onboard_profile,
        profile_recovery,
    })
}

pub(in super::super) fn apply_edit(
    interface: &Interface,
    serial: &UsbSerial,
    expected: &MouseIdentity,
    edit: MouseEdit,
) -> Result<(), String> {
    let (mut mouse, unit) = Mouse::open_registered(interface, serial, expected)?;
    edit.check_connection(mouse.pid == RECEIVER)?;
    let mode = require_feature(&mut mouse, ONBOARD_PROFILES)?;
    if let MouseEdit::Software(changes) = edit {
        require_host(&mut mouse, mode)?;
        let mut current = MouseSettings {
            wireless: mouse.pid == RECEIVER,
            ..Default::default()
        };
        if changes.sensor.is_some() {
            let index = require_feature(&mut mouse, EXTENDED_DPI)?;
            current.sensor = Some(read_sensor(&mut mouse, index)?);
        }
        if changes.rate.is_some() {
            let index = require_feature(&mut mouse, EXTENDED_REPORT_RATE)?;
            current.report_rate = Some(read_rate(&mut mouse, index, current.wireless)?);
        }
        if changes.angle_snapping.is_some() {
            current.angle_snapping = ANGLE_SETTING.read(&mut mouse).map(|value| value == 1);
        }
        if changes.bunny_hopping.is_some() {
            current.bunny_hopping = BUNNY_SETTING.read(&mut mouse);
        }
        changes.validate(&current)?;
        for edit in changes.edits() {
            apply_to_registered(&mut mouse, mode, serial, &unit, edit)?;
        }
        return Ok(());
    }
    apply_to_registered(&mut mouse, mode, serial, &unit, edit)
}

fn apply_to_registered(
    mouse: &mut Mouse,
    mode: u8,
    serial: &UsbSerial,
    unit: &str,
    edit: MouseEdit,
) -> Result<(), String> {
    match edit {
        MouseEdit::Software(_) => unreachable!("software batches are expanded before dispatch"),
        MouseEdit::ProfileMode {
            expected_onboard,
            onboard,
        } => {
            verify_registered(mouse, serial, unit)?;
            set_profile_mode(expected_onboard, onboard, |function, params| {
                mouse.request(mode, function, params)
            })?;
            return verify_registered(mouse, serial, unit);
        }
        MouseEdit::DeviceModes { expected, target } => {
            let index = device_modes::feature_index(mouse)?
                .ok_or("The Logitech mouse does not report editable switch or surface modes")?;
            verify_registered(mouse, serial, unit)?;
            device_modes::apply(expected, target, |function, params| {
                mouse.request(index, function, params)
            })?;
            return verify_registered(mouse, serial, unit);
        }
        MouseEdit::AngleSnapping {
            expected, target, ..
        } => {
            ANGLE_SETTING.apply(
                mouse,
                mode,
                serial,
                unit,
                u8::from(expected),
                u8::from(target),
            )?;
        }
        MouseEdit::BunnyHopping {
            expected, target, ..
        } => {
            BUNNY_SETTING.apply(mouse, mode, serial, unit, expected, target)?;
        }
        MouseEdit::DpiStage {
            expected,
            expected_stage,
            target_stage,
        } => {
            return onboard::select_dpi_stage(
                mouse,
                mode,
                serial,
                unit,
                &expected,
                expected_stage,
                target_stage,
            );
        }
        MouseEdit::Onboard { expected, target } => {
            return onboard::save(mouse, mode, serial, unit, &expected, target);
        }
        MouseEdit::RestoreBackup { expected, backup } => {
            return onboard::restore(mouse, mode, serial, unit, &expected, &backup);
        }
        MouseEdit::SetProfileEnabled {
            expected_active,
            expected,
            enabled,
        } => {
            return onboard::set_profile_enabled(
                mouse,
                mode,
                serial,
                unit,
                expected_active,
                &expected,
                enabled,
            );
        }
        MouseEdit::Sensor {
            expected, target, ..
        } => {
            require_host(mouse, mode)?;
            let index = require_feature(mouse, EXTENDED_DPI)?;
            let sensor = read_sensor(mouse, index)?;
            let command = sensor_command(&sensor, expected, target)?;
            verify_registered(mouse, serial, unit)?;
            require_host(mouse, mode)?;
            if sensor_value(&mouse.request(index, 5, &[0])?, &sensor)? != expected {
                return Err("The Logitech sensor settings changed before saving".into());
            }
            if let Some(command) = command {
                // OpenLogi 0x2202: set all supported sensor parameters with function 6.
                let result = mouse.request(index, 6, &command);
                let verified = sensor_value(&mouse.request(index, 5, &[0])?, &sensor)?;
                if verified != target {
                    result?;
                    return Err(
                        "The Logitech mouse did not confirm the requested sensor settings".into(),
                    );
                }
            }
        }
        MouseEdit::ReportRate {
            expected,
            target,
            wireless,
        } => {
            require_host(mouse, mode)?;
            let index = require_feature(mouse, EXTENDED_REPORT_RATE)?;
            let rate = read_rate(mouse, index, wireless)?;
            let command = rate_command(&rate, expected, target)?;
            verify_registered(mouse, serial, unit)?;
            require_host(mouse, mode)?;
            if current_rate(mouse, index, wireless)? != expected {
                return Err("The Logitech report rate changed before saving".into());
            }
            if let Some(command) = command {
                // OpenLogi 0x8061: function 3 sets the rate for the active connection.
                let result = mouse.request(index, 3, &[command]);
                if current_rate(mouse, index, wireless)? != target {
                    result?;
                    return Err(
                        "The Logitech mouse did not confirm the requested report rate".into(),
                    );
                }
            }
        }
    }
    require_host(mouse, mode)?;
    verify_registered(mouse, serial, unit)
}

struct LiveByteSetting {
    feature: u16,
    getter: u8,
    setter: u8,
    read_max: u8,
    write_max: u8,
    name: &'static str,
}

const ANGLE_SETTING: LiveByteSetting = LiveByteSetting {
    feature: ANGLE_SNAPPING,
    getter: 0,
    setter: 1,
    read_max: 1,
    write_max: 1,
    name: "angle snapping",
};

const BUNNY_SETTING: LiveByteSetting = LiveByteSetting {
    feature: BUNNY_HOPPING,
    getter: 1,
    setter: 2,
    read_max: u8::MAX,
    write_max: 254,
    name: "Bunny Hopping",
};

impl LiveByteSetting {
    fn decode(&self, reply: Payload) -> Result<u8, String> {
        let value = reply[0];
        if value > self.read_max {
            return Err(format!(
                "The Logitech mouse reported an unsupported {} value",
                self.name
            ));
        }
        Ok(value)
    }

    fn read(&self, mouse: &mut Mouse) -> Option<u8> {
        let index = mouse.public_feature(self.feature).ok()??;
        self.decode(mouse.request(index, self.getter, &[]).ok()?)
            .ok()
    }

    fn apply(
        &self,
        mouse: &mut Mouse,
        mode: u8,
        serial: &UsbSerial,
        unit: &str,
        expected: u8,
        target: u8,
    ) -> Result<(), String> {
        require_host(mouse, mode)?;
        let index = mouse.public_feature(self.feature)?;
        verify_registered(mouse, serial, unit)?;
        require_host(mouse, mode)?;
        self.write_verified(index, expected, target, |index, function, args| {
            mouse.request(index, function, args)
        })
    }

    fn write_verified(
        &self,
        index: Option<u8>,
        expected: u8,
        target: u8,
        mut request: impl FnMut(u8, u8, &[u8]) -> Result<Payload, String>,
    ) -> Result<(), String> {
        if target > self.write_max {
            return Err(format!("The proposed {} value is unsupported", self.name));
        }
        let index = index.ok_or_else(|| {
            format!(
                "The Logitech mouse does not report a public {} feature",
                self.name
            )
        })?;
        let current = self.decode(request(index, self.getter, &[])?)?;
        if current != expected {
            return Err(format!(
                "The Logitech {} setting changed before saving",
                self.name
            ));
        }
        if expected == target {
            return Ok(());
        }
        let ack = request(index, self.setter, &[target]);
        let confirmation = request(index, self.getter, &[]).and_then(|reply| self.decode(reply));
        if confirmation == Ok(target) {
            return Ok(());
        }
        ack?;
        confirmation?;
        Err(format!(
            "The Logitech mouse did not confirm the requested {} value",
            self.name
        ))
    }
}

pub(super) fn require_feature(mouse: &mut Mouse, feature: u16) -> Result<u8, String> {
    mouse
        .feature(feature)?
        .ok_or_else(|| format!("The Logitech mouse does not report feature 0x{feature:04X}"))
}

pub(super) fn mouse_onboard(mouse: &mut Mouse, index: u8) -> Result<bool, String> {
    decode_profile_mode(mouse.request(index, GET_PROFILE_MODE, &[])?[0])
}

fn decode_profile_mode(value: u8) -> Result<bool, String> {
    match value {
        ONBOARD_MODE => Ok(true),
        HOST_MODE => Ok(false),
        _ => Err("The Logitech mouse returned an unrecognized profile mode".into()),
    }
}

fn set_profile_mode(
    expected: bool,
    onboard: bool,
    mut request: impl FnMut(u8, &[u8]) -> Result<Payload, String>,
) -> Result<(), String> {
    if decode_profile_mode(request(GET_PROFILE_MODE, &[])?[0])? != expected {
        return Err("The Logitech mouse mode changed before applying the selection".into());
    }
    if expected == onboard {
        return Ok(());
    }
    let target = if onboard { ONBOARD_MODE } else { HOST_MODE };
    let write = request(SET_PROFILE_MODE, &[target]);
    let confirmation =
        request(GET_PROFILE_MODE, &[]).and_then(|response| decode_profile_mode(response[0]));
    if confirmation == Ok(onboard) {
        return Ok(());
    }
    write?;
    confirmation?;
    Err("The Logitech mouse kept its previous profile mode".into())
}

fn require_host(mouse: &mut Mouse, index: u8) -> Result<(), String> {
    if mouse_onboard(mouse, index)? {
        return Err("Live settings require host mode on the Logitech mouse".into());
    }
    Ok(())
}

pub(super) fn verify_registered(
    mouse: &mut Mouse,
    serial: &UsbSerial,
    unit: &str,
) -> Result<(), String> {
    if mouse
        .transport
        .serial_number()
        .map_err(|error| error.to_string())?
        .as_ref()
        != Some(serial)
        || mouse.unit_id()? != unit
    {
        return Err("The registered Logitech mouse changed while accessing its settings".into());
    }
    Ok(())
}

pub(super) fn read_sensor(mouse: &mut Mouse, index: u8) -> Result<MouseSensor, String> {
    let count = mouse.request(index, 0, &[])?[0];
    let capabilities = mouse.request(index, 1, &[0])?;
    if count != 1 || capabilities[0] != 0 {
        return Err("The Logitech mouse reported an unsupported sensor configuration".into());
    }
    let ranges = |mouse: &mut Mouse, axis| {
        mouse
            .read_dpi_range(index, axis)
            .map(|ranges| ranges.into_iter().map(MouseDpiRange::from).collect())
            .ok_or_else(|| "The Logitech mouse did not report valid DPI ranges".to_owned())
    };
    let x_ranges = ranges(mouse, 0)?;
    let y_ranges = (capabilities[2] & 1 != 0)
        .then(|| ranges(mouse, 1))
        .transpose()?;
    // Both Superlight 2 variants support the three nonzero LOD codes.
    let lift_off_levels = if capabilities[2] & 2 != 0 {
        vec![MouseLiftOff::Low, MouseLiftOff::Medium, MouseLiftOff::High]
    } else {
        Vec::new()
    };
    let data = mouse.request(index, 5, &[0])?;
    let value = decode_sensor_value(&data, y_ranges.is_some(), !lift_off_levels.is_empty())?;
    Ok(MouseSensor {
        value,
        x_ranges,
        y_ranges,
        lift_off_levels,
    })
}

fn sensor_value(data: &Payload, sensor: &MouseSensor) -> Result<MouseSensorValue, String> {
    decode_sensor_value(
        data,
        sensor.y_ranges.is_some(),
        !sensor.lift_off_levels.is_empty(),
    )
}

fn decode_sensor_value(
    data: &Payload,
    has_y: bool,
    has_lod: bool,
) -> Result<MouseSensorValue, String> {
    let invalid = "The Logitech mouse returned invalid sensor settings";
    if data[0] != 0 {
        return Err(invalid.into());
    }
    Ok(MouseSensorValue {
        x: sensitivity(data, 1).ok_or(invalid)?,
        y: has_y
            .then(|| sensitivity(data, 5).ok_or(invalid))
            .transpose()?,
        lift_off: has_lod
            .then(|| MouseLiftOff::decode(data[9]).ok_or(invalid))
            .transpose()?,
    })
}

fn sensor_command(
    sensor: &MouseSensor,
    expected: MouseSensorValue,
    target: MouseSensorValue,
) -> Result<Option<[u8; 6]>, String> {
    if sensor.value != expected {
        return Err("The Logitech sensor settings changed before saving".into());
    }
    if target == expected {
        return Ok(None);
    }
    if !sensor.accepts(target) {
        return Err(
            "The requested DPI or lift-off level is outside the Logitech sensor options".into(),
        );
    }
    let [x_hi, x_lo] = target.x.to_be_bytes();
    let [y_hi, y_lo] = target.y.unwrap_or_default().to_be_bytes();
    Ok(Some([
        0,
        x_hi,
        x_lo,
        y_hi,
        y_lo,
        target.lift_off.map_or(0, |lod| lod as u8),
    ]))
}

fn read_rate(mouse: &mut Mouse, index: u8, wireless: bool) -> Result<MouseReportRate, String> {
    let mask = mouse.request(index, 1, &[])?[1];
    let supported_hz = supported_rates(mask, wireless);
    let hz = current_rate(mouse, index, wireless)?;
    if !supported_hz.contains(&hz) {
        return Err("The Logitech mouse returned inconsistent report-rate settings".into());
    }
    Ok(MouseReportRate { hz, supported_hz })
}

pub(super) fn supported_rates(mask: u8, wireless: bool) -> Vec<u16> {
    // OpenMouse's Superlight 2 captures show a 1 kHz ceiling on the cable.
    REPORT_RATES_HZ
        .into_iter()
        .enumerate()
        .filter(|&(index, hz)| (wireless || hz <= 1000) && mask & (1 << index) != 0)
        .map(|(_, hz)| hz)
        .collect()
}

fn current_rate(mouse: &mut Mouse, index: u8, wireless: bool) -> Result<u16, String> {
    let reply = mouse.request(index, 2, &[u8::from(wireless)])?;
    REPORT_RATES_HZ
        .get(usize::from(reply[0]))
        .copied()
        .ok_or_else(|| "The Logitech mouse returned an unrecognized report rate".to_owned())
}

fn rate_command(rate: &MouseReportRate, expected: u16, target: u16) -> Result<Option<u8>, String> {
    if rate.hz != expected {
        return Err("The Logitech report rate changed before saving".into());
    }
    if !rate.supported_hz.contains(&target) {
        return Err("The requested Logitech report rate is unavailable on this connection".into());
    }
    let code = REPORT_RATES_HZ
        .iter()
        .position(|&hz| hz == target)
        .ok_or("The requested Logitech report rate is unrecognized")?;
    Ok((target != expected).then_some(code as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_drafts_are_valid_only_for_the_connection_that_created_them() {
        let sensor = MouseSensorValue {
            x: 800,
            y: None,
            lift_off: None,
        };
        let edits = [
            MouseEdit::Sensor {
                expected: sensor,
                target: sensor,
                wireless: true,
            },
            MouseEdit::ReportRate {
                expected: 1000,
                target: 2000,
                wireless: false,
            },
            MouseEdit::AngleSnapping {
                expected: false,
                target: true,
                wireless: true,
            },
            MouseEdit::BunnyHopping {
                expected: 0,
                target: 10,
                wireless: false,
            },
        ];
        for (index, edit) in edits.iter().enumerate() {
            let wireless = index % 2 == 0;
            assert!(edit.check_connection(wireless).is_ok());
            assert!(edit.check_connection(!wireless).is_err());
        }
    }

    #[test]
    fn software_batch_checks_every_baseline_and_schedules_polling_last() {
        let change = MouseSoftwareChange {
            wireless: true,
            rate: Some((1000, 2000)),
            angle_snapping: Some((false, true)),
            bunny_hopping: Some((u8::MAX, 10)),
            ..Default::default()
        };
        let live = MouseSettings {
            wireless: true,
            report_rate: Some(MouseReportRate {
                hz: 1000,
                supported_hz: vec![1000, 2000],
            }),
            angle_snapping: Some(false),
            bunny_hopping: Some(u8::MAX),
            ..Default::default()
        };
        assert!(change.validate(&live).is_ok());
        assert!(matches!(
            change.edits().collect::<Vec<_>>().as_slice(),
            [
                MouseEdit::AngleSnapping { .. },
                MouseEdit::BunnyHopping { .. },
                MouseEdit::ReportRate { .. }
            ]
        ));
        let stale = MouseSettings {
            bunny_hopping: Some(0),
            ..live.clone()
        };
        assert!(change.validate(&stale).is_err());
        let onboard = MouseSettings {
            onboard: true,
            ..live.clone()
        };
        assert!(change.validate(&onboard).is_err());
        let wired = MouseSettings {
            wireless: false,
            ..live
        };
        assert!(change.validate(&wired).is_err());
    }

    fn byte_reply(value: u8) -> Payload {
        let mut reply = [0; 16];
        reply[0] = value;
        reply
    }

    #[test]
    fn validates_live_byte_features_baselines_and_unconfirmed_values() {
        assert_eq!(ANGLE_SETTING.decode(byte_reply(0)).unwrap(), 0);
        assert_eq!(ANGLE_SETTING.decode(byte_reply(1)).unwrap(), 1);
        assert!(ANGLE_SETTING.decode(byte_reply(2)).is_err());
        assert_eq!(BUNNY_SETTING.decode(byte_reply(255)).unwrap(), 255);
        assert!(
            BUNNY_SETTING
                .write_verified(None, 0, 5, |_, _, _| panic!("missing feature"))
                .is_err()
        );
        assert!(
            BUNNY_SETTING
                .write_verified(Some(3), 255, 255, |_, _, _| panic!("unsupported target"))
                .is_err()
        );
        assert!(
            ANGLE_SETTING
                .write_verified(Some(3), 0, 1, |_, function, _| {
                    assert_eq!(function, ANGLE_SETTING.getter);
                    Ok(byte_reply(1))
                })
                .is_err()
        );
        assert!(
            BUNNY_SETTING
                .write_verified(Some(3), 10, 10, |_, function, _| {
                    assert_eq!(function, BUNNY_SETTING.getter);
                    Ok(byte_reply(10))
                })
                .is_ok()
        );
    }

    #[test]
    fn live_byte_setters_verify_after_an_uncertain_ack_without_resending() {
        for (setting, start, target, getter, setter) in [
            (&ANGLE_SETTING, 0, 1, 0, 1),
            (&BUNNY_SETTING, 255, 254, 1, 2),
        ] {
            let mut observed = start;
            let mut requests = Vec::new();
            assert!(
                setting
                    .write_verified(Some(36), start, target, |index, function, args| {
                        assert_eq!(index, 36);
                        requests.push((function, args.to_vec()));
                        if function == setter {
                            observed = args[0];
                            return Err("unconfirmed ACK".into());
                        }
                        Ok(byte_reply(observed))
                    })
                    .is_ok()
            );
            assert_eq!(
                requests,
                [(getter, vec![]), (setter, vec![target]), (getter, vec![])]
            );
        }
    }

    #[test]
    fn live_byte_setters_reject_an_ack_without_requested_readback() {
        let mut requests = Vec::new();
        let error = BUNNY_SETTING
            .write_verified(Some(9), 255, 0, |_, function, args| {
                requests.push((function, args.to_vec()));
                Ok(byte_reply(255))
            })
            .unwrap_err();
        assert!(error.contains("did not confirm"));
        assert_eq!(requests, [(1, vec![]), (2, vec![0]), (1, vec![])]);
    }

    #[test]
    fn profile_mode_changes_only_after_fresh_read_and_confirms_both_directions() {
        for (start, target) in [(HOST_MODE, ONBOARD_MODE), (ONBOARD_MODE, HOST_MODE)] {
            let mut requests = Vec::new();
            let mut observed = start;
            let result = set_profile_mode(
                start == ONBOARD_MODE,
                target == ONBOARD_MODE,
                |function, params| {
                    requests.push((function, params.to_vec()));
                    if function == SET_PROFILE_MODE {
                        observed = params[0];
                    }
                    let mut reply = [0; 16];
                    reply[0] = observed;
                    Ok(reply)
                },
            );
            assert!(result.is_ok());
            assert_eq!(
                requests,
                [
                    (GET_PROFILE_MODE, vec![]),
                    (SET_PROFILE_MODE, vec![target]),
                    (GET_PROFILE_MODE, vec![])
                ]
            );
        }
    }

    #[test]
    fn profile_mode_rejects_stale_or_invalid_values_and_failed_readback() {
        for (observed, expected, target, request_count, succeeds) in [
            (ONBOARD_MODE, true, true, 1, true),
            (ONBOARD_MODE, false, true, 1, false),
            (0, false, true, 1, false),
            (HOST_MODE, false, true, 3, false),
        ] {
            let mut count = 0;
            let result = set_profile_mode(expected, target, |_, _| {
                count += 1;
                let mut reply = [0; 16];
                reply[0] = observed;
                Ok(reply)
            });
            assert_eq!(count, request_count);
            assert_eq!(result.is_ok(), succeeds);
        }
    }

    #[test]
    fn decodes_current_sensor_and_encodes_grouped_write() {
        let mut reply = [0; 16];
        reply[..10].copy_from_slice(&[0, 3, 32, 12, 128, 6, 64, 12, 128, 2]);
        let current = decode_sensor_value(&reply, true, true).unwrap();
        assert_eq!(
            current,
            MouseSensorValue {
                x: 800,
                y: Some(1600),
                lift_off: Some(MouseLiftOff::Medium)
            }
        );
        let sensor = MouseSensor {
            value: current,
            x_ranges: vec![MouseDpiRange {
                min: 100,
                max: 2000,
                step: 50,
            }],
            y_ranges: Some(vec![MouseDpiRange {
                min: 100,
                max: 2000,
                step: 100,
            }]),
            lift_off_levels: vec![MouseLiftOff::Medium, MouseLiftOff::High],
        };
        let target = MouseSensorValue {
            x: 850,
            y: Some(1700),
            lift_off: Some(MouseLiftOff::High),
        };
        assert_eq!(
            sensor_command(&sensor, current, target).unwrap(),
            Some([0, 3, 82, 6, 164, 3])
        );
        assert_eq!(sensor_command(&sensor, current, current).unwrap(), None);
        assert!(sensor_command(&sensor, target, current).is_err());
        assert!(sensor_command(&sensor, current, MouseSensorValue { x: 851, ..target }).is_err());
        assert!(
            sensor_command(
                &sensor,
                current,
                MouseSensorValue {
                    y: Some(1750),
                    ..target
                }
            )
            .is_err()
        );
        assert!(
            sensor_command(
                &sensor,
                current,
                MouseSensorValue {
                    lift_off: None,
                    ..target
                }
            )
            .is_err()
        );
    }

    #[test]
    fn limits_report_rates_to_reported_link_and_checks_expected_value() {
        assert_eq!(supported_rates(0x7f, false), vec![125, 250, 500, 1000]);
        assert_eq!(supported_rates(0x68, true), vec![1000, 4000, 8000]);
        let rate = MouseReportRate {
            hz: 1000,
            supported_hz: supported_rates(0x68, true),
        };
        assert_eq!(rate_command(&rate, 1000, 4000).unwrap(), Some(5));
        assert_eq!(rate_command(&rate, 1000, 1000).unwrap(), None);
        assert!(rate_command(&rate, 125, 1000).is_err());
        assert!(rate_command(&rate, 1000, 2000).is_err());
    }
}

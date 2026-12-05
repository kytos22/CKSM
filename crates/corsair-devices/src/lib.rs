#![forbid(unsafe_code)]

mod assignments;
mod digital;
mod mapper;
mod memory;
mod performance;
mod profile_lighting;
mod profile_settings;

pub use assignments::{
    AssignmentAction, StoredAssignments, StoredMediaKey, StoredRemapChange, StoredRemapTarget,
    is_stored_remap_key, stored_remap_source_usage,
};
use corsair_hid::{Caps, Interface, Native, Transport, UsbSerial};
pub use corsair_protocol::POLLING_RATES;
use corsair_protocol::{Firmware, REPORT_BYTES, Read, Session, rate_hz};
pub use digital::{ConsumerControl, ConsumerControls, DigitalKeys, StandardKeys};
use mapper::{Calibration, Map};
pub use memory::{
    ActuationEntry, ActuationTable, ActuationThreshold, AdvancedActuationChange,
    AdvancedActuationTable, GameModeActuation, LightingRecovery, OnboardColor, ProfileSlot,
    RapidTriggerEntry, RapidTriggerMode, RapidTriggerSource, RapidTriggerTable,
    iso_actuation_key_id, iso_actuation_usage,
};
pub use performance::{
    FlashTapPriority, FlashTapStatus, GameLighting, GameModeChange, GameModeSettings,
    PerformanceChange, PerformanceStatus,
};
pub use profile_lighting::{
    AnimatedLightingControls, LightingEffect, LightingLayer, LightingPreset, StaticLightingLayer,
    StoredLighting, iso_lighting_key_id,
};
pub use profile_settings::{
    DialAction, DialMode, Indicator, IndicatorColor, STORED_SHORTCUT_MASK, StoredFlashTap,
    StoredProfileSettings, StoredProfileSettingsDraft, StoredSettingsConflict,
    StoredSettingsReview, is_stored_flash_tap_key,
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

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyboardId {
    vid: u16,
    pid: u16,
    serial: UsbSerial,
}

impl KeyboardId {
    pub fn from_interface(interface: &Interface) -> Option<Self> {
        let id = Self {
            vid: interface.vid,
            pid: interface.pid,
            serial: interface.serial.clone()?,
        };
        id.is_supported().then_some(id)
    }

    pub fn matches(&self, interface: &Interface) -> bool {
        (interface.vid, interface.pid) == (self.vid, self.pid)
            && interface.serial.as_ref() == Some(&self.serial)
    }

    pub fn is_supported(&self) -> bool {
        (self.vid, self.pid) == (VID, PID) && self.serial.is_valid()
    }

    pub fn masked_serial(&self) -> String {
        self.serial.masked()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct KeyTravel {
    pub usage: u16,
    pub raw_adc: u16,
    pub tenths_mm: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SensorCalibration {
    pub usage: u16,
    pub rest_adc: u16,
    pub bottom_adc: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightingStatus {
    pub brightness_tenths_percent: u16,
    pub mode: LightingMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightingMode {
    Hardware,
    Software,
    Other(u32),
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
    #[error("Pair a keyboard on Home before accessing its settings.")]
    KeyboardUnpaired,
    #[error("The paired keyboard was not found or does not have a unique control interface.")]
    PairedKeyboardUnavailable,
    #[error("The USB serial on the opened keyboard did not match the paired keyboard.")]
    PairedSerialMismatch,
    #[error("This operation requires firmware {KNOWN_FIRMWARE}. Detected {0}")]
    Firmware(Firmware),
    #[error("The analog map is unavailable for {0}")]
    Region(Region),
    #[error("Digital key reads are verified for ISO. Detected {0}")]
    DigitalRegion(Region),
    #[error("Unexpected lighting brightness {0}")]
    Brightness(u32),
    #[error("RGB lighting is verified for ISO. Detected {0}")]
    LightingRegion(Region),
    #[error("Writing lighting requires hardware mode")]
    LightingMode,
    #[error("Keyboard brightness changed since the last read. Read the lighting again.")]
    LightingChanged,
    #[error("The keyboard did not report the requested brightness after the write")]
    BrightnessReadback,
    #[error("Slot {0} does not contain a supported full-keyboard static lighting effect")]
    StaticLighting(u8),
    #[error("The onboard color changed since the last read. Read the slot again.")]
    StaticLightingChanged,
    #[error("Slot {0} shares the lighting resource. Saving could change both slots.")]
    StaticLightingShared(u8),
    #[error("Could not verify the lighting index in slot {0}.")]
    StaticLightingUnverified(u8),
    #[error("Could not complete the onboard color write. Read the slot again before retrying. {0}")]
    StaticLightingWrite(#[source] corsair_protocol::Error),
    #[error("Could not read back the onboard color after writing. Read the slot again. {0}")]
    StaticLightingVerify(#[source] Box<Error>),
    #[error("The keyboard returned a different color block after writing. Read the slot again.")]
    StaticLightingReadback,
    #[error(
        "Keep the existing static layers, key counts and unmapped key IDs. Use each mapped key at most once per layer."
    )]
    StaticLightingProposal,
    #[error("The proposed controls do not match the saved animation")]
    AnimatedLightingProposal,
    #[error("Could not verify the animation write. Recovery file {backup}. {source}")]
    AnimatedLightingWrite {
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "Writing static layer {resource:#06x} failed after verifying {verified} layer(s). Read the slot again before retrying."
    )]
    StaticLightingLayerWrite {
        resource: u16,
        verified: usize,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "Painting static lighting requires a full-keyboard static base and up to 19 non-overlapping color overlays."
    )]
    LightingCreationProposal,
    #[error("The selected lighting effect or its parameters are unavailable for this preset.")]
    LightingPresetProposal,
    #[error("Could not verify enough unused lighting resource IDs.")]
    LightingCreationCapacity,
    #[error(
        "This legacy lighting backup has no complete device-bound snapshot and cannot be restored."
    )]
    LightingRecoveryLegacy,
    #[error("The lighting recovery file has an invalid or unsupported format.")]
    LightingRecoveryInvalid,
    #[error("Could not read the lighting recovery file. {0}")]
    LightingRecoveryLoad(#[source] std::io::Error),
    #[error("The lighting recovery file belongs to a different keyboard or profile slot.")]
    LightingRecoveryMismatch,
    #[error("Lighting recovery resource {resource:#06x} could not be read. {source}")]
    LightingRecoveryResource {
        resource: u16,
        #[source]
        source: corsair_protocol::Error,
    },
    #[error("Lighting recovery resource {resource:#06x} differs from its backup.")]
    LightingRecoveryResourceChanged { resource: u16 },
    #[error("Lighting restoration could not be verified. Recovery file {backup}. {source}")]
    LightingRecoveryCommit {
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("Could not save the lighting recovery file at {path}. {source}")]
    LightingCreationBackup {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "Lighting staging failed at resource {resource:#06x}. Candidate IDs {candidates:04X?}. Recovery file {backup}. {source}"
    )]
    LightingCreationStage {
        resource: u16,
        candidates: Vec<u16>,
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "Could not verify the lighting descriptor commit for slot {slot}. Candidate IDs {candidates:04X?}. Recovery file {backup}. {source}"
    )]
    LightingCreationCommit {
        slot: u8,
        candidates: Vec<u16>,
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("Performance controls are verified for ISO. Detected {0}")]
    PerformanceRegion(Region),
    #[error("Changing performance settings requires hardware mode")]
    PerformanceMode,
    #[error("Performance settings changed since the last read. Read them again.")]
    PerformanceChanged,
    #[error("Turn off Game Mode before changing the normal Windows-key lock.")]
    PerformanceGameMode,
    #[error("Changing the Windows-key lock requires a Windows-only shortcut mask.")]
    PerformanceShortcutMask,
    #[error(
        "The active profile must report a known set of shortcuts before its lock can be changed."
    )]
    PerformanceUnknownShortcuts,
    #[error("The keyboard changed while checking the performance settings.")]
    PerformanceDeviceChanged,
    #[error("The keyboard reports a maximum polling rate of {0} Hz.")]
    PerformanceRateLimit(u16),
    #[error("The keyboard returned an unsupported FlashTap value.")]
    FlashTapValue,
    #[error("Slot {0} has no supported FlashTap property map with an indicator color.")]
    StoredFlashTapMissing(u8),
    #[error("Choose two distinct supported FlashTap keys.")]
    StoredFlashTapProposal,
    #[error("Saving onboard FlashTap requires hardware mode.")]
    StoredFlashTapMode,
    #[error("The onboard FlashTap snapshot changed. Read the slot again.")]
    StoredFlashTapChanged,
    #[error("The FlashTap property map is also referenced by slot {0}.")]
    StoredFlashTapShared(u8),
    #[error("The FlashTap write could not be confirmed. Read the slot again. {0}")]
    StoredFlashTapWrite(#[source] corsair_protocol::Error),
    #[error("Could not verify the FlashTap write. Read the slot again. {0}")]
    StoredFlashTapVerify(#[source] Box<Error>),
    #[error("The FlashTap readback differs from the requested edit. Read the slot again.")]
    StoredFlashTapReadback,
    #[error(
        "The proposed onboard settings do not fit the slot's existing properties or dial modes."
    )]
    StoredSettingsProposal,
    #[error("Saving onboard profile settings requires hardware mode.")]
    StoredSettingsMode,
    #[error("The onboard profile settings changed. Read the slot again.")]
    StoredSettingsChanged,
    #[error("The onboard settings resource is also referenced by slot {0}.")]
    StoredSettingsShared(u8),
    #[error(
        "Writing profile resource {resource:#06x} failed after verifying {verified} resource(s). Read the slot again. {source}"
    )]
    StoredSettingsWrite {
        resource: u16,
        verified: usize,
        #[source]
        source: Box<Error>,
    },
    #[error("Could not verify the saved profile settings. Read the slot again. {0}")]
    StoredSettingsVerify(#[source] Box<Error>),
    #[error("The saved profile settings differ from the requested edit. Read the slot again.")]
    StoredSettingsReadback,
    #[error("The proposed onboard profile name is empty, unsupported or too long.")]
    ProfileRenameName,
    #[error("Renaming an onboard profile requires hardware mode.")]
    ProfileRenameMode,
    #[error("The onboard profile or descriptor changed. Read the slot again.")]
    ProfileRenameChanged,
    #[error("The descriptor to rename is also referenced by slot {0}.")]
    ProfileRenameShared(u8),
    #[error("Could not generate a current onboard profile cookie.")]
    ProfileRenameCookie,
    #[error("Could not save the profile rename backup at {path}. {source}")]
    ProfileRenameBackup {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Could not verify the onboard profile rename. Recovery file {backup}. {source}")]
    ProfileRenameCommit {
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("The onboard profile rename readback differs from the requested edit.")]
    ProfileRenameReadback,
    #[error("This key or stored assignment cannot be changed by the simple key remap editor.")]
    StoredRemapProposal,
    #[error("Saving a key remap requires hardware mode.")]
    StoredRemapMode,
    #[error("The onboard assignment snapshot changed. Read the slot again.")]
    StoredRemapChanged,
    #[error("Another resource in slot {0} also references the descriptor to be changed.")]
    StoredRemapShared(u8),
    #[error("Could not verify enough unused key remap resource IDs.")]
    StoredRemapCapacity,
    #[error(
        "These changes would exceed the assignment table size supported by this editor. Remove some assignments or discard new ones."
    )]
    StoredRemapTableSize,
    #[error("Could not save the key remap recovery file at {path}. {source}")]
    StoredRemapBackup {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "Key remap staging failed at {resource:#06x}. Candidate IDs {candidates:04X?}. Recovery file {backup}. {source}"
    )]
    StoredRemapStage {
        resource: u16,
        candidates: Vec<u16>,
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "Could not verify the key remap commit in slot {slot}. Candidate IDs {candidates:04X?}. Recovery file {backup}. {source}"
    )]
    StoredRemapCommit {
        slot: u8,
        candidates: Vec<u16>,
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("The key remap readback differs from the requested edit.")]
    StoredRemapReadback,
    #[error("The proposed Game Mode actuation distances or sensitivities are out of range.")]
    GameActuationProposal,
    #[error("Saving Game Mode actuation requires hardware mode.")]
    GameActuationMode,
    #[error("Game Mode actuation changed since the last read. Read the settings again.")]
    GameActuationChanged,
    #[error("Game Mode actuation write could not be confirmed. Read the settings again. {0}")]
    GameActuationWrite(#[source] corsair_protocol::Error),
    #[error("Could not read back the Game Mode actuation block after saving. {0}")]
    GameActuationVerify(#[source] corsair_protocol::Error),
    #[error(
        "The Game Mode actuation readback differs from the requested edit. Read the settings again."
    )]
    GameActuationReadback,
    #[error("Rapid Trigger reads are verified for ISO. Detected {0}.")]
    RapidTriggerRegion(Region),
    #[error("Slot {0} does not contain a Rapid Trigger resource.")]
    RapidTriggerMissing(u8),
    #[error("Select existing onboard keys and use Rapid Trigger sensitivity from 0.1 to 1.0 mm.")]
    RapidTriggerProposal,
    #[error("Saving onboard Rapid Trigger requires hardware mode.")]
    RapidTriggerMode,
    #[error("The onboard Rapid Trigger snapshot changed. Read the slot again.")]
    RapidTriggerChanged,
    #[error("The Rapid Trigger resource for slot {0} cannot be edited independently.")]
    RapidTriggerOwnership(u8),
    #[error("Rapid Trigger write could not be confirmed. Read the slot again.")]
    RapidTriggerWrite(#[source] corsair_protocol::Error),
    #[error("Rapid Trigger verification failed. Read the slot again.")]
    RapidTriggerVerify(#[source] Box<Error>),
    #[error("Rapid Trigger readback differs from the requested edit. Read the slot again.")]
    RapidTriggerReadback,
    #[error("Could not verify the performance change. Read the device again before retrying.")]
    PerformanceUnverified,
    #[error("Expected exactly one MI_02 FF42:0002 collection with 65-byte reports")]
    DigitalCollection,
    #[error("Expected exactly one MI_00 consumer collection with 3-byte reports")]
    ConsumerCollection,
    #[error("Received a {0}-byte key notification. Expected 64 bytes")]
    DigitalLength(usize),
    #[error("Onboard memory controls are verified for ISO. Detected {0}")]
    MemoryRegion(Region),
    #[error("Saving actuation requires hardware mode")]
    ActuationMode,
    #[error("The proposed actuation table changes unsupported records or values")]
    ActuationProposal,
    #[error("The onboard actuation table changed since the last read. Read the slot again.")]
    ActuationChanged,
    #[error("Could not verify that slot {0} exclusively owns its actuation resource")]
    ActuationOwnership(u8),
    #[error("Could not complete the actuation write. Read the slot again before retrying. {0}")]
    ActuationWrite(#[source] corsair_protocol::Error),
    #[error("Could not read back the actuation table after writing. Read the slot again. {0}")]
    ActuationVerify(#[source] Box<Error>),
    #[error(
        "The keyboard returned a different actuation table after writing. Read the slot again."
    )]
    ActuationReadback,
    #[error(
        "Advanced actuation write failed at resource 0x{resource:04x} after {verified} table(s) were verified. Read the slot again before retrying. {source}"
    )]
    AdvancedActuationWrite {
        resource: u16,
        verified: usize,
        #[source]
        source: Box<Error>,
    },
    #[error("Slot {0} is outside the range 1–5")]
    InvalidSlot(u8),
    #[error("Selecting onboard profiles requires hardware mode")]
    ProfileMode,
    #[error("The keyboard reported an unknown active profile index {0}")]
    ActiveProfileIndex(u32),
    #[error("The active profile changed to slot {0} since the last read. Read the device again.")]
    ProfileChanged(u8),
    #[error("The keyboard reported slot {0} after selecting slot {1}. Read the device again.")]
    ProfileReadback(u8, u8),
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
        Self::connect_with_path(None).map(|(device, _)| device)
    }

    pub fn connect_for(key: &KeyboardId) -> Result<Self, Error> {
        Self::connect_with_path(Some(key)).map(|(device, _)| device)
    }

    fn connect_with_path(key: Option<&KeyboardId>) -> Result<(Self, String), Error> {
        let interfaces = interfaces()?;
        let missing = || {
            if key.is_some() {
                Error::PairedKeyboardUnavailable
            } else {
                Error::Control
            }
        };
        if interfaces.is_empty() {
            return Err(if key.is_some() {
                missing()
            } else {
                Error::NoDevice
            });
        }
        let mut possible = interfaces
            .into_iter()
            .filter(|item| item.control && key.is_none_or(|key| key.matches(&item.interface)));
        let candidate = possible.next().ok_or_else(missing)?;
        if possible.next().is_some() {
            return Err(missing());
        }
        let conflicts = corsair_hid::conflicting_processes()?;
        if !conflicts.is_empty() {
            return Err(Error::Conflict(conflicts.join(", ")));
        }
        tracing::debug!("Opening exact IF1 HID control collection");
        let device = Native::open(&candidate.interface, candidate.caps.ok_or(Error::Control)?)?;
        if let Some(key) = key
            && device.serial_number()?.as_ref() != Some(&key.serial)
        {
            return Err(Error::PairedSerialMismatch);
        }
        Ok((Self::identify(device)?, candidate.interface.path))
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

    pub fn bootloader_version(&mut self) -> Result<Firmware, Error> {
        self.require_firmware()?;
        Ok(self.session.read(Read::BootloaderVersion)?.firmware())
    }

    pub fn lighting_status(&mut self) -> Result<LightingStatus, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::LightingRegion(self.identity.region));
        }
        let mode = match self.session.read(Read::DeviceMode)?.value() {
            1 => LightingMode::Hardware,
            2 => LightingMode::Software,
            value => LightingMode::Other(value),
        };
        let value = self.session.read(Read::Brightness)?.value();
        if value > 1000 {
            return Err(Error::Brightness(value));
        }
        Ok(LightingStatus {
            brightness_tenths_percent: value as u16,
            mode,
        })
    }

    pub fn set_hardware_brightness(
        &mut self,
        expected: LightingStatus,
        brightness: u16,
    ) -> Result<LightingStatus, Error> {
        let current = self.lighting_status()?;
        if current.mode != LightingMode::Hardware {
            return Err(Error::LightingMode);
        }
        if current != expected {
            return Err(Error::LightingChanged);
        }
        if current.brightness_tenths_percent == brightness {
            return Ok(current);
        }
        self.session.set_brightness(brightness)?;
        let actual = self.lighting_status()?;
        if actual.mode != LightingMode::Hardware || actual.brightness_tenths_percent != brightness {
            return Err(Error::BrightnessReadback);
        }
        Ok(actual)
    }

    fn read_sensor_calibration(&mut self) -> Result<Calibration, Error> {
        self.require_firmware()?;
        let map =
            Map::for_region(self.identity.region).ok_or(Error::Region(self.identity.region))?;
        let len = map.hid.len();
        let rest = self.session.read(Read::SensorRest)?.words(len)?;
        let bottom = self.session.read(Read::SensorBottom)?.words(len)?;
        let check = self.session.read(Read::SensorRest)?.words(len)?;
        Ok(Calibration::new(map, rest, bottom, check)?)
    }

    pub fn sensor_calibration(&mut self) -> Result<Vec<SensorCalibration>, Error> {
        Ok(self.read_sensor_calibration()?.positions())
    }

    pub fn analog(mut self) -> Result<Analog<T>, Error> {
        let calibration = self.read_sensor_calibration()?;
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
    /// Borrow the existing control connection between travel samples.
    pub fn device_mut(&mut self) -> Result<&mut Device<T>, Error> {
        self.device
            .as_mut()
            .ok_or_else(|| corsair_protocol::Error::BrokenSession.into())
    }

    pub fn game_mode(&mut self) -> Result<Option<bool>, Error> {
        let device = self.device_mut()?;
        Ok(match device.session.read(Read::GameMode)?.value() {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    }

    pub fn sample(&mut self) -> Result<Vec<KeyTravel>, Error> {
        let count = self.calibration.map.hid.len();
        let device = self.device_mut()?;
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
    fn pairing_matches_the_model_and_the_physical_serial() {
        let mut interface = Interface {
            vid: VID,
            pid: PID,
            interface_number: Some(1),
            usage_page: 0xff42,
            usage: 1,
            usb_release: 0,
            product: None,
            serial: UsbSerial::parse("test-unit-0001"),
            path: "control".into(),
        };
        let key = KeyboardId::from_interface(&interface).unwrap();
        assert_eq!(key.masked_serial(), "••••0001");
        assert!(!format!("{key:?}").contains("test-unit-0001"));
        interface.path = "control-after-reconnect".into();
        assert!(key.matches(&interface));
        interface.serial = UsbSerial::parse("test-unit-0002");
        assert!(!key.matches(&interface));
        interface.serial = None;
        assert!(KeyboardId::from_interface(&interface).is_none());
        interface.serial = UsbSerial::parse("test-unit-0001");
        interface.pid += 1;
        assert!(!key.matches(&interface));
        assert!(KeyboardId::from_interface(&interface).is_none());
    }

    #[test]
    fn rejects_a_stale_or_software_mode_brightness_write() {
        let expected = LightingStatus {
            brightness_tenths_percent: 800,
            mode: LightingMode::Hardware,
        };
        for (mode, brightness) in [(1_u32, 700_u32), (2, 800)] {
            let mut steps = identity(0x00360c01, PID);
            steps.extend([
                (Read::DeviceMode, mode.to_le_bytes().to_vec()),
                (Read::Brightness, brightness.to_le_bytes().to_vec()),
            ]);
            let result = Device::identify(Fake(steps))
                .unwrap()
                .set_hardware_brightness(expected, 600);
            match mode {
                1 => assert!(matches!(result, Err(Error::LightingChanged))),
                _ => assert!(matches!(result, Err(Error::LightingMode))),
            }
        }
    }

    #[test]
    fn reads_polling_on_the_same_session_as_iso_travel() {
        let mut mock = identity(0x00360c01, PID);
        let words = |value: u16| value.to_le_bytes().repeat(64);
        mock.extend([
            (Read::SensorRest, words(2000)),
            (Read::SensorBottom, words(3000)),
            (Read::SensorRest, words(2000)),
            (Read::SensorSnapshot, words(2700)),
            (Read::PollingRate, 4_u32.to_le_bytes().to_vec()),
            (Read::SensorSnapshot, words(2000)),
            (Read::SensorSnapshot, words(0x4000)),
        ]);
        let device = Device::identify(Fake(mock)).unwrap();
        assert_eq!(device.identity().region, Region::Iso);
        let mut stream = device.analog().unwrap();
        let keys = stream.sample().unwrap();
        assert_eq!(keys.len(), 62);
        assert!(keys.iter().all(|key| key.tenths_mm > 0));
        assert_eq!(stream.device_mut().unwrap().polling_rate().unwrap(), 1000);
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

use super::onboard_buttons::{ButtonAssignments, ButtonBinding};
use super::settings::{
    MouseDpiRange, MouseLiftOff, MouseSensor, MouseSensorValue, REPORT_RATES_HZ, mouse_onboard,
    read_sensor, require_feature, supported_rates, verify_registered,
};
use super::{
    EXTENDED_DPI, EXTENDED_REPORT_RATE, GET_ACTIVE_PROFILE_RESOLUTION, Mouse, POWER_OFF_TIMEOUT,
    POWER_SAVE_TIMEOUT, PROFILE_DESCRIPTION, PROFILE_NAME_BYTES, PROFILE_NAME_OFFSET,
    ProfileDirectoryEntry, SET_ACTIVE_PROFILE_RESOLUTION, SUPERLIGHT_2_MAX_DPI, SUPERLIGHT_2_USB,
    USER_DIRECTORY, checked_profile_content, decode_profile_directory, profile_crc,
    stored_profile_name, stored_timeout, word,
};
use corsair_hid::UsbSerial;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

mod macros;
use macros::MacroStep;
pub(super) use macros::storage_count as macro_storage_count;

const SIZE: usize = 255;
const CRC_OFFSET: usize = SIZE - 2;
const DPI_START: usize = 4;
const DPI_STAGE_SIZE: usize = 5;
const STAGES: usize = 5;
const ANGLE_SNAPPING: usize = 0x22;
const BUNNY_HOPPING: usize = 0x25;
const WRITE_ADDRESS: u8 = 6;
const WRITE_DATA: u8 = 7;
const WRITE_END: u8 = 8;

type Sector = [u8; SIZE];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ProfileButtons {
    count: u8,
    g_shift: bool,
    multiple_profiles: bool,
    macro_storage: bool,
}

struct UserProfile {
    sector: u16,
    active_sector: u16,
    buttons: ProfileButtons,
    enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseProfileRecoverySnapshot {
    pub sector: u16,
    pub values: Option<MouseOnboardValues>,
    active_sector: u16,
    requested_sector: Option<u16>,
    unit_id: String,
    revision: Sector,
    buttons: ProfileButtons,
}

impl MouseProfileRecoverySnapshot {
    pub fn active_sector(&self) -> u16 {
        self.active_sector
    }

    pub fn same_revision(&self, other: &Self) -> bool {
        self.unit_id == other.unit_id
            && self.sector == other.sector
            && self.revision == other.revision
    }

    pub fn load_backups(&self) -> Result<Vec<MouseProfileBackup>, String> {
        self.load_backups_in(&backup_directory()?)
            .map_err(|error| format!("Could not list the Logitech profile backups: {error}"))
    }

    fn load_backups_in(&self, directory: &Path) -> io::Result<Vec<MouseProfileBackup>> {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let prefix = backup_prefix(&self.unit_id, self.sector);
        let mut backups = Vec::new();
        for entry in entries {
            let entry = entry?;
            let filename = entry.file_name();
            let Some(name) = filename.to_str() else {
                continue;
            };
            if !name
                .strip_prefix(&prefix)
                .and_then(|name| name.strip_suffix(".bin"))
                .is_some_and(|suffix| {
                    !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
                || !entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                continue;
            }
            let Some(revision) = read_backup_file(&entry.path()) else {
                continue;
            };
            let Some(values) = decode_sector(&revision, self.buttons) else {
                continue;
            };
            backups.push((
                filename,
                MouseProfileBackup {
                    modified: entry.metadata().ok().and_then(|info| info.modified().ok()),
                    values,
                    unit_id: self.unit_id.clone(),
                    sector: self.sector,
                    revision,
                },
            ));
        }
        backups.sort_unstable_by(|(left_name, left), (right_name, right)| {
            right
                .modified
                .cmp(&left.modified)
                .then_with(|| left_name.cmp(right_name))
        });
        Ok(backups.into_iter().map(|(_, backup)| backup).collect())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseProfileBackup {
    pub modified: Option<SystemTime>,
    pub values: MouseOnboardValues,
    unit_id: String,
    sector: u16,
    revision: Sector,
}

impl MouseProfileBackup {
    pub fn matches_current(&self, current: &MouseProfileRecoverySnapshot) -> bool {
        self.belongs_to(current) && self.revision == current.revision
    }

    fn belongs_to(&self, current: &MouseProfileRecoverySnapshot) -> bool {
        self.unit_id == current.unit_id && self.sector == current.sector
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseOnboardSettings {
    pub sector: u16,
    pub values: MouseOnboardValues,
    pub x_ranges: Vec<MouseDpiRange>,
    pub y_ranges: Vec<MouseDpiRange>,
    pub wireless_rates: Vec<u16>,
    pub wired_rates: Vec<u16>,
    pub multiple_profiles: bool,
    pub macro_storage: bool,
    saved_macros: BTreeMap<[u8; 4], Vec<MacroStep>>,
    revision: Sector,
    unit_id: String,
    requested_sector: Option<u16>,
}

impl MouseOnboardSettings {
    pub fn same_profile(&self, other: &Self) -> bool {
        self.unit_id == other.unit_id && self.sector == other.sector
    }

    pub fn same_revision(&self, other: &Self) -> bool {
        self.same_profile(other) && self.revision == other.revision
    }

    pub fn validate_draft(&self, draft: &MouseOnboardValues) -> Result<(), String> {
        encode_sector(self, draft).map(|_| ())
    }

    pub fn stored_macro(&self, binding: ButtonBinding) -> Option<&[MacroStep]> {
        self.saved_macros.get(&binding.raw).map(Vec::as_slice)
    }

    pub(super) fn read_macros(&mut self, mouse: &mut Mouse, index: u8) {
        if let Some(buttons) = &self.values.buttons {
            self.saved_macros = macros::read(mouse, index, buttons).unwrap_or_default();
        }
    }

    #[cfg(test)]
    pub(crate) fn with_simulated_values(&self, values: MouseOnboardValues) -> Self {
        let revision = encode_sector(self, &values)
            .unwrap()
            .unwrap_or(self.revision);
        Self {
            revision,
            values,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MouseOnboardValues {
    pub name: Option<String>,
    pub stages: [Option<MouseSensorValue>; STAGES],
    pub default_stage: u8,
    pub shift_stage: u8,
    pub wireless_hz: u16,
    pub wired_hz: u16,
    pub angle_snapping: Option<bool>,
    pub bunny_hopping_ms: Option<u16>,
    pub power_save_s: Option<u16>,
    pub power_off_s: Option<u16>,
    pub buttons: Option<ButtonAssignments>,
}

impl MouseOnboardValues {
    pub fn valid_name(name: &str) -> bool {
        name.encode_utf16().count() < PROFILE_NAME_BYTES / 2
            && (name.is_empty() || !name.trim().is_empty())
            && !name.chars().any(|ch| ch.is_control() || ch == '\u{ffff}')
    }
}

pub(super) fn read_recovery(
    mouse: &mut Mouse,
    index: u8,
    unit: &str,
    target: Option<u16>,
) -> Result<Option<MouseProfileRecoverySnapshot>, String> {
    let Some(UserProfile {
        sector,
        active_sector,
        buttons,
        enabled,
    }) = user_profile(mouse, index, target)?
    else {
        return Ok(None);
    };
    let revision = read_sector(mouse, index, sector)?;
    if !mouse_onboard(mouse, index)? || mouse.active_profile(index)? != active_sector {
        return Err("The active Logitech profile changed while reading its sector".into());
    }
    let values = decode_sector(&revision, buttons);
    if !enabled && values.is_none() {
        return Ok(None);
    }
    Ok(Some(MouseProfileRecoverySnapshot {
        sector,
        values,
        active_sector,
        requested_sector: target,
        unit_id: unit.to_owned(),
        revision,
        buttons,
    }))
}

pub(super) fn read(
    mouse: &mut Mouse,
    index: u8,
    recovery: &MouseProfileRecoverySnapshot,
    sensor: Option<&MouseSensor>,
) -> Result<Option<MouseOnboardSettings>, String> {
    let (Some(sensor), Some(values)) = (sensor, recovery.values.as_ref()) else {
        return Ok(None);
    };
    let Some(y_ranges) = sensor.y_ranges.as_deref() else {
        return Ok(None);
    };
    if sensor.lift_off_levels.len() != 3 {
        return Ok(None);
    }
    let x_ranges = stored_ranges(&sensor.x_ranges);
    let y_ranges = stored_ranges(y_ranges);
    let rate = require_feature(mouse, EXTENDED_REPORT_RATE)?;
    let wireless_rates = supported_rates(mouse.request(rate, 0, &[1])?[1], true);
    let wired_rates = supported_rates(mouse.request(rate, 0, &[0])?[1], false);
    if !mouse_onboard(mouse, index)? || mouse.active_profile(index)? != recovery.active_sector {
        return Err("The active Logitech profile changed while loading its settings".into());
    }
    Ok(Some(MouseOnboardSettings {
        sector: recovery.sector,
        values: values.clone(),
        x_ranges,
        y_ranges,
        wireless_rates,
        wired_rates,
        multiple_profiles: recovery.buttons.multiple_profiles,
        macro_storage: recovery.buttons.macro_storage,
        saved_macros: BTreeMap::new(),
        revision: recovery.revision,
        unit_id: recovery.unit_id.clone(),
        requested_sector: recovery.requested_sector,
    }))
}

pub(super) fn save(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    unit: &str,
    expected: &MouseOnboardSettings,
    target: MouseOnboardValues,
) -> Result<(), String> {
    if expected.unit_id != unit || !mouse_onboard(mouse, index)? {
        return Err("The registered Logitech device or onboard mode changed before saving".into());
    }
    let dpi = require_feature(mouse, EXTENDED_DPI)?;
    let sensor = read_sensor(mouse, dpi)?;
    let recovery = read_recovery(mouse, index, unit, expected.requested_sector)?
        .ok_or("The selected Logitech profile is not a verified format 7 user profile")?;
    let current = read(mouse, index, &recovery, Some(&sensor))?
        .ok_or("The selected Logitech profile is not a verified format 7 user profile")?;
    if !current.same_revision(expected) {
        return Err("The Logitech onboard profile changed before saving".into());
    }
    let mut next = encode_sector(&current, &target)?.unwrap_or(recovery.revision);
    if let Some(buttons) = target
        .buttons
        .as_ref()
        .filter(|buttons| buttons.draft_macros().next().is_some())
    {
        let pages = macros::plan(mouse, index, buttons, &mut next)?;
        verify_selected(mouse, index, serial, unit, recovery.active_sector)?;
        if read_recovery(mouse, index, unit, current.requested_sector)?.as_ref() != Some(&recovery)
        {
            return Err("The Logitech onboard profile changed before staging macros".into());
        }
        for page in &pages {
            if read_sector(mouse, index, page.sector)? != page.original {
                return Err("A Logitech macro sector changed before staging".into());
            }
            if page.desired != page.original {
                let backup = preserve_backup(unit, page.sector, &page.original)?;
                verify_selected(mouse, index, serial, unit, recovery.active_sector)?;
                let write = write_sector(page.sector, &page.desired, |function, payload| {
                    mouse.request(index, function, payload).map(|_| ())
                });
                let actual = read_sector(mouse, index, page.sector);
                if actual.as_ref() != Ok(&page.desired) {
                    let error = actual
                        .err()
                        .or_else(|| write.err())
                        .unwrap_or_else(|| "The mouse did not store the macro as written".into());
                    return Err(format!(
                        "{error}. Original Logitech macro sector backup at {}",
                        backup.display()
                    ));
                }
            }
        }
        verify_selected(mouse, index, serial, unit, recovery.active_sector)?;
        for page in &pages {
            if read_sector(mouse, index, page.sector)? != page.desired {
                return Err("A staged Logitech macro could not be verified before linking".into());
            }
        }
    }
    write_verified_profile(mouse, index, serial, &recovery, &next)
}

pub(super) fn restore(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    unit: &str,
    expected: &MouseProfileRecoverySnapshot,
    backup: &MouseProfileBackup,
) -> Result<(), String> {
    let current = read_recovery(mouse, index, unit, expected.requested_sector)?
        .ok_or("The selected Logitech profile is not a supported format 7 user profile")?;
    let target = restore_target(expected, &current, backup)?;
    write_verified_profile(mouse, index, serial, &current, target)
}

pub(super) fn set_profile_enabled(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    unit: &str,
    expected_active: u16,
    expected: &MouseProfileRecoverySnapshot,
    enabled: bool,
) -> Result<(), String> {
    let target = expected.sector;
    let verify = |mouse: &mut Mouse| verify_selected(mouse, index, serial, unit, expected_active);
    verify(mouse)?;
    let current = read_recovery(mouse, index, unit, Some(target))?
        .filter(|profile| profile.same_revision(expected) && profile.values.is_some())
        .ok_or("The selected Logitech user slot changed before updating the directory")?;
    let description = mouse.request(index, PROFILE_DESCRIPTION, &[])?;
    let directory = read_sector(mouse, index, USER_DIRECTORY)?;
    let next =
        set_directory_slot_enabled(&description, &directory, expected_active, target, enabled)?;
    if next == directory {
        return verify(mouse);
    }
    let backup = preserve_backup(unit, USER_DIRECTORY, &directory)?;
    if read_recovery(mouse, index, unit, Some(target))?.as_ref() != Some(&current)
        || mouse.request(index, PROFILE_DESCRIPTION, &[])? != description
        || read_sector(mouse, index, USER_DIRECTORY)? != directory
    {
        return Err("The Logitech profile directory or selected slot changed before saving".into());
    }
    verify(mouse)?;
    write_and_verify(
        mouse,
        index,
        USER_DIRECTORY,
        (&directory, &next),
        &backup,
        verify,
    )
}

fn set_directory_slot_enabled(
    description: &super::Payload,
    directory: &Sector,
    active: u16,
    target: u16,
    enabled: bool,
) -> Result<Sector, String> {
    let capacity = u16::from(description[3]);
    let sector_count = u16::from(description[6]);
    if !format7_directory(description) || !(1..sector_count).contains(&target) || target > capacity
    {
        return Err("This Logitech slot is outside the supported user directory".into());
    }
    if !enabled && active == target {
        return Err("Select another active profile before disabling this Logitech slot".into());
    }
    let bytes = checked_profile_content(directory)
        .ok_or("The Logitech user directory checksum could not be verified")?;
    let entries = decode_profile_directory(bytes, capacity, sector_count)
        .ok_or("The Logitech user directory could not be decoded")?;
    if !entries
        .iter()
        .any(|entry| entry.sector == active && entry.enabled)
    {
        return Err("The active Logitech profile is outside the verified user directory".into());
    }
    let mut next = *directory;
    if let Some(position) = entries.iter().position(|entry| entry.sector == target) {
        next[position * 4 + 2] = u8::from(enabled);
    } else if enabled {
        let insertion = entries.len() * 4;
        if entries.len() == usize::from(capacity)
            || bytes[insertion..].iter().any(|&byte| byte != 0xff)
            || bytes[..insertion]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|entry| entry[3] != 0xff)
        {
            return Err(
                "The Logitech directory has no verified space for another user slot".into(),
            );
        }
        let [hi, lo] = target.to_be_bytes();
        next[insertion..insertion + 4].copy_from_slice(&[hi, lo, 1, 0xff]);
    }
    let checksum = profile_crc(&next[..CRC_OFFSET]).to_be_bytes();
    next[CRC_OFFSET..].copy_from_slice(&checksum);
    Ok(next)
}

fn restore_target<'a>(
    expected: &MouseProfileRecoverySnapshot,
    current: &MouseProfileRecoverySnapshot,
    backup: &'a MouseProfileBackup,
) -> Result<&'a Sector, String> {
    if !current.same_revision(expected) {
        return Err("The Logitech onboard profile changed before restoring the backup".into());
    }
    if !backup.belongs_to(current) || decode_sector(&backup.revision, current.buttons).is_none() {
        return Err(
            "The backup does not match the registered Logitech mouse and selected user slot".into(),
        );
    }
    Ok(&backup.revision)
}

fn write_verified_profile(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    current: &MouseProfileRecoverySnapshot,
    target: &Sector,
) -> Result<(), String> {
    let unit = &current.unit_id;
    if target == &current.revision {
        return verify_selected(mouse, index, serial, unit, current.active_sector);
    }
    let backup = preserve_backup(unit, current.sector, &current.revision)?;
    // Re-read the complete revision after the local backup and before starting flash.
    verify_selected(mouse, index, serial, unit, current.active_sector)?;
    if read_recovery(mouse, index, unit, current.requested_sector)?.as_ref() != Some(current) {
        return Err("The Logitech onboard profile changed before the flash write".into());
    }
    verify_selected(mouse, index, serial, unit, current.active_sector)?;
    write_and_verify(
        mouse,
        index,
        current.sector,
        (&current.revision, target),
        &backup,
        |mouse| verify_selected(mouse, index, serial, unit, current.active_sector),
    )
}

fn write_and_verify(
    mouse: &mut Mouse,
    index: u8,
    sector: u16,
    (original, target): (&Sector, &Sector),
    backup: &Path,
    verify: impl Fn(&mut Mouse) -> Result<(), String>,
) -> Result<(), String> {
    let write = write_sector(sector, target, |function, payload| {
        mouse.request(index, function, payload).map(|_| ())
    });
    let readback = (|| {
        verify(mouse)?;
        let data = read_sector(mouse, index, sector)?;
        verify(mouse)?;
        Ok::<Sector, String>(data)
    })();
    confirm_write(write, readback, original, target).map_err(|error| {
        format!(
            "{error}. Original Logitech profile backup at {}",
            backup.display()
        )
    })
}

pub(super) fn read_active_dpi_stage(
    mouse: &mut Mouse,
    index: u8,
    profile: &MouseOnboardSettings,
) -> Result<Option<u8>, String> {
    let stage = mouse.request(index, GET_ACTIVE_PROFILE_RESOLUTION, &[])?[0];
    Ok(
        (mouse.active_profile(index)? == profile.sector && populated_stage(&profile.values, stage))
            .then_some(stage),
    )
}

pub(super) fn select_dpi_stage(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    unit: &str,
    profile: &MouseOnboardSettings,
    expected: u8,
    target: u8,
) -> Result<(), String> {
    if profile.unit_id != unit {
        return Err("The loaded Logitech profile belongs to a different unit".into());
    }
    run_dpi_stage_selection(&profile.values, expected, target, |function, params| {
        if function == GET_ACTIVE_PROFILE_RESOLUTION {
            // Validate the active user directory entry and complete saved
            // profile before and after the runtime command.
            let live = read_recovery(mouse, index, unit, None)?
                .ok_or("The Logitech active onboard profile is unavailable")?;
            if live.sector != profile.sector || live.revision != profile.revision {
                return Err("The Logitech active onboard profile changed".into());
            }
            if !live.values.as_ref().is_some_and(|values| {
                populated_stage(values, expected) && populated_stage(values, target)
            }) {
                return Err("The requested Logitech onboard DPI stage is unavailable".into());
            }
            verify_selected(mouse, index, serial, unit, profile.sector)?;
        }
        mouse.request(index, function, params)
    })
}

fn populated_stage(profile: &MouseOnboardValues, stage: u8) -> bool {
    profile
        .stages
        .get(usize::from(stage))
        .is_some_and(Option::is_some)
}

fn run_dpi_stage_selection(
    profile: &MouseOnboardValues,
    expected: u8,
    target: u8,
    mut request: impl FnMut(u8, &[u8]) -> Result<super::Payload, String>,
) -> Result<(), String> {
    if !populated_stage(profile, expected) || !populated_stage(profile, target) {
        return Err("The requested Logitech onboard DPI stage is unavailable".into());
    }
    if request(GET_ACTIVE_PROFILE_RESOLUTION, &[])?[0] != expected {
        return Err("The Logitech active DPI stage changed before selection".into());
    }
    if expected == target {
        return Ok(());
    }
    let acknowledged = request(SET_ACTIVE_PROFILE_RESOLUTION, &[target]);
    match request(GET_ACTIVE_PROFILE_RESOLUTION, &[]) {
        Ok(actual) if actual[0] == target => Ok(()),
        Ok(_) => Err("The Logitech mouse did not confirm the requested DPI stage".into()),
        Err(read_error) => Err(match acknowledged {
            Ok(_) => format!("Could not verify the active Logitech DPI stage: {read_error}"),
            Err(write_error) => format!(
                "The Logitech DPI stage write was unconfirmed: {write_error}. Readback: {read_error}"
            ),
        }),
    }
}
fn verify_selected(
    mouse: &mut Mouse,
    index: u8,
    serial: &UsbSerial,
    unit: &str,
    sector: u16,
) -> Result<(), String> {
    verify_registered(mouse, serial, unit)?;
    if mouse.identity()?.model_pid != SUPERLIGHT_2_USB
        || !mouse_onboard(mouse, index)?
        || mouse.active_profile(index)? != sector
    {
        return Err("The Logitech mouse or active onboard profile changed".into());
    }
    Ok(())
}

fn user_profile(
    mouse: &mut Mouse,
    index: u8,
    target: Option<u16>,
) -> Result<Option<UserProfile>, String> {
    if mouse.identity()?.model_pid != SUPERLIGHT_2_USB || !mouse_onboard(mouse, index)? {
        return Ok(None);
    }
    let description = mouse.request(index, PROFILE_DESCRIPTION, &[])?;
    if !format7_directory(&description) {
        return Ok(None);
    }
    let active_sector = mouse.active_profile(index)?;
    let entries = mouse.directory_entries(index, USER_DIRECTORY, &description)?;
    Ok(entries
        .as_deref()
        .and_then(|entries| resolve_user_profile(&description, entries, active_sector, target)))
}

fn format7_directory(description: &super::Payload) -> bool {
    description[0] == 1 && description[1] == 7 && usize::from(word(description, 7)) == SIZE
}

fn resolve_user_profile(
    description: &super::Payload,
    entries: &[ProfileDirectoryEntry],
    active_sector: u16,
    target: Option<u16>,
) -> Option<UserProfile> {
    let sector = target.unwrap_or(active_sector);
    let enabled = entries
        .iter()
        .any(|entry| entry.sector == sector && entry.enabled);
    let explicit_user_slot = target.is_some() && sector <= u16::from(description[3]);
    ((1..u16::from(description[6])).contains(&sector) && (enabled || explicit_user_slot)).then(
        || UserProfile {
            sector,
            active_sector,
            enabled,
            buttons: ProfileButtons {
                count: description[5],
                g_shift: description[9] & 3 == 2,
                multiple_profiles: entries.iter().filter(|entry| entry.enabled).count() > 1,
                macro_storage: macros::format_supported(description),
            },
        },
    )
}

fn read_sector(mouse: &mut Mouse, index: u8, sector: u16) -> Result<Sector, String> {
    mouse
        .read_profile_bytes(index, sector, SIZE, SIZE, Vec::new())?
        .try_into()
        .map_err(|_| "The Logitech onboard profile sector was incomplete".into())
}

fn backup_directory() -> Result<PathBuf, String> {
    let root = env::var_os("LOCALAPPDATA")
        .ok_or("Windows local application data is unavailable for the Logitech profile backup")?;
    Ok(PathBuf::from(root)
        .join("SPM")
        .join("mouse-profile-backups"))
}

fn backup_prefix(unit: &str, sector: u16) -> String {
    format!("superlight2-{unit}-sector-{sector:04X}-")
}

fn read_backup_file(path: &Path) -> Option<Sector> {
    let mut bytes = Vec::with_capacity(SIZE + 1);
    fs::File::open(path)
        .ok()?
        .take((SIZE + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    bytes.try_into().ok()
}

fn preserve_backup(unit: &str, sector: u16, original: &Sector) -> Result<PathBuf, String> {
    let root = backup_directory()?;
    let make = || {
        fs::create_dir_all(&root)?;
        let mut file = tempfile::Builder::new()
            .prefix(&backup_prefix(unit, sector))
            .suffix(".bin")
            .tempfile_in(&root)?;
        file.write_all(original)?;
        file.as_file().sync_all()?;
        let (file, path) = file.keep()?;
        // Flush the final file name and bytes before starting any device write.
        file.sync_all()?;
        Ok::<PathBuf, std::io::Error>(path)
    };
    make().map_err(|error| format!("Could not preserve the original Logitech profile: {error}"))
}

fn write_sector(
    sector: u16,
    data: &Sector,
    mut request: impl FnMut(u8, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    // 0x8100 functions 6–8, verified for this model by OpenMouse.
    // Solaar's framing announces the exact byte count; the last HID report pads its 15 bytes.
    let [sector_hi, sector_lo] = sector.to_be_bytes();
    request(WRITE_ADDRESS, &[sector_hi, sector_lo, 0, 0, 0, SIZE as u8])?;
    for chunk in data.chunks(16) {
        request(WRITE_DATA, chunk)?;
    }
    request(WRITE_END, &[])
}

fn confirm_write(
    write: Result<(), String>,
    readback: Result<Sector, String>,
    original: &Sector,
    target: &Sector,
) -> Result<(), String> {
    match readback {
        Ok(data) if &data == target && checked_profile_content(&data).is_some() => Ok(()),
        Ok(data) if &data == original => Err(format!(
            "The original Logitech profile is still stored ({})",
            write
                .err()
                .as_deref()
                .unwrap_or("the mouse acknowledged the write")
        )),
        Ok(_) => {
            Err("The Logitech profile differs from both the original and the requested data".into())
        }
        Err(error) => Err(format!(
            "The saved Logitech profile could not be verified: {error}"
        )),
    }
}

fn stored_ranges(sensor_ranges: &[MouseDpiRange]) -> Vec<MouseDpiRange> {
    let mut result: Vec<MouseDpiRange> = Vec::new();
    // Capture-proven format 7 storage grid, intersected with both live sensor axes.
    for value in (100..=32_000).step_by(50) {
        if !sensor_ranges.iter().any(|range| range.contains(value)) {
            continue;
        }
        if let Some(last) = result.last_mut()
            && last.max + 50 == value
        {
            last.max = value;
        } else {
            result.push(MouseDpiRange {
                min: value,
                max: value,
                step: 50,
            });
        }
    }
    result
}

fn decode_sector(data: &Sector, buttons: ProfileButtons) -> Option<MouseOnboardValues> {
    let content = checked_profile_content(data)?;
    let mut stages = [None; STAGES];
    for (record, stage) in content[DPI_START..DPI_START + STAGES * DPI_STAGE_SIZE]
        .as_chunks::<DPI_STAGE_SIZE>()
        .0
        .iter()
        .zip(&mut stages)
    {
        if record == &[0; DPI_STAGE_SIZE] || record == &[0xff; DPI_STAGE_SIZE] {
            continue;
        }
        let x = u16::from_le_bytes([record[0], record[1]]);
        let y = u16::from_le_bytes([record[2], record[3]]);
        let lift_off = MouseLiftOff::decode(record[4])?;
        if !(100..=SUPERLIGHT_2_MAX_DPI).contains(&x) || !(100..=SUPERLIGHT_2_MAX_DPI).contains(&y)
        {
            return None;
        }
        *stage = Some(MouseSensorValue {
            x,
            y: Some(y),
            lift_off: Some(lift_off),
        });
    }
    if !stages.iter().any(Option::is_some) {
        return None;
    }
    Some(MouseOnboardValues {
        name: stored_profile_name(content),
        stages,
        default_stage: content[2],
        shift_stage: content[3],
        wireless_hz: *REPORT_RATES_HZ.get(usize::from(content[0]))?,
        wired_hz: *REPORT_RATES_HZ.get(usize::from(content[1]))?,
        angle_snapping: match content[ANGLE_SNAPPING] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        bunny_hopping_ms: match content[BUNNY_HOPPING] {
            0 | 10..=100 => Some(u16::from(content[BUNNY_HOPPING]) * 10),
            _ => None,
        },
        power_save_s: stored_timeout(content, POWER_SAVE_TIMEOUT),
        power_off_s: stored_timeout(content, POWER_OFF_TIMEOUT),
        buttons: ButtonAssignments::decode(content, buttons.count, buttons.g_shift),
    })
}

fn encode_sector(
    current: &MouseOnboardSettings,
    target: &MouseOnboardValues,
) -> Result<Option<Sector>, String> {
    let before = &current.values;
    if before == target {
        return Ok(None);
    }
    let changed_slots =
        before.stages.map(|stage| stage.is_some()) != target.stages.map(|stage| stage.is_some());
    if changed_slots {
        let enabled = target.stages.iter().filter(|stage| stage.is_some()).count();
        if enabled == 0 || target.stages[..enabled].iter().any(Option::is_none) {
            return Err("Enable at least the first Logitech DPI stage and leave no gaps".into());
        }
    }
    let mut data = current.revision;
    if before.name != target.name {
        let (Some(_), Some(name)) = (&before.name, target.name.as_deref()) else {
            return Err("The Logitech profile name is unavailable".into());
        };
        if !MouseOnboardValues::valid_name(name) {
            return Err(
                "Use a profile name that fits in 23 UTF-16 units without control characters".into(),
            );
        }
        let bytes = &mut data[PROFILE_NAME_OFFSET..PROFILE_NAME_OFFSET + PROFILE_NAME_BYTES];
        bytes.fill(0);
        for (pair, unit) in bytes
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(name.encode_utf16())
        {
            *pair = unit.to_le_bytes();
        }
    }
    for (offset, old, new) in [
        (2, before.default_stage, target.default_stage),
        (3, before.shift_stage, target.shift_stage),
    ] {
        let selected = target
            .stages
            .get(usize::from(new))
            .is_some_and(Option::is_some);
        if !selected && (old != new || changed_slots) {
            return Err(
                "The default and shift selectors must point to enabled Logitech DPI stages".into(),
            );
        }
        data[offset] = new;
    }
    for (stage, (old, new)) in before.stages.into_iter().zip(target.stages).enumerate() {
        if old == new {
            continue;
        }
        let offset = DPI_START + stage * DPI_STAGE_SIZE;
        let record = if let Some(new) = new {
            let y = new
                .y
                .ok_or("A stored Logitech DPI stage requires its Y axis")?;
            let lod = new
                .lift_off
                .ok_or("A stored Logitech DPI stage requires a lift-off level")?;
            if old.map(|value| value.x) != Some(new.x)
                && !current.x_ranges.iter().any(|range| range.contains(new.x))
                || old.and_then(|value| value.y) != Some(y)
                    && !current.y_ranges.iter().any(|range| range.contains(y))
            {
                return Err(
                    "The requested DPI is outside the Logitech profile and sensor range".into(),
                );
            }
            let [x_low, x_high] = new.x.to_le_bytes();
            let [y_low, y_high] = y.to_le_bytes();
            [x_low, x_high, y_low, y_high, lod as u8]
        } else {
            [0; DPI_STAGE_SIZE]
        };
        data[offset..offset + DPI_STAGE_SIZE].copy_from_slice(&record);
    }
    for (offset, old, new, rates) in [
        (
            0,
            before.wireless_hz,
            target.wireless_hz,
            &current.wireless_rates,
        ),
        (1, before.wired_hz, target.wired_hz, &current.wired_rates),
    ] {
        if old != new {
            let code = REPORT_RATES_HZ
                .iter()
                .position(|&hz| rates.contains(&new) && hz == new)
                .ok_or("The requested rate is unavailable for that Logitech connection")?;
            data[offset] = code as u8;
        }
    }
    if before.angle_snapping != target.angle_snapping {
        let (Some(_), Some(enabled)) = (before.angle_snapping, target.angle_snapping) else {
            return Err("The Logitech profile does not support editing angle snapping".into());
        };
        data[ANGLE_SNAPPING] = u8::from(enabled);
    }
    if before.bunny_hopping_ms != target.bunny_hopping_ms {
        let (Some(_), Some(ms)) = (before.bunny_hopping_ms, target.bunny_hopping_ms) else {
            return Err("The Logitech profile does not support editing Bunny Hopping".into());
        };
        if ms != 0 && (!(100..=1000).contains(&ms) || !ms.is_multiple_of(10)) {
            return Err("Bunny Hopping requires Off or 100–1000 ms in steps of 10 ms".into());
        }
        data[BUNNY_HOPPING] = (ms / 10) as u8;
    }
    for (offset, old, new) in [
        (POWER_SAVE_TIMEOUT, before.power_save_s, target.power_save_s),
        (POWER_OFF_TIMEOUT, before.power_off_s, target.power_off_s),
    ] {
        if old != new {
            let (Some(_), Some(seconds @ 1..=0xfffe)) = (old, new) else {
                return Err(
                    "The Logitech power timer requires a supported nonzero duration".into(),
                );
            };
            data[offset..offset + 2].copy_from_slice(&seconds.to_le_bytes());
        }
    }
    if before.buttons != target.buttons {
        let (Some(stored), Some(draft)) = (&before.buttons, &target.buttons) else {
            return Err("The Logitech profile button assignments are unavailable".into());
        };
        if !current.macro_storage && draft.draft_macros().next().is_some() {
            return Err("The Logitech mouse does not support storing this macro format".into());
        }
        stored.write_changes(draft, &mut data[..CRC_OFFSET], current.multiple_profiles)?;
    }
    let crc = profile_crc(&data[..CRC_OFFSET]).to_be_bytes();
    data[CRC_OFFSET..].copy_from_slice(&crc);
    Ok(Some(data))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::time::Duration;

    pub(crate) fn fixture() -> MouseOnboardSettings {
        let mut data = [0xa5; SIZE];
        data[..14].copy_from_slice(&[6, 3, 0, 1, 0x20, 3, 0x20, 3, 1, 0xb0, 4, 0xb0, 4, 2]);
        data[14..29].fill(0);
        data[ANGLE_SNAPPING] = 0;
        data[BUNNY_HOPPING] = 0;
        data[CRC_OFFSET..].copy_from_slice(&[0x7f, 0x95]);
        let ranges = vec![MouseDpiRange {
            min: 100,
            max: 32_000,
            step: 50,
        }];
        MouseOnboardSettings {
            sector: 3,
            values: decode_sector(&data, ProfileButtons::default()).unwrap(),
            x_ranges: ranges.clone(),
            y_ranges: ranges,
            wireless_rates: vec![1000, 8000],
            wired_rates: vec![500, 1000],
            multiple_profiles: false,
            macro_storage: false,
            saved_macros: BTreeMap::new(),
            revision: data,
            unit_id: "1234ABCD".into(),
            requested_sector: None,
        }
    }

    fn recovery_fixture() -> MouseProfileRecoverySnapshot {
        let current = fixture();
        MouseProfileRecoverySnapshot {
            sector: current.sector,
            active_sector: current.sector,
            requested_sector: None,
            values: Some(current.values),
            unit_id: current.unit_id,
            revision: current.revision,
            buttons: ProfileButtons::default(),
        }
    }

    fn directory_fixture(entries: &[[u8; 4]]) -> (super::super::Payload, Sector) {
        let mut description: super::super::Payload = Default::default();
        description[0] = 1;
        description[1] = 7;
        description[3] = 5;
        description[6] = 16;
        description[7..9].copy_from_slice(&(SIZE as u16).to_be_bytes());
        let mut directory = [0xff; SIZE];
        for (entry, bytes) in entries.iter().zip(directory.as_chunks_mut::<4>().0) {
            *bytes = *entry;
        }
        let checksum = profile_crc(&directory[..CRC_OFFSET]).to_be_bytes();
        directory[CRC_OFFSET..].copy_from_slice(&checksum);
        (description, directory)
    }

    #[test]
    fn enables_an_unlisted_user_slot_and_leaves_existing_entries_intact() {
        let (description, directory) = directory_fixture(&[[0, 1, 1, 0xff], [0, 4, 0, 0xff]]);
        let enabled = set_directory_slot_enabled(&description, &directory, 1, 2, true).unwrap();
        assert_eq!(&enabled[..8], &directory[..8]);
        assert_eq!(&enabled[8..12], &[0, 2, 1, 0xff]);
        assert_eq!(&enabled[12..CRC_OFFSET], &directory[12..CRC_OFFSET]);
        let entries =
            decode_profile_directory(checked_profile_content(&enabled).unwrap(), 5, 16).unwrap();
        assert_eq!(super::super::selectable_sectors(&entries), Some(vec![1, 2]));
        assert_eq!(
            set_directory_slot_enabled(&description, &enabled, 1, 2, true).unwrap(),
            enabled
        );
    }

    #[test]
    fn enabling_a_listed_slot_only_changes_its_flag_and_the_checksum() {
        let (description, directory) = directory_fixture(&[[0, 1, 1, 0xff], [0, 3, 0, 0x37]]);
        let enabled = set_directory_slot_enabled(&description, &directory, 1, 3, true).unwrap();
        assert_eq!(&enabled[..6], &directory[..6]);
        assert_eq!(enabled[6], 1);
        assert_eq!(&enabled[7..CRC_OFFSET], &directory[7..CRC_OFFSET]);
        assert!(checked_profile_content(&enabled).is_some());
        assert!(set_directory_slot_enabled(&description, &directory, 1, 2, true).is_err());
        assert_eq!(
            set_directory_slot_enabled(&description, &enabled, 1, 3, false).unwrap(),
            directory
        );
        assert!(set_directory_slot_enabled(&description, &enabled, 3, 3, false).is_err());
    }

    #[test]
    fn enabling_rejects_bad_checksums_unknown_tails_and_unverified_active_slots() {
        let (description, directory) = directory_fixture(&[[0, 1, 1, 0xff]]);
        for (active, target) in [(1, 0), (1, 6), (1, 0x101), (3, 2)] {
            assert!(
                set_directory_slot_enabled(&description, &directory, active, target, true).is_err()
            );
        }
        let mut corrupt = directory;
        corrupt[70] ^= 0x01;
        assert!(set_directory_slot_enabled(&description, &corrupt, 1, 2, true).is_err());
        let checksum = profile_crc(&corrupt[..CRC_OFFSET]).to_be_bytes();
        corrupt[CRC_OFFSET..].copy_from_slice(&checksum);
        assert!(set_directory_slot_enabled(&description, &corrupt, 1, 2, true).is_err());
    }

    #[test]
    fn a_pinned_user_profile_addresses_its_own_sector_without_activating_it() {
        let mut description: super::super::Payload = Default::default();
        description[3] = 3;
        description[6] = 4;
        let entries = [
            ProfileDirectoryEntry {
                sector: 1,
                enabled: true,
            },
            ProfileDirectoryEntry {
                sector: 2,
                enabled: true,
            },
            ProfileDirectoryEntry {
                sector: 3,
                enabled: false,
            },
        ];
        let following = resolve_user_profile(&description, &entries, 1, None).unwrap();
        assert_eq!((following.sector, following.active_sector), (1, 1));
        let pinned = resolve_user_profile(&description, &entries, 1, Some(2)).unwrap();
        assert_eq!((pinned.sector, pinned.active_sector), (2, 1));
        let stored = resolve_user_profile(&description, &entries, 1, Some(3)).unwrap();
        assert_eq!(
            (stored.sector, stored.active_sector, stored.enabled),
            (3, 1, false)
        );
        assert!(resolve_user_profile(&description, &entries, 3, None).is_none());
        for invalid in [0, 4, 0x101] {
            assert!(resolve_user_profile(&description, &entries, 1, Some(invalid)).is_none());
        }

        let mut requests = Vec::new();
        write_sector(pinned.sector, &fixture().revision, |function, payload| {
            requests.push((function, payload.to_vec()));
            Ok(())
        })
        .unwrap();
        assert_eq!(requests.first().unwrap().1[..2], [0, 2]);
        assert!(
            requests
                .iter()
                .all(|(function, _)| matches!(*function, WRITE_ADDRESS | WRITE_DATA | WRITE_END))
        );
    }

    #[test]
    fn dpi_stage_selection_rejects_stale_and_unpopulated_indices_before_writing() {
        let profile = fixture().values;
        for (expected, target) in [(0, 3), (3, 0), (0, 255)] {
            assert!(
                run_dpi_stage_selection(&profile, expected, target, |_, _| {
                    panic!("an unavailable stage must not reach transport")
                })
                .is_err()
            );
        }
        let mut calls = Vec::new();
        assert!(
            run_dpi_stage_selection(&profile, 0, 1, |function, params| {
                assert!(params.is_empty());
                calls.push(function);
                let mut answer = [0; super::super::REPORT_LEN - 4];
                answer[0] = 1;
                Ok(answer)
            })
            .is_err()
        );
        assert_eq!(calls, [GET_ACTIVE_PROFILE_RESOLUTION]);
        calls.clear();
        run_dpi_stage_selection(&profile, 1, 1, |function, _| {
            calls.push(function);
            let mut answer = [0; super::super::REPORT_LEN - 4];
            answer[0] = 1;
            Ok(answer)
        })
        .unwrap();
        assert_eq!(calls, [GET_ACTIVE_PROFILE_RESOLUTION]);
    }

    #[test]
    fn dpi_stage_selection_verifies_readback_and_writes_only_once() {
        let profile = fixture().values;
        for actual in [0, 1] {
            let mut calls = Vec::new();
            let result = run_dpi_stage_selection(&profile, 0, 1, |function, params| {
                calls.push((function, params.to_vec()));
                if function == SET_ACTIVE_PROFILE_RESOLUTION {
                    return Err("missing response".into());
                }
                let mut answer = [0; super::super::REPORT_LEN - 4];
                if calls.len() == 3 {
                    answer[0] = actual;
                }
                Ok(answer)
            });
            assert_eq!(result.is_ok(), actual == 1);
            assert_eq!(
                calls,
                [
                    (GET_ACTIVE_PROFILE_RESOLUTION, vec![]),
                    (SET_ACTIVE_PROFILE_RESOLUTION, vec![1]),
                    (GET_ACTIVE_PROFILE_RESOLUTION, vec![]),
                ]
            );
        }
    }
    #[test]
    fn lists_existing_backups_for_the_registered_unit_and_active_slot() {
        let current = recovery_fixture();
        let directory = tempfile::tempdir().unwrap();
        let prefix = backup_prefix(&current.unit_id, current.sector);
        let mut newer = current.revision;
        newer[0] = 3;
        let crc = profile_crc(&newer[..CRC_OFFSET]).to_be_bytes();
        newer[CRC_OFFSET..].copy_from_slice(&crc);
        for (name, data, seconds) in [
            (format!("{prefix}old.bin"), current.revision.to_vec(), 100),
            (format!("{prefix}new.bin"), newer.to_vec(), 101),
            (format!("{prefix}truncated.bin"), newer[..100].to_vec(), 102),
            (
                format!("{prefix}tooLarge.bin"),
                [newer.as_slice(), &[0]].concat(),
                103,
            ),
            (format!("{prefix}badCRC.bin"), vec![0; SIZE], 104),
            (
                format!("{}other.bin", backup_prefix("ABCD1234", current.sector)),
                newer.to_vec(),
                105,
            ),
            (
                format!(
                    "{}other.bin",
                    backup_prefix(&current.unit_id, current.sector + 1)
                ),
                newer.to_vec(),
                106,
            ),
        ] {
            let mut file = fs::File::create(directory.path().join(name)).unwrap();
            file.write_all(&data).unwrap();
            file.set_times(
                fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
            )
            .unwrap();
        }
        let backups = current.load_backups_in(directory.path()).unwrap();
        assert_eq!(backups.len(), 2);
        assert_eq!(backups[0].revision, newer);
        assert_eq!(backups[0].values.wireless_hz, 1000);
        assert!(backups[1].matches_current(&current));
        assert!(
            current
                .load_backups_in(&directory.path().join("missing"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn recovery_accepts_a_corrupt_current_sector_but_rejects_stale_or_foreign_targets() {
        let mut current = recovery_fixture();
        let mut backup = MouseProfileBackup {
            modified: None,
            values: current.values.take().unwrap(),
            unit_id: current.unit_id.clone(),
            sector: current.sector,
            revision: current.revision,
        };
        current.revision[12] ^= 1;
        assert!(checked_profile_content(&current.revision).is_none());
        let target = restore_target(&current, &current, &backup).unwrap();
        assert_eq!(target, &backup.revision);
        let mut simulated_flash = Vec::new();
        let result = write_sector(current.sector, target, |function, bytes| {
            if function == WRITE_DATA {
                simulated_flash.extend(bytes);
            }
            Ok(())
        });
        let readback = simulated_flash.try_into().unwrap();
        assert!(confirm_write(result, Ok(readback), &current.revision, target).is_ok());
        let mut stale = current.clone();
        stale.revision[42] ^= 1;
        assert!(restore_target(&stale, &current, &backup).is_err());
        backup.unit_id = "ABCD1234".into();
        assert!(restore_target(&current, &current, &backup).is_err());
        backup.unit_id.clone_from(&current.unit_id);
        backup.sector += 1;
        assert!(restore_target(&current, &current, &backup).is_err());
        backup.sector = current.sector;
        backup.revision[7] ^= 1;
        assert!(restore_target(&current, &current, &backup).is_err());
    }

    fn changed(profile: &MouseOnboardSettings) -> MouseOnboardValues {
        let mut target = profile.values.clone();
        target.stages[0] = Some(MouseSensorValue {
            x: 850,
            y: Some(1100),
            lift_off: Some(MouseLiftOff::High),
        });
        target.default_stage = 1;
        target.wireless_hz = 1000;
        target.angle_snapping = Some(true);
        target.bunny_hopping_ms = Some(200);
        target
    }

    #[test]
    fn format_seven_changes_only_requested_bytes_and_crc() {
        let original = fixture();
        let target = changed(&original);
        let encoded = encode_sector(&original, &target).unwrap().unwrap();
        assert_eq!(&encoded[..9], &[3, 3, 1, 1, 0x52, 3, 0x4c, 4, 3]);
        assert_eq!(&encoded[CRC_OFFSET..], &[0x4f, 0x50]);
        for offset in 9..CRC_OFFSET {
            match offset {
                ANGLE_SNAPPING => assert_eq!(encoded[offset], 1),
                BUNNY_HOPPING => assert_eq!(encoded[offset], 20),
                _ => assert_eq!(encoded[offset], original.revision[offset], "{offset:#04x}"),
            }
        }
        assert_eq!(
            decode_sector(&encoded, ProfileButtons::default()),
            Some(target)
        );
        assert!(
            encode_sector(&original, &original.values)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn name_and_timers_round_trip_without_touching_other_settings() {
        let current = fixture();
        let mut target = current.values.clone();
        target.name = Some("Precisión 🎯".to_owned());
        target.power_save_s = Some(90);
        target.power_off_s = Some(360);
        let encoded = encode_sector(&current, &target).unwrap().unwrap();
        assert_eq!(
            &encoded[POWER_SAVE_TIMEOUT..POWER_OFF_TIMEOUT + 2],
            &[90, 0, 104, 1]
        );
        assert_eq!(
            &encoded[..POWER_SAVE_TIMEOUT],
            &current.revision[..POWER_SAVE_TIMEOUT]
        );
        assert_eq!(
            &encoded[POWER_OFF_TIMEOUT + 2..PROFILE_NAME_OFFSET],
            &current.revision[POWER_OFF_TIMEOUT + 2..PROFILE_NAME_OFFSET],
        );
        assert_eq!(
            &encoded[PROFILE_NAME_OFFSET + PROFILE_NAME_BYTES..CRC_OFFSET],
            &current.revision[PROFILE_NAME_OFFSET + PROFILE_NAME_BYTES..CRC_OFFSET],
        );
        assert_eq!(
            decode_sector(&encoded, ProfileButtons::default()),
            Some(target.clone())
        );
        target.name = Some(String::new());
        let encoded = encode_sector(&current, &target).unwrap().unwrap();
        assert_eq!(
            decode_sector(&encoded, ProfileButtons::default()),
            Some(target.clone())
        );
        target.name = Some("🎯".repeat(12));
        assert!(encode_sector(&current, &target).is_err());
        target.name = current.values.name.clone();
        target.power_off_s = Some(u16::MAX);
        assert!(encode_sector(&current, &target).is_err());
    }

    #[test]
    fn button_draft_uses_the_same_crc_and_sector_revision_as_performance_changes() {
        use super::super::onboard_buttons::{ButtonAction, ButtonLayer};

        let geometry = ProfileButtons {
            count: 5,
            g_shift: true,
            multiple_profiles: false,
            macro_storage: false,
        };
        let mut current = fixture();
        current.revision[0x30..0x34].copy_from_slice(&[0x80, 1, 0, 1]);
        let checksum = profile_crc(&current.revision[..CRC_OFFSET]).to_be_bytes();
        current.revision[CRC_OFFSET..].copy_from_slice(&checksum);
        current.values = decode_sector(&current.revision, geometry).unwrap();
        let mut target = current.values.clone();
        target.wireless_hz = 1000;
        target
            .buttons
            .as_mut()
            .unwrap()
            .set(ButtonLayer::Primary, 3, ButtonAction::CycleDpi)
            .unwrap();
        let encoded = encode_sector(&current, &target).unwrap().unwrap();
        assert_eq!(encoded[0], 3);
        assert_eq!(&encoded[0x3c..0x40], &[0x90, 5, 0, 0]);
        assert_eq!(&encoded[1..0x3c], &current.revision[1..0x3c]);
        assert_eq!(
            &encoded[0x40..CRC_OFFSET],
            &current.revision[0x40..CRC_OFFSET]
        );
        assert_eq!(decode_sector(&encoded, geometry), Some(target));
    }

    #[test]
    fn profile_controls_render_in_their_desktop_sections() {
        use crate::{
            language::Language,
            mouse_profile_editor::{MouseSection, ProfileDrafts},
        };
        use eframe::egui;

        let mut profile = fixture();
        profile.values.buttons = ButtonAssignments::decode(&profile.revision, 5, true);
        for language in [Language::English, Language::Spanish] {
            let mut drafts = ProfileDrafts::default();
            for section in MouseSection::PERFORMANCE
                .into_iter()
                .chain([MouseSection::Buttons])
            {
                let context = egui::Context::default();
                let mut output = context.run_ui(Default::default(), |ui| {
                    drafts.show(ui, language, &profile, true, section, &mut None);
                });
                output.textures_delta.clear();
                let labels: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|clip| match &clip.shape {
                        egui::Shape::Text(text) => Some(text.galley.text()),
                        _ => None,
                    })
                    .collect();
                let expected: &[&str] = match section {
                    MouseSection::Buttons => &[
                        language.text("Button assignments", "Asignaciones de botones"),
                        language.text("Choose a physical button", "Elige un botón físico"),
                        "G-Shift",
                    ],
                    MouseSection::Sensitivity => &[
                        language.text("Profile name", "Nombre del perfil"),
                        language.text("DPI stages", "Niveles de DPI"),
                    ],
                    MouseSection::Polling => &[section.label(language), "LIGHTSPEED"],
                    MouseSection::Tracking => &[section.label(language), "Bunny Hopping"],
                    MouseSection::Power => &[
                        language.text("Power saving after", "Ahorro de energía tras"),
                        language.text("Power off after", "Apagado tras"),
                    ],
                };
                for label in expected {
                    assert!(labels.contains(label), "Missing {label}");
                }
                assert!(!drafts.pending(&profile), "Rendering changed the draft");
            }
        }
    }

    #[test]
    fn desktop_review_combines_performance_and_button_drafts_for_the_selected_slot() {
        use crate::{
            language::Language,
            mouse_profile_editor::{MouseSection, ProfileDrafts},
            peripherals::{ButtonAction, ButtonLayer, MouseEdit},
        };
        use eframe::egui;

        let mut profile = fixture();
        profile.revision[0x30..0x3c]
            .copy_from_slice(&[0x80, 1, 0, 1, 0x80, 1, 0, 2, 0x80, 1, 0, 4]);
        profile.values.buttons = ButtonAssignments::decode(&profile.revision, 3, false);
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .rev()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        for language in Language::ALL {
            let mut drafts = ProfileDrafts::default();
            let context = egui::Context::default();
            let slots = std::cell::RefCell::new((Vec::new(), Vec::new()));
            let fresh_reading = std::cell::Cell::new(true);
            let mut render = |section, events| {
                let mut edit = None;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 475.0),
                    )),
                    events,
                    ..Default::default()
                };
                let mut output = context.run_ui(input, |ui| {
                    if fresh_reading.get() {
                        edit = drafts.actions(ui, language, &profile, true, false);
                        drafts.show(ui, language, &profile, true, section, &mut None);
                    } else {
                        drafts.unavailable_actions(ui, language, profile.sector);
                    }
                });
                output.textures_delta.clear();
                *slots.borrow_mut() = (
                    drafts.slots_with_drafts(false),
                    drafts.slots_with_drafts(true),
                );
                (output, edit)
            };

            let polling = MouseSection::Polling;
            for discard_while_unavailable in [true, false] {
                let (initial, _) = render(polling, Vec::new());
                render(polling, click(&initial, "8000 Hz"));
                let (choices, _) = render(polling, Vec::new());
                let (_, edit) = render(polling, click(&choices, "1000 Hz"));
                assert!(edit.is_none());
                assert_eq!(*slots.borrow(), (vec![3], Vec::new()));

                if discard_while_unavailable {
                    fresh_reading.set(false);
                    let (pending, _) = render(polling, Vec::new());
                    let (_, edit) = render(
                        polling,
                        click(&pending, language.text("Discard", "Descartar")),
                    );
                    assert!(edit.is_none());
                    assert_eq!(*slots.borrow(), (Vec::new(), Vec::new()));
                    fresh_reading.set(true);
                }
            }

            let buttons = MouseSection::Buttons;
            let (initial, _) = render(buttons, Vec::new());
            let (right, _) = render(
                buttons,
                click(
                    &initial,
                    language.text("Right button · Right click", "Botón derecho · Clic derecho"),
                ),
            );
            render(
                buttons,
                click(&right, language.text("Right click", "Clic derecho")),
            );
            let (choices, _) = render(buttons, Vec::new());
            let (_, edit) = render(
                buttons,
                click(
                    &choices,
                    language.text("Keyboard shortcut", "Atajo de teclado"),
                ),
            );
            assert!(edit.is_none());
            assert_eq!(*slots.borrow(), (vec![3], vec![3]));

            let (pending, _) = render(buttons, Vec::new());
            render(buttons, click(&pending, "A"));
            let (choices, _) = render(buttons, Vec::new());
            render(
                buttons,
                click(
                    &choices,
                    language.text("Search by name", "Buscar por nombre"),
                ),
            );
            let (filtered, _) = render(buttons, vec![egui::Event::Text("F13".into())]);
            let (_, edit) = render(buttons, click(&filtered, "F13"));
            assert!(edit.is_none());

            let (pending, _) = render(buttons, Vec::new());
            let (wheel, _) = render(
                buttons,
                click(
                    &pending,
                    language.text("Wheel click · Middle click", "Clic de rueda · Clic central"),
                ),
            );
            render(
                buttons,
                click(&wheel, language.text("Middle click", "Clic central")),
            );
            let (choices, _) = render(buttons, Vec::new());
            render(
                buttons,
                click(
                    &choices,
                    language.text("Search by name", "Buscar por nombre"),
                ),
            );
            let (filtered, edit) = render(
                buttons,
                vec![egui::Event::Text(language.text("disab", "desact").into())],
            );
            assert!(edit.is_none());
            assert!(!filtered.shapes.iter().any(|clip| {
                matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == language.text("Keyboard shortcut", "Atajo de teclado"))
            }));
            let (_, edit) = render(
                buttons,
                click(&filtered, language.text("Disabled", "Desactivado")),
            );
            assert!(edit.is_none());

            fresh_reading.set(false);
            let review_button = language.text("Review changes…", "Revisar cambios…");
            let save_button = language.text("Save to slot 3", "Guardar en ranura 3");
            let (pending, _) = render(buttons, Vec::new());
            let (_, edit) = render(buttons, click(&pending, review_button));
            assert!(edit.is_none());
            let (review, edit) = render(buttons, Vec::new());
            assert!(edit.is_none());
            let labels: Vec<_> = review
                .shapes
                .iter()
                .filter_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            for label in [
                language.text("Review profile changes", "Revisar cambios del perfil"),
                language.text("Original value", "Valor original"),
                "LIGHTSPEED",
                "8000 Hz",
                "1000 Hz",
                language.text(
                    "Right button · Primary layer",
                    "Botón derecho · Capa principal",
                ),
                language.text(
                    "Wheel click · Primary layer",
                    "Clic de rueda · Capa principal",
                ),
                language.text("Disabled", "Desactivado"),
                "F13",
            ] {
                assert!(labels.contains(&label), "Review is missing {label}");
            }
            let (_, read_only) = render(buttons, click(&review, save_button));
            assert!(read_only.is_none());
            assert_eq!(*slots.borrow(), (vec![3], vec![3]));

            fresh_reading.set(true);
            let (review, _) = render(buttons, Vec::new());
            let (_, edit) = render(buttons, click(&review, save_button));
            let mut target = profile.values.clone();
            target.wireless_hz = 1000;
            target
                .buttons
                .as_mut()
                .unwrap()
                .set(
                    ButtonLayer::Primary,
                    1,
                    ButtonAction::Keyboard {
                        key: 0x68,
                        modifiers: 0,
                    },
                )
                .unwrap();
            target
                .buttons
                .as_mut()
                .unwrap()
                .set(ButtonLayer::Primary, 2, ButtonAction::Disabled)
                .unwrap();
            let encoded = encode_sector(&profile, &target).unwrap().unwrap();
            assert_eq!(encoded[0x38..0x3c], [0x80, 0, 0, 0]);
            assert_eq!(
                edit,
                Some(MouseEdit::Onboard {
                    expected: Box::new(profile.clone()),
                    target: target.clone(),
                })
            );
            assert!(drafts.section_has_draft(&profile, MouseSection::Polling));
            assert!(drafts.section_has_draft(&profile, MouseSection::Buttons));
            assert!(!drafts.section_has_draft(&profile, MouseSection::Sensitivity));
            let mut verified = profile.clone();
            verified.values = target;
            drafts.reconcile(&verified);
            assert!(drafts.slots_with_drafts(false).is_empty());
            assert!(drafts.slots_with_drafts(true).is_empty());
        }
    }

    #[test]
    fn desktop_reads_saved_macros_and_stages_new_ones_before_saving() {
        use crate::{
            language::Language,
            mouse_profile_editor::{MouseSection, ProfileDrafts},
            peripherals::{ButtonLayer, MacroChord, MouseEdit},
        };
        use eframe::egui;

        let mut profile = fixture();
        let reference = [0, 7, 0, 0];
        profile.revision[0x30..0x34].copy_from_slice(&reference);
        profile.macro_storage = true;
        profile.values.buttons = ButtonAssignments::decode(&profile.revision, 5, false);
        profile
            .saved_macros
            .insert(reference, vec![MacroStep::Pause(120)]);
        let title = "Secuencia de la macro guardada";
        let mut drafts = ProfileDrafts::default();
        let ctx = egui::Context::default();
        ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.0);
        let mut render = |events| {
            let mut edit = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(740.0, 500.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    drafts.show(
                        ui,
                        Language::Spanish,
                        &profile,
                        true,
                        MouseSection::Buttons,
                        &mut None,
                    );
                    edit = drafts.actions(ui, Language::Spanish, &profile, true, false);
                },
            );
            output.textures_delta.clear();
            (output, edit)
        };
        let (initial, _) = render(Vec::new());
        let position = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|clip| match &clip.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
        };
        let click = |output: &egui::FullOutput, label| {
            let pos = position(output, label).unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        render(click(&initial, title));
        let (opened, _) = render(Vec::new());
        assert!(position(&opened, "1. Esperar · 120 ms").is_some());
        assert!(position(&opened, "Guardar en el ratón").is_none());
        assert!(render(click(&opened, "Crear macro…")).1.is_none());
        let (editor, _) = render(Vec::new());
        assert!(position(&editor, "Macro integrada").is_some());
        assert!(render(click(&editor, "Añadir paso")).1.is_none());
        let (two_steps, _) = render(Vec::new());
        assert!(position(&two_steps, "2. A").is_some());
        assert!(render(click(&two_steps, "A")).1.is_none());
        let (key_menu, _) = render(Vec::new());
        assert!(render(click(&key_menu, "Esc")).1.is_none());
        let (edited, _) = render(Vec::new());
        assert!(position(&edited, "2. Esc").is_some());
        assert!(render(click(&edited, "Subir")).1.is_none());
        let (editor, _) = render(Vec::new());
        assert!(position(&editor, "1. Esc").is_some());
        assert!(
            render(click(&editor, "Añadir al borrador del perfil"))
                .1
                .is_none()
        );
        let (staged, _) = render(Vec::new());
        let (_, edit) = render(click(&staged, "Guardar en el ratón"));
        let Some(MouseEdit::Onboard { expected, target }) = edit else {
            panic!("The macro must save through the selected profile");
        };
        assert_eq!(expected.sector, profile.sector);
        let buttons = target.buttons.unwrap();
        assert_eq!(buttons.bindings(ButtonLayer::Primary)[0].raw, reference);
        assert_eq!(
            buttons.draft_macro(ButtonLayer::Primary, 0),
            Some(
                [
                    MacroChord {
                        key: 0x29,
                        modifiers: 0,
                        delay_ms: 0
                    },
                    MacroChord {
                        key: 4,
                        modifiers: 0,
                        delay_ms: 0
                    },
                ]
                .as_slice()
            ),
        );
    }

    #[test]
    fn desktop_stage_menu_selects_a_saved_stage_without_changing_the_profile() {
        use crate::{
            language::Language,
            mouse_profile_editor::active_dpi,
            peripherals::{MouseEdit, MouseSettings},
            settings_search::SettingsAnchor,
        };
        use eframe::egui;

        let profile = fixture();
        let mut settings = MouseSettings {
            onboard: true,
            active_dpi_stage: Some(0),
            profile_recovery: Some(Box::new(recovery_fixture())),
            ..Default::default()
        };
        let click = |output: &egui::FullOutput, label: &str| {
            let pos = output
                .shapes
                .iter()
                .find_map(|clip| match &clip.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        for language in [Language::English, Language::Spanish] {
            let context = egui::Context::default();
            let render = |settings: &MouseSettings, events| {
                let mut edit = None;
                let mut anchor = Some(SettingsAnchor::MouseActiveDpi);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520.0, 475.0),
                    )),
                    events,
                    ..Default::default()
                };
                let mut output = context.run_ui(input, |ui| {
                    edit = active_dpi(ui, language, settings, &profile, true, &mut anchor);
                });
                output.textures_delta.clear();
                assert!(anchor.is_none());
                (output, edit)
            };
            settings.profile_recovery.as_mut().unwrap().active_sector = profile.sector;
            let (initial, edit) = render(&settings, Vec::new());
            assert!(edit.is_none());
            let button = language.text("Use saved stage", "Usar nivel guardado");
            let (_, edit) = render(&settings, click(&initial, button));
            assert!(edit.is_none());
            let (opened, _) = render(&settings, Vec::new());
            let stage = language.text("Stage 2 · 1200 DPI", "Nivel 2 · 1200 DPI");
            let (_, edit) = render(&settings, click(&opened, stage));
            assert_eq!(
                edit,
                Some(MouseEdit::DpiStage {
                    expected: Box::new(profile.clone()),
                    expected_stage: 0,
                    target_stage: 1,
                })
            );
            settings.profile_recovery.as_mut().unwrap().active_sector = 1;
            let (inactive, edit) = render(&settings, Vec::new());
            assert!(edit.is_none());
            let contains = |output: &egui::FullOutput, label| {
                output.shapes.iter().any(|clip| {
                    matches!(&clip.shape, egui::Shape::Text(text) if text.galley.text() == label)
                })
            };
            assert!(contains(
                &inactive,
                language.text("Active slot 1", "Ranura activa 1"),
            ));
            assert!(!contains(&inactive, button));
            let follow = language.text(
                "Follow the active profile to switch between its saved stages.",
                "Sigue el perfil activo para cambiar entre sus niveles guardados.",
            );
            assert!(contains(&inactive, follow));
            settings.profile_recovery.as_mut().unwrap().active_sector = 0x101;
            let (factory, edit) = render(&settings, Vec::new());
            assert!(edit.is_none());
            assert!(contains(
                &factory,
                language.text("Factory profile 1", "Perfil de fábrica 1"),
            ));
            assert!(!contains(&factory, button));
            assert!(!contains(&factory, follow));
        }
    }

    #[test]
    fn refuses_unsupported_edits_and_preserves_a_legacy_axis() {
        let mut original = fixture();
        let mut target = original.values.clone();
        target.wired_hz = 8000;
        assert!(encode_sector(&original, &target).is_err());
        target = original.values.clone();
        target.shift_stage = 4;
        assert!(encode_sector(&original, &target).is_err());
        target = original.values.clone();
        target.stages[2] = target.stages[1];
        target.stages[1] = None;
        assert!(encode_sector(&original, &target).is_err());
        target = original.values.clone();
        target.stages[1] = None;
        assert!(encode_sector(&original, &target).is_err());
        target.shift_stage = 0;
        let encoded = encode_sector(&original, &target).unwrap().unwrap();
        assert_eq!(&encoded[9..14], &[0; 5]);
        assert_eq!(
            decode_sector(&encoded, ProfileButtons::default()),
            Some(target)
        );
        original.revision[4] = 0x21; // 801 DPI from older profile data.
        let crc = profile_crc(&original.revision[..CRC_OFFSET]).to_be_bytes();
        original.revision[CRC_OFFSET..].copy_from_slice(&crc);
        original.values = decode_sector(&original.revision, ProfileButtons::default()).unwrap();
        target = original.values.clone();
        target.stages[0].as_mut().unwrap().lift_off = Some(MouseLiftOff::High);
        let encoded = encode_sector(&original, &target).unwrap().unwrap();
        assert_eq!(&encoded[4..6], &[0x21, 3]);
    }

    #[test]
    fn sends_exact_sector_length_and_stops_before_end_if_data_fails() {
        let original = fixture();
        let mut commands = Vec::new();
        write_sector(3, &original.revision, |function, bytes| {
            commands.push((function, bytes.to_vec()));
            Ok(())
        })
        .unwrap();
        assert_eq!(commands[0], (6, vec![0, 3, 0, 0, 0, 255]));
        assert_eq!(
            commands[1..17].iter().map(|(f, _)| *f).collect::<Vec<_>>(),
            vec![7; 16]
        );
        assert_eq!(commands[16].1.len(), 15);
        assert_eq!(
            commands[1..17]
                .iter()
                .flat_map(|(_, data)| data.iter().copied())
                .collect::<Vec<_>>(),
            original.revision,
        );
        assert_eq!(commands[17], (8, vec![]));
        let mut sent = Vec::new();
        let failed = write_sector(3, &original.revision, |function, _| {
            sent.push(function);
            if sent.len() == 4 {
                Err("Disconnected".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(sent, vec![6, 7, 7, 7]);
        assert_eq!(failed, Err("Disconnected".into()));
    }

    #[test]
    fn checks_full_readback_even_after_a_missing_acknowledgment() {
        let original = fixture();
        let target = encode_sector(&original, &changed(&original))
            .unwrap()
            .unwrap();
        assert!(
            confirm_write(
                Err("timeout".into()),
                Ok(target),
                &original.revision,
                &target
            )
            .is_ok()
        );
        assert!(
            confirm_write(Ok(()), Ok(original.revision), &original.revision, &target)
                .unwrap_err()
                .contains("still stored")
        );
        let mut corrupt = target;
        corrupt[0x40] ^= 1;
        assert!(confirm_write(Ok(()), Ok(corrupt), &original.revision, &target).is_err());
        assert!(decode_sector(&corrupt, ProfileButtons::default()).is_none());
        assert!(
            confirm_write(
                Ok(()),
                Err("Disconnected".into()),
                &original.revision,
                &target
            )
            .is_err()
        );
    }
}

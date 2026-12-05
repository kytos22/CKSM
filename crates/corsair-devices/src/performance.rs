use super::{
    Device, Error, GameModeActuation, Identity, KeyboardId, Region, is_stored_flash_tap_key,
};
use corsair_hid::{Native, Transport};
use corsair_protocol::{Read, rate_hz};
use serde::Serialize;
use std::{
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PerformanceStatus {
    pub polling_hz: u16,
    pub hardware_mode: bool,
    pub game_mode: bool,
    pub win_lock: bool,
    pub shortcut_mask: u32,
    pub game_polling_hz: u16,
    pub game_polling_override: bool,
    pub max_polling_hz: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameModeSettings {
    pub lighting_override: bool,
    pub lighting_color: [u8; 3],
    pub brightness_tenths_percent: u16,
    pub win_lock_override: bool,
    pub switch_animation: bool,
    pub actuation_override: bool,
    pub actuation: Option<GameModeActuation>,
    pub flash_tap_override: FlashTapStatus,
    pub flash_tap_color: [u8; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GameLighting {
    Profile,
    Fixed {
        rgb: [u8; 3],
        brightness_tenths_percent: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GameModeChange {
    LightingOverride(bool),
    LightingColor([u8; 3]),
    Brightness(u16),
    WinLockOverride(bool),
    SwitchAnimation(bool),
    ActuationOverride(bool),
    FlashTapOverride(bool),
    FlashTapPriority(FlashTapPriority),
    FlashTapColor([u8; 3]),
    FlashTapKey { index: usize, key: u8 },
}

struct GameModeEdit {
    property: Read,
    expected: u32,
    value: u32,
    other_key: Option<(Read, u8)>,
}

impl GameModeSettings {
    pub fn overrides(self) -> Self {
        Self {
            actuation: None,
            ..self
        }
    }

    pub fn override_change_count(self, proposed: Self) -> Result<usize, Error> {
        self.plan_overrides(proposed).map(|edits| edits.len())
    }

    fn plan_overrides(mut self, proposed: Self) -> Result<Vec<GameModeEdit>, Error> {
        let mut edits = Vec::new();
        let current_keys = self.flash_tap_override.keys;
        let proposed_keys = proposed.flash_tap_override.keys;
        let key_order = if proposed_keys[0] == current_keys[1] {
            [1, 0]
        } else {
            [0, 1]
        };
        for index in key_order {
            if proposed_keys[index] != current_keys[index] {
                let key = proposed_keys[index];
                edits.push(self.plan(GameModeChange::FlashTapKey { index, key })?);
                self.flash_tap_override.keys[index] = key;
            }
        }
        for change in [
            GameModeChange::LightingColor(proposed.lighting_color),
            GameModeChange::Brightness(proposed.brightness_tenths_percent),
            GameModeChange::FlashTapPriority(proposed.flash_tap_override.priority),
            GameModeChange::FlashTapColor(proposed.flash_tap_color),
            GameModeChange::LightingOverride(proposed.lighting_override),
            GameModeChange::WinLockOverride(proposed.win_lock_override),
            GameModeChange::SwitchAnimation(proposed.switch_animation),
            GameModeChange::ActuationOverride(proposed.actuation_override),
            GameModeChange::FlashTapOverride(proposed.flash_tap_override.enabled),
        ] {
            // Legacy values may be readable even when firmware rejects explicitly setting them.
            if change == GameModeChange::Brightness(self.brightness_tenths_percent) {
                continue;
            }
            let edit = self.plan(change)?;
            if edit.expected != edit.value {
                edits.push(edit);
            }
        }
        Ok(edits)
    }

    fn verify_edit(self, change: GameModeChange, edit: &GameModeEdit) -> Result<(), Error> {
        let observed = self
            .plan(change)
            .map_err(|_| Error::PerformanceUnverified)?;
        if observed.expected != edit.value || observed.other_key != edit.other_key {
            return Err(Error::PerformanceUnverified);
        }
        Ok(())
    }

    fn plan(self, change: GameModeChange) -> Result<GameModeEdit, Error> {
        fn raw_color([red, green, blue]: [u8; 3]) -> u32 {
            u32::from_le_bytes([blue, green, red, 0])
        }
        let switch =
            |property, expected, requested| (property, u32::from(expected), u32::from(requested));
        let mut other_key = None;
        let (property, expected, value) = match change {
            GameModeChange::LightingOverride(value) => {
                switch(Read::GameLightingOverride, self.lighting_override, value)
            }
            GameModeChange::LightingColor(value) => (
                Read::GameLightingColor,
                raw_color(self.lighting_color),
                raw_color(value),
            ),
            GameModeChange::Brightness(value) => {
                if value > 1000 || !value.is_multiple_of(10) {
                    return Err(corsair_protocol::Error::InvalidGameModeSetting(
                        Read::GameBrightness,
                        u32::from(value),
                    )
                    .into());
                }
                (
                    Read::GameBrightness,
                    u32::from(self.brightness_tenths_percent),
                    u32::from(value),
                )
            }
            GameModeChange::WinLockOverride(value) => {
                switch(Read::GameWinLockOverride, self.win_lock_override, value)
            }
            GameModeChange::SwitchAnimation(value) => {
                switch(Read::GameSwitchAnimation, self.switch_animation, value)
            }
            GameModeChange::ActuationOverride(value) => {
                switch(Read::GameActuationOverride, self.actuation_override, value)
            }
            GameModeChange::FlashTapOverride(value) => switch(
                Read::GameFlashTapOverride,
                self.flash_tap_override.enabled,
                value,
            ),
            GameModeChange::FlashTapPriority(value) => (
                Read::GameFlashTapPriority,
                self.flash_tap_override.priority.code(),
                value.code(),
            ),
            GameModeChange::FlashTapColor(value) => (
                Read::GameFlashTapColor,
                raw_color(self.flash_tap_color),
                raw_color(value),
            ),
            GameModeChange::FlashTapKey { index, key } => {
                let properties = [Read::GameFlashTapKeyOne, Read::GameFlashTapKeyTwo];
                let keys = self.flash_tap_override.keys;
                if index >= keys.len() || !is_stored_flash_tap_key(key) || key == keys[1 - index] {
                    return Err(Error::StoredFlashTapProposal);
                }
                other_key = Some((properties[1 - index], keys[1 - index]));
                (properties[index], u32::from(keys[index]), u32::from(key))
            }
        };
        Ok(GameModeEdit {
            property,
            expected,
            value,
            other_key,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlashTapPriority {
    Neutral,
    LastKey,
    FirstKey,
}

impl FlashTapPriority {
    fn code(self) -> u32 {
        match self {
            Self::Neutral => 0,
            Self::LastKey => 1,
            Self::FirstKey => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FlashTapStatus {
    pub enabled: bool,
    pub keys: [u8; 2],
    pub priority: FlashTapPriority,
}

impl FlashTapStatus {
    pub(super) fn from_properties(
        enabled: bool,
        priority: u32,
        keys: [u32; 2],
    ) -> Result<Self, Error> {
        let priority = match priority {
            0 => FlashTapPriority::Neutral,
            1 => FlashTapPriority::LastKey,
            2 => FlashTapPriority::FirstKey,
            _ => return Err(Error::FlashTapValue),
        };
        let [one, two] = keys.map(|code| u8::try_from(code).map_err(|_| Error::FlashTapValue));
        Ok(Self {
            enabled,
            keys: [one?, two?],
            priority,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PerformanceChange {
    PollingRate(u16),
    GamePollingRate(u16),
    GamePollingOverride(bool),
    GameMode(bool),
    WinLock(bool),
    ShortcutLock(bool),
}

impl PerformanceStatus {
    pub fn windows_only_mask(self) -> bool {
        self.shortcut_mask == 1
    }

    pub fn known_shortcut_mask(self) -> bool {
        self.shortcut_mask != 0 && self.shortcut_mask & !super::STORED_SHORTCUT_MASK == 0
    }

    pub fn active_polling_hz(self) -> u16 {
        if self.game_mode && self.game_polling_override {
            self.game_polling_hz
        } else {
            self.polling_hz
        }
    }

    fn can_reenumerate(self, requested: Self, change: PerformanceChange) -> bool {
        self.active_polling_hz() != requested.active_polling_hz()
            || matches!(change, PerformanceChange::PollingRate(_))
            || matches!(change, PerformanceChange::GameMode(_)) && self.game_polling_override
            || matches!(change, PerformanceChange::GamePollingOverride(_)) && self.game_mode
    }

    fn after_change(self, change: PerformanceChange) -> Result<Self, Error> {
        if !self.hardware_mode {
            return Err(Error::PerformanceMode);
        }
        let mut requested = self;
        match change {
            PerformanceChange::PollingRate(hz) | PerformanceChange::GamePollingRate(hz)
                if hz > self.max_polling_hz =>
            {
                return Err(Error::PerformanceRateLimit(self.max_polling_hz));
            }
            PerformanceChange::PollingRate(hz) => requested.polling_hz = hz,
            PerformanceChange::GamePollingRate(hz) => requested.game_polling_hz = hz,
            PerformanceChange::GamePollingOverride(enabled) => {
                requested.game_polling_override = enabled
            }
            PerformanceChange::GameMode(enabled) => requested.game_mode = enabled,
            PerformanceChange::WinLock(enabled) | PerformanceChange::ShortcutLock(enabled) => {
                if self.game_mode {
                    return Err(Error::PerformanceGameMode);
                }
                if matches!(change, PerformanceChange::WinLock(_)) && !self.windows_only_mask() {
                    return Err(Error::PerformanceShortcutMask);
                }
                if matches!(change, PerformanceChange::ShortcutLock(_))
                    && !self.known_shortcut_mask()
                {
                    return Err(Error::PerformanceUnknownShortcuts);
                }
                requested.win_lock = enabled;
            }
        }
        Ok(requested)
    }
}

impl<T: Transport> Device<T> {
    fn check_game_mode_write_target(&mut self) -> Result<(), Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::PerformanceMode);
        }
        Ok(())
    }

    fn game_mode_edit_matches(&mut self, edit: &GameModeEdit, value: u32) -> Result<bool, Error> {
        let mask = match edit.property {
            Read::GameBrightness => 0xffff,
            Read::GameLightingColor | Read::GameFlashTapColor => 0xff_ffff,
            _ => u32::MAX,
        };
        if self.session.read(edit.property)?.value() & mask != value {
            return Ok(false);
        }
        if let Some((property, expected)) = edit.other_key {
            return Ok(self.session.read(property)?.value() == u32::from(expected));
        }
        Ok(true)
    }

    fn apply_game_mode_setting(&mut self, edit: &GameModeEdit) -> Result<(), Error> {
        self.check_game_mode_write_target()?;
        if !self.game_mode_edit_matches(edit, edit.expected)? {
            return Err(Error::PerformanceChanged);
        }
        if edit.expected != edit.value {
            self.session
                .set_game_mode_setting(edit.property, edit.value)?;
        }
        Ok(())
    }

    fn apply_game_mode_overrides(
        &mut self,
        expected: GameModeSettings,
        edits: &[GameModeEdit],
    ) -> Result<(), Error> {
        self.check_game_mode_write_target()?;
        if self.game_mode_overrides()? != expected.overrides() {
            return Err(Error::PerformanceChanged);
        }
        for edit in edits {
            self.apply_game_mode_setting(edit)?;
        }
        Ok(())
    }

    pub fn game_mode_settings(&mut self) -> Result<GameModeSettings, Error> {
        let mut settings = self.game_mode_overrides()?;
        settings.actuation = self.game_mode_actuation().ok();
        Ok(settings)
    }

    pub fn game_actuation_override(&mut self) -> Result<bool, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        Ok(self.session.read(Read::GameActuationOverride)?.boolean()?)
    }

    pub fn game_lighting(&mut self) -> Result<GameLighting, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        if !self.session.read(Read::GameLightingOverride)?.boolean()? {
            return Ok(GameLighting::Profile);
        }
        Ok(GameLighting::Fixed {
            rgb: self.game_lighting_color()?,
            brightness_tenths_percent: self.game_lighting_brightness()?,
        })
    }

    fn game_lighting_color(&mut self) -> Result<[u8; 3], Error> {
        let value = self.session.read(Read::GameLightingColor)?.value();
        let [blue, green, red, _] = value.to_le_bytes();
        Ok([red, green, blue])
    }

    fn game_lighting_brightness(&mut self) -> Result<u16, Error> {
        let brightness = self.session.read(Read::GameBrightness)?.value() & 0xffff;
        if brightness > 1000 {
            return Err(Error::Brightness(brightness));
        }
        Ok(brightness as u16)
    }

    fn game_mode_overrides(&mut self) -> Result<GameModeSettings, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        let brightness_tenths_percent = self.game_lighting_brightness()?;
        let lighting_override = self.session.read(Read::GameLightingOverride)?.boolean()?;
        let lighting_color = self.game_lighting_color()?;
        let win_lock_override = self.session.read(Read::GameWinLockOverride)?.boolean()?;
        let switch_animation = self.session.read(Read::GameSwitchAnimation)?.boolean()?;
        let actuation_override = self.game_actuation_override()?;
        let flash_tap_override = FlashTapStatus::from_properties(
            self.session.read(Read::GameFlashTapOverride)?.boolean()?,
            self.session.read(Read::GameFlashTapPriority)?.value(),
            [
                self.session.read(Read::GameFlashTapKeyOne)?.value(),
                self.session.read(Read::GameFlashTapKeyTwo)?.value(),
            ],
        )?;
        let flash_tap_color = self.session.read(Read::GameFlashTapColor)?.value();
        let [blue, green, red, _] = flash_tap_color.to_le_bytes();
        Ok(GameModeSettings {
            lighting_override,
            lighting_color,
            brightness_tenths_percent,
            win_lock_override,
            switch_animation,
            actuation_override,
            actuation: None,
            flash_tap_override,
            flash_tap_color: [red, green, blue],
        })
    }

    pub fn flash_tap_status(&mut self) -> Result<FlashTapStatus, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        let enabled = self.session.read(Read::FlashTapState)?.boolean()?;
        let priority = self.session.read(Read::FlashTapPriority)?.value();
        let first = self.session.read(Read::FlashTapKeyOne)?.value();
        let second = self.session.read(Read::FlashTapKeyTwo)?.value();
        FlashTapStatus::from_properties(enabled, priority, [first, second])
    }

    pub fn performance_status(&mut self) -> Result<PerformanceStatus, Error> {
        self.require_firmware()?;
        if self.identity.region != Region::Iso {
            return Err(Error::PerformanceRegion(self.identity.region));
        }
        Ok(PerformanceStatus {
            polling_hz: self.polling_rate()?,
            hardware_mode: self.session.read(Read::DeviceMode)?.value() == 1,
            game_mode: self.session.read(Read::GameMode)?.boolean()?,
            win_lock: self.session.read(Read::WinLock)?.boolean()?,
            shortcut_mask: self.session.read(Read::ShortcutMask)?.value(),
            game_polling_hz: self.read_polling_property(Read::GamePollingRate)?,
            game_polling_override: self.session.read(Read::GamePollingOverride)?.boolean()?,
            max_polling_hz: self.read_polling_property(Read::MaxPollingRate)?,
        })
    }

    fn read_polling_property(&mut self, property: Read) -> Result<u16, Error> {
        Ok(rate_hz(self.session.read(property)?.value() & 0xffff)?)
    }

    fn write_performance_change(
        &mut self,
        change: PerformanceChange,
    ) -> Result<(), corsair_protocol::Error> {
        match change {
            PerformanceChange::PollingRate(hz) => self.session.set_polling_rate(hz),
            PerformanceChange::GamePollingRate(hz) => self.session.set_game_polling_rate(hz),
            PerformanceChange::GamePollingOverride(enabled) => {
                self.session.set_game_polling_override(enabled)
            }
            PerformanceChange::GameMode(enabled) => self.session.set_game_mode(enabled),
            PerformanceChange::WinLock(enabled) | PerformanceChange::ShortcutLock(enabled) => {
                self.session.set_win_lock(enabled)
            }
        }
    }
}

impl Device<Native> {
    pub fn save_game_mode_overrides(
        key: &KeyboardId,
        expected: GameModeSettings,
        proposed: GameModeSettings,
    ) -> Result<(Identity, GameModeSettings), Error> {
        let edits = expected.plan_overrides(proposed)?;
        let (mut device, path) = Self::connect_with_path(Some(key))?;
        let identity = device.identity().clone();
        device.apply_game_mode_overrides(expected, &edits)?;
        drop(device);

        let (mut device, new_path) = Self::connect_with_path(Some(key))?;
        if new_path != path || device.identity() != &identity {
            return Err(Error::PerformanceDeviceChanged);
        }
        device.check_game_mode_write_target()?;
        let actual = device.game_mode_settings()?;
        if actual.overrides() != proposed.overrides() {
            return Err(Error::PerformanceUnverified);
        }
        Ok((identity, actual))
    }

    pub fn change_game_mode_settings(
        key: &KeyboardId,
        expected: GameModeSettings,
        change: GameModeChange,
    ) -> Result<(Identity, GameModeSettings), Error> {
        let edit = expected.plan(change)?;
        let (mut device, path) = Self::connect_with_path(Some(key))?;
        let identity = device.identity().clone();
        device.apply_game_mode_setting(&edit)?;
        drop(device);

        let (mut device, new_path) = Self::connect_with_path(Some(key))?;
        if new_path != path || device.identity() != &identity {
            return Err(Error::PerformanceDeviceChanged);
        }
        device.check_game_mode_write_target()?;
        let actual = device.game_mode_settings()?;
        actual.verify_edit(change, &edit)?;
        Ok((identity, actual))
    }

    pub fn change_performance(
        key: &KeyboardId,
        expected: PerformanceStatus,
        change: PerformanceChange,
    ) -> Result<(Identity, PerformanceStatus), Error> {
        let (mut device, path) = Self::connect_with_path(Some(key))?;
        let identity = device.identity().clone();
        if device.performance_status()? != expected {
            return Err(Error::PerformanceChanged);
        }
        let requested = expected.after_change(change)?;
        if requested == expected {
            return Ok((identity, expected));
        }
        match device.write_performance_change(change) {
            Ok(()) => {}
            Err(corsair_protocol::Error::Hid(error)) => {
                tracing::debug!(%error, "Performance write lost its HID session");
            }
            Err(error) => return Err(error.into()),
        }
        drop(device);

        // A polling change resets the USB connection. Always verify on a fresh handle.
        let deadline = Instant::now() + Duration::from_secs(8);
        if expected.can_reenumerate(requested, change) {
            thread::sleep(Duration::from_millis(2200));
        }
        loop {
            match Self::connect_with_path(Some(key)) {
                Ok((mut device, new_path)) => {
                    if new_path != path || device.identity() != &identity {
                        return Err(Error::PerformanceDeviceChanged);
                    }
                    if let Ok(actual) = device.performance_status()
                        && actual == requested
                    {
                        return Ok((identity, actual));
                    }
                }
                Err(error @ Error::Conflict(_)) => return Err(error),
                Err(_) => {}
            }
            if Instant::now() >= deadline {
                return Err(Error::PerformanceUnverified);
            }
            thread::sleep(Duration::from_millis(150));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use corsair_protocol::{Report, Session};
    use std::collections::VecDeque;

    fn game_settings() -> GameModeSettings {
        GameModeSettings {
            lighting_override: false,
            lighting_color: [1, 2, 3],
            brightness_tenths_percent: 1000,
            win_lock_override: true,
            switch_animation: true,
            actuation_override: false,
            actuation: None,
            flash_tap_override: FlashTapStatus {
                enabled: false,
                keys: [4, 7],
                priority: FlashTapPriority::LastKey,
            },
            flash_tap_color: [4, 5, 6],
        }
    }

    struct GameModeScript(VecDeque<(Report, u32)>);

    impl Transport for GameModeScript {
        fn exchange(
            &mut self,
            request: &[u8],
            reply: &mut [u8],
            _: Duration,
        ) -> Result<(), corsair_hid::Error> {
            let (expected, value) = self.0.pop_front().expect("unexpected Game Mode request");
            assert_eq!(request, expected);
            reply[2] = request[2];
            reply[4..8].copy_from_slice(&value.to_le_bytes());
            Ok(())
        }
    }

    fn game_device(requests: impl IntoIterator<Item = (Report, u32)>) -> Device<GameModeScript> {
        Device {
            session: Session::new(GameModeScript(requests.into_iter().collect())),
            identity: Identity {
                vid: crate::VID,
                pid: crate::PID,
                firmware: crate::KNOWN_FIRMWARE,
                region: Region::Iso,
            },
        }
    }

    #[test]
    fn reads_fixed_game_lighting_only_when_the_override_is_enabled() {
        let mut profile = game_device([(Read::GameLightingOverride.report(), 0)]);
        assert_eq!(profile.game_lighting().unwrap(), GameLighting::Profile);

        let mut game = game_device([
            (Read::GameLightingOverride.report(), 1),
            (Read::GameLightingColor.report(), 0x1269d4),
            (Read::GameBrightness.report(), 725),
        ]);
        assert_eq!(
            game.game_lighting().unwrap(),
            GameLighting::Fixed {
                rgb: [0x12, 0x69, 0xd4],
                brightness_tenths_percent: 725,
            }
        );
    }

    #[test]
    fn game_override_batch_checks_the_baseline_and_moves_flash_tap_keys_in_order() {
        let expected = game_settings();
        let mut proposed = expected;
        proposed.flash_tap_override.keys = [7, 8];
        proposed.brightness_tenths_percent = 800;
        proposed.lighting_override = true;
        let edits = expected.plan_overrides(proposed).unwrap();

        let initial_reads = [
            (Read::DeviceMode, 1),
            (Read::GameBrightness, 1000),
            (Read::GameLightingOverride, 0),
            (Read::GameLightingColor, 0x010203),
            (Read::GameWinLockOverride, 1),
            (Read::GameSwitchAnimation, 1),
            (Read::GameActuationOverride, 0),
            (Read::GameFlashTapOverride, 0),
            (Read::GameFlashTapPriority, 1),
            (Read::GameFlashTapKeyOne, 4),
            (Read::GameFlashTapKeyTwo, 7),
            (Read::GameFlashTapColor, 0x040506),
        ];
        let read = |(property, value): (Read, u32)| (property.report(), value);
        let write = |property: u16, value: u32| {
            let mut report = [0; corsair_protocol::REPORT_BYTES];
            report[..3].copy_from_slice(&[0, 8, 1]);
            report[3..5].copy_from_slice(&property.to_le_bytes());
            report[5..9].copy_from_slice(&value.to_le_bytes());
            (report, 0)
        };
        let mut stale = game_device(initial_reads.into_iter().map(read));
        let changed_elsewhere = GameModeSettings {
            switch_animation: false,
            ..expected
        };
        assert!(matches!(
            stale.apply_game_mode_overrides(changed_elsewhere, &edits),
            Err(Error::PerformanceChanged)
        ));

        let mut device = game_device(initial_reads.into_iter().map(read).chain([
            read((Read::DeviceMode, 1)),
            read((Read::GameFlashTapKeyTwo, 7)),
            read((Read::GameFlashTapKeyOne, 4)),
            write(0x104, 8),
            read((Read::DeviceMode, 1)),
            read((Read::GameFlashTapKeyOne, 4)),
            read((Read::GameFlashTapKeyTwo, 8)),
            write(0x103, 7),
            read((Read::DeviceMode, 1)),
            read((Read::GameBrightness, 1000)),
            write(0xEA, 800),
            read((Read::DeviceMode, 1)),
            read((Read::GameLightingOverride, 0)),
            write(0xE3, 1),
        ]));
        device.apply_game_mode_overrides(expected, &edits).unwrap();

        proposed.flash_tap_override.keys = [7, 4];
        assert!(matches!(
            expected.plan_overrides(proposed),
            Err(Error::StoredFlashTapProposal)
        ));
    }

    #[test]
    fn game_flash_tap_checks_both_keys_and_only_writes_the_selected_key() {
        let change = GameModeChange::FlashTapKey { index: 1, key: 5 };
        let edit = game_settings().plan(change).unwrap();
        let mut write = [0; corsair_protocol::REPORT_BYTES];
        write[..6].copy_from_slice(&[0, 8, 1, 4, 1, 5]);
        let checks = [
            (Read::DeviceMode.report(), 1),
            (Read::GameFlashTapKeyTwo.report(), 7),
        ];
        let mut device = game_device(
            checks
                .into_iter()
                .chain([(Read::GameFlashTapKeyOne.report(), 4), (write, 0)]),
        );
        device.apply_game_mode_setting(&edit).unwrap();

        let mut stale = game_device(
            checks
                .into_iter()
                .chain([(Read::GameFlashTapKeyOne.report(), 8)]),
        );
        assert!(matches!(
            stale.apply_game_mode_setting(&edit),
            Err(Error::PerformanceChanged)
        ));
        assert!(matches!(
            game_settings().plan(GameModeChange::FlashTapKey { index: 1, key: 4 }),
            Err(Error::StoredFlashTapProposal)
        ));
    }

    #[test]
    fn game_mode_readback_requires_the_requested_value_and_preserved_pair() {
        let change = GameModeChange::FlashTapKey { index: 1, key: 5 };
        let old = game_settings();
        let edit = old.plan(change).unwrap();
        assert!(matches!(
            old.verify_edit(change, &edit),
            Err(Error::PerformanceUnverified)
        ));
        for (pair, matches) in [([4, 5], true), ([8, 5], false), ([5, 5], false)] {
            let mut observed = old;
            observed.flash_tap_override.keys = pair;
            assert_eq!(observed.verify_edit(change, &edit).is_ok(), matches);
        }
    }

    #[test]
    fn game_mode_rejects_fractional_brightness_and_nonhardware_mode_before_writing() {
        assert!(
            game_settings()
                .plan(GameModeChange::Brightness(995))
                .is_err()
        );
        let edit = game_settings()
            .plan(GameModeChange::Brightness(990))
            .unwrap();
        let mut device = game_device([(Read::DeviceMode.report(), 2)]);
        assert!(matches!(
            device.apply_game_mode_setting(&edit),
            Err(Error::PerformanceMode)
        ));
    }

    #[test]
    fn rejects_lock_writes_that_would_affect_other_shortcuts_or_game_mode() {
        let initial = PerformanceStatus {
            polling_hz: 1000,
            hardware_mode: true,
            game_mode: false,
            win_lock: false,
            shortcut_mask: 1,
            game_polling_hz: 4000,
            game_polling_override: true,
            max_polling_hz: 8000,
        };
        assert_eq!(
            initial
                .after_change(PerformanceChange::GameMode(true))
                .unwrap(),
            PerformanceStatus {
                game_mode: true,
                ..initial
            },
        );
        assert_eq!(
            initial
                .after_change(PerformanceChange::WinLock(true))
                .unwrap(),
            PerformanceStatus {
                win_lock: true,
                ..initial
            },
        );
        assert!(matches!(
            PerformanceStatus {
                shortcut_mask: 3,
                ..initial
            }
            .after_change(PerformanceChange::WinLock(true)),
            Err(Error::PerformanceShortcutMask),
        ));
        let configured = PerformanceStatus {
            shortcut_mask: 5,
            ..initial
        };
        assert_eq!(
            configured
                .after_change(PerformanceChange::ShortcutLock(true))
                .unwrap(),
            PerformanceStatus {
                win_lock: true,
                ..configured
            },
        );
        for shortcut_mask in [0, 0x10, 0x11] {
            assert!(matches!(
                PerformanceStatus {
                    shortcut_mask,
                    ..initial
                }
                .after_change(PerformanceChange::ShortcutLock(true)),
                Err(Error::PerformanceUnknownShortcuts),
            ));
        }
        assert!(matches!(
            PerformanceStatus {
                game_mode: true,
                ..initial
            }
            .after_change(PerformanceChange::WinLock(true)),
            Err(Error::PerformanceGameMode),
        ));
        assert!(matches!(
            PerformanceStatus {
                hardware_mode: false,
                ..initial
            }
            .after_change(PerformanceChange::PollingRate(8000)),
            Err(Error::PerformanceMode),
        ));
    }

    #[test]
    fn game_rate_changes_keep_the_base_rate_and_only_reconnect_when_applied() {
        let initial = PerformanceStatus {
            polling_hz: 2000,
            hardware_mode: true,
            game_mode: false,
            win_lock: false,
            shortcut_mask: 1,
            game_polling_hz: 1000,
            game_polling_override: true,
            max_polling_hz: 4000,
        };
        let change = PerformanceChange::GamePollingRate(4000);
        let pending = initial.after_change(change).unwrap();
        assert_eq!(
            pending,
            PerformanceStatus {
                game_polling_hz: 4000,
                ..initial
            }
        );
        assert!(!initial.can_reenumerate(pending, change));
        assert_eq!(pending.active_polling_hz(), 2000);

        let active = PerformanceStatus {
            game_mode: true,
            ..initial
        };
        let updated = active.after_change(change).unwrap();
        assert!(active.can_reenumerate(updated, change));
        assert_eq!(updated.active_polling_hz(), 4000);
        assert!(matches!(
            active.after_change(PerformanceChange::GamePollingRate(8000)),
            Err(Error::PerformanceRateLimit(4000)),
        ));
    }
}

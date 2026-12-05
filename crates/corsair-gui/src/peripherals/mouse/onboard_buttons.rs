use crate::{keyboard, language::Language};
use corsair_profiles::Layout;
use std::collections::BTreeMap;

const RECORD_LEN: usize = 4;
const BUTTON_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ButtonLayer {
    Primary,
    GShift,
}

impl ButtonLayer {
    fn offset(self) -> usize {
        match self {
            Self::Primary => 0x30,
            Self::GShift => 0x70,
        }
    }

    pub(super) fn position(self, index: usize) -> usize {
        self.offset() + index * RECORD_LEN
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MacroChord {
    pub key: u8,
    pub modifiers: u8,
    pub delay_ms: u16,
}

impl MacroChord {
    pub const MAX_BYTES: usize = 255;

    pub fn label(self, lang: Language) -> String {
        shortcut_label(self.key, self.modifiers, lang)
    }

    pub fn encoded_len(chords: &[Self]) -> usize {
        // A key press and release, a press and release for each modifier, an
        // optional delay, then a three-byte terminator after the last chord.
        3 + chords
            .iter()
            .map(|chord| {
                6 + chord.modifiers.count_ones() as usize * 6 + usize::from(chord.delay_ms != 0) * 3
            })
            .sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonAction {
    Disabled,
    LeftClick,
    RightClick,
    MiddleClick,
    Back,
    Forward,
    NextDpi,
    PreviousDpi,
    CycleDpi,
    DefaultDpi,
    DpiShift,
    NextProfile,
    PreviousProfile,
    CycleProfiles,
    GShift,
    Keyboard { key: u8, modifiers: u8 },
    PlayPause,
    NextTrack,
    PreviousTrack,
    Mute,
    VolumeUp,
    VolumeDown,
}

const ACTIONS: [ButtonAction; 21] = [
    ButtonAction::Disabled,
    ButtonAction::LeftClick,
    ButtonAction::RightClick,
    ButtonAction::MiddleClick,
    ButtonAction::Back,
    ButtonAction::Forward,
    ButtonAction::NextDpi,
    ButtonAction::PreviousDpi,
    ButtonAction::CycleDpi,
    ButtonAction::DefaultDpi,
    ButtonAction::DpiShift,
    ButtonAction::NextProfile,
    ButtonAction::PreviousProfile,
    ButtonAction::CycleProfiles,
    ButtonAction::GShift,
    ButtonAction::PlayPause,
    ButtonAction::NextTrack,
    ButtonAction::PreviousTrack,
    ButtonAction::Mute,
    ButtonAction::VolumeUp,
    ButtonAction::VolumeDown,
];

impl ButtonAction {
    // Standard keyboard-page keys, excluding modifiers, error usages and reserved codes.
    pub fn supports_key(key: u8) -> bool {
        matches!(key, 0x04..=0x65 | 0x68..=0x73)
    }

    fn available(self, layer: ButtonLayer, g_shift: bool, multiple_profiles: bool) -> bool {
        if layer == ButtonLayer::GShift && !g_shift {
            return false;
        }
        match self {
            Self::NextProfile | Self::PreviousProfile | Self::CycleProfiles => multiple_profiles,
            Self::GShift => g_shift && layer == ButtonLayer::Primary,
            _ => true,
        }
    }

    pub fn choices(layer: ButtonLayer, g_shift: bool, multiple_profiles: bool) -> Vec<Self> {
        ACTIONS
            .into_iter()
            .filter(|&action| action.available(layer, g_shift, multiple_profiles))
            .collect()
    }

    fn record(self) -> [u8; RECORD_LEN] {
        // See OpenMouse's onboard-profiles.ts and libratbag's hidpp20.h.
        match self {
            Self::Disabled => [0x80, 0, 0, 0],
            Self::LeftClick => [0x80, 1, 0, 0x01],
            Self::RightClick => [0x80, 1, 0, 0x02],
            Self::MiddleClick => [0x80, 1, 0, 0x04],
            Self::Back => [0x80, 1, 0, 0x08],
            Self::Forward => [0x80, 1, 0, 0x10],
            Self::NextDpi => [0x90, 0x03, 0, 0],
            Self::PreviousDpi => [0x90, 0x04, 0, 0],
            Self::CycleDpi => [0x90, 0x05, 0, 0],
            Self::DefaultDpi => [0x90, 0x06, 0, 0],
            Self::DpiShift => [0x90, 0x07, 0, 0],
            Self::NextProfile => [0x90, 0x08, 0, 0],
            Self::PreviousProfile => [0x90, 0x09, 0, 0],
            Self::CycleProfiles => [0x90, 0x0a, 0, 0],
            Self::GShift => [0x90, 0x0b, 0, 0],
            Self::Keyboard { key, modifiers } => [0x80, 2, modifiers, key],
            // USB HID Consumer page 0x0C, with the usage stored as a big-endian word.
            Self::PlayPause => [0x80, 3, 0, 0xcd],
            Self::NextTrack => [0x80, 3, 0, 0xb5],
            Self::PreviousTrack => [0x80, 3, 0, 0xb6],
            Self::Mute => [0x80, 3, 0, 0xe2],
            Self::VolumeUp => [0x80, 3, 0, 0xe9],
            Self::VolumeDown => [0x80, 3, 0, 0xea],
        }
    }

    pub fn label(self, language: Language) -> &'static str {
        match self {
            Self::Disabled => language.text("Disabled", "Desactivado"),
            Self::LeftClick => language.text("Left click", "Clic izquierdo"),
            Self::RightClick => language.text("Right click", "Clic derecho"),
            Self::MiddleClick => language.text("Middle click", "Clic central"),
            Self::Back => language.text("Back", "Atrás"),
            Self::Forward => language.text("Forward", "Adelante"),
            Self::NextDpi => language.text("Next DPI level", "Siguiente nivel de DPI"),
            Self::PreviousDpi => language.text("Previous DPI level", "Nivel de DPI anterior"),
            Self::CycleDpi => language.text("Cycle DPI levels", "Recorrer niveles de DPI"),
            Self::DefaultDpi => language.text("Default DPI level", "Nivel de DPI predeterminado"),
            Self::DpiShift => "DPI Shift",
            Self::NextProfile => language.text("Next profile", "Siguiente perfil"),
            Self::PreviousProfile => language.text("Previous profile", "Perfil anterior"),
            Self::CycleProfiles => language.text("Cycle profiles", "Recorrer perfiles"),
            Self::GShift => "G-Shift",
            Self::Keyboard { .. } => language.text("Keyboard shortcut", "Atajo de teclado"),
            Self::PlayPause => language.text("Play / Pause", "Reproducir / Pausar"),
            Self::NextTrack => language.text("Next track", "Siguiente pista"),
            Self::PreviousTrack => language.text("Previous track", "Pista anterior"),
            Self::Mute => language.text("Mute", "Silenciar"),
            Self::VolumeUp => language.text("Volume up", "Subir volumen"),
            Self::VolumeDown => language.text("Volume down", "Bajar volumen"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonBinding {
    pub raw: [u8; RECORD_LEN],
}

impl ButtonBinding {
    pub fn is_macro(self) -> bool {
        self.raw[0] <= 0x2f
    }

    pub fn action(self) -> Option<ButtonAction> {
        if let [0x80, 2, modifiers, key] = self.raw
            && ButtonAction::supports_key(key)
        {
            return Some(ButtonAction::Keyboard { key, modifiers });
        }
        ACTIONS
            .into_iter()
            .find(|action| action.record() == self.raw)
    }

    pub fn label(self, language: Language) -> String {
        if let Some(ButtonAction::Keyboard { key, modifiers }) = self.action() {
            return shortcut_label(key, modifiers, language);
        }
        if let Some(action) = self.action() {
            return action.label(language).into();
        }
        let label = match self.raw {
            [0xff, 0xff, 0xff, 0xff] => language.text("Unset", "Sin asignar"),
            [0x00..=0x2f, ..] => "Macro",
            _ => language.text("Custom binding", "Asignación personalizada"),
        };
        let [a, b, c, d] = self.raw;
        format!("{label} · {a:02X} {b:02X} {c:02X} {d:02X}")
    }
}

pub(super) fn shortcut_label(key: u8, modifiers: u8, lang: Language) -> String {
    let layout = match lang {
        Language::English => Layout::Ansi,
        Language::Spanish => Layout::IsoEs,
    };
    let key_name = keyboard::named_keys(layout, lang)
        .into_iter()
        .find_map(|(usage, name)| (usage == u16::from(key)).then_some(name.to_owned()))
        .unwrap_or_else(|| match key {
            0x68..=0x73 => format!("F{}", key - 0x68 + 13),
            _ => format!("HID 0x{key:02X}"),
        });
    [
        "Ctrl",
        lang.text("Shift", "Mayús"),
        "Alt",
        "Win",
        lang.text("Ctrl R", "Ctrl der."),
        lang.text("Shift R", "Mayús der."),
        lang.text("Alt R", "Alt der."),
        lang.text("Win R", "Win der."),
    ]
    .into_iter()
    .enumerate()
    .filter_map(|(bit, name)| (modifiers & (1 << bit) != 0).then_some(name))
    .chain((key != 0).then_some(key_name.as_str()))
    .collect::<Vec<_>>()
    .join("+")
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ButtonAssignments {
    primary: Vec<ButtonBinding>,
    g_shift: Vec<ButtonBinding>,
    macros: BTreeMap<(ButtonLayer, usize), Vec<MacroChord>>,
}

impl ButtonAssignments {
    pub fn decode(content: &[u8], reported_count: u8, g_shift: bool) -> Option<Self> {
        let count = usize::from(reported_count).min(BUTTON_COUNT);
        if count == 0 {
            return None;
        }
        let read = |layer: ButtonLayer| {
            let records = content.get(layer.offset()..layer.position(count))?;
            let bindings = records
                .as_chunks::<RECORD_LEN>()
                .0
                .iter()
                .map(|&raw| ButtonBinding { raw })
                .collect::<Vec<_>>();
            Some(bindings)
        };
        Some(Self {
            primary: read(ButtonLayer::Primary)?,
            g_shift: if g_shift {
                read(ButtonLayer::GShift)?
            } else {
                Vec::new()
            },
            macros: BTreeMap::new(),
        })
    }

    pub fn bindings(&self, layer: ButtonLayer) -> &[ButtonBinding] {
        match layer {
            ButtonLayer::Primary => &self.primary,
            ButtonLayer::GShift => &self.g_shift,
        }
    }

    pub fn draft_macro(&self, layer: ButtonLayer, index: usize) -> Option<&[MacroChord]> {
        self.macros.get(&(layer, index)).map(Vec::as_slice)
    }

    pub fn draft_macros(&self) -> impl Iterator<Item = (ButtonLayer, usize, &[MacroChord])> {
        self.macros
            .iter()
            .map(|(&(layer, index), chords)| (layer, index, chords.as_slice()))
    }

    pub fn set_macro(
        &mut self,
        layer: ButtonLayer,
        index: usize,
        chords: Vec<MacroChord>,
    ) -> Result<(), String> {
        if self.bindings(layer).get(index).is_none() {
            return Err("The Logitech button slot is unavailable".into());
        }
        if chords.is_empty()
            || chords
                .iter()
                .any(|chord| !ButtonAction::supports_key(chord.key))
        {
            return Err("A macro needs at least one supported keyboard key".into());
        }
        if MacroChord::encoded_len(&chords) > MacroChord::MAX_BYTES {
            return Err("That sequence is too long for one onboard macro sector".into());
        }
        self.macros.insert((layer, index), chords);
        Ok(())
    }

    pub fn set(
        &mut self,
        layer: ButtonLayer,
        index: usize,
        action: ButtonAction,
    ) -> Result<(), String> {
        if let ButtonAction::Keyboard { key, .. } = action
            && !ButtonAction::supports_key(key)
        {
            return Err("The requested HID keyboard key is unavailable".into());
        }
        if action == ButtonAction::GShift
            && (layer != ButtonLayer::Primary || self.g_shift.is_empty())
        {
            return Err("G-Shift requires a reported secondary layer and a primary button".into());
        }
        let bindings = match layer {
            ButtonLayer::Primary => &mut self.primary,
            ButtonLayer::GShift => &mut self.g_shift,
        };
        let binding = bindings
            .get_mut(index)
            .ok_or("The Logitech button slot is unavailable")?;
        binding.raw = action.record();
        self.macros.remove(&(layer, index));
        Ok(())
    }

    pub fn restore(&mut self, layer: ButtonLayer, index: usize, stored: &Self) {
        let stored_chords = stored.draft_macro(layer, index).map(<[_]>::to_vec);
        let bindings = match layer {
            ButtonLayer::Primary => &mut self.primary,
            ButtonLayer::GShift => &mut self.g_shift,
        };
        if let (Some(draft), Some(stored)) =
            (bindings.get_mut(index), stored.bindings(layer).get(index))
        {
            *draft = *stored;
            let key = (layer, index);
            if let Some(chords) = stored_chords {
                self.macros.insert(key, chords);
            } else {
                self.macros.remove(&key);
            }
        }
    }

    pub fn preserves_primary_left_click(&self, target: &Self) -> bool {
        let is_left_click = |(index, binding): (usize, &ButtonBinding)| {
            binding.action() == Some(ButtonAction::LeftClick)
                && target.draft_macro(ButtonLayer::Primary, index).is_none()
        };
        let removed_left_click =
            self.primary
                .iter()
                .zip(&target.primary)
                .enumerate()
                .any(|(index, (old, new))| {
                    old.action() == Some(ButtonAction::LeftClick) && !is_left_click((index, new))
                });
        !removed_left_click || target.primary.iter().enumerate().any(is_left_click)
    }

    pub fn write_changes(
        &self,
        target: &Self,
        content: &mut [u8],
        multiple_profiles: bool,
    ) -> Result<bool, String> {
        if !self.preserves_primary_left_click(target) {
            return Err("Keep at least one primary button assigned to left click".into());
        }
        let mut changes = Vec::new();
        for layer in [ButtonLayer::Primary, ButtonLayer::GShift] {
            let before = self.bindings(layer);
            let after = target.bindings(layer);
            if before.len() != after.len() {
                return Err("The Logitech mouse reported a different button layout".into());
            }
            for (index, (old, new)) in before.iter().zip(after).enumerate() {
                let offset = layer.position(index);
                let end = offset + RECORD_LEN;
                if content.get(offset..end) != Some(old.raw.as_slice()) {
                    return Err("The Logitech button assignments changed before saving".into());
                }
                if old != new {
                    let action = new
                        .action()
                        .ok_or("The requested Logitech button action is unavailable")?;
                    if !action.available(layer, !target.g_shift.is_empty(), multiple_profiles) {
                        return Err(
                            "The requested action is unavailable on this Logitech profile".into(),
                        );
                    }
                    changes.push((offset..end, new.raw));
                }
            }
        }
        let changed = !changes.is_empty();
        for (range, raw) in changes {
            content[range].copy_from_slice(&raw);
        }
        Ok(changed)
    }
}

pub fn position_label(index: usize, language: Language) -> Option<&'static str> {
    let labels = [
        ("Left button", "Botón izquierdo"),
        ("Right button", "Botón derecho"),
        ("Wheel click", "Clic de rueda"),
        ("Back button", "Botón Atrás"),
        ("Forward button", "Botón Adelante"),
    ];
    let &(english, spanish) = labels.get(index)?;
    Some(language.text(english, spanish))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> [u8; 253] {
        let mut bytes = [0x5a; 253];
        bytes[0x30..0x44].copy_from_slice(&[
            0x80, 1, 0, 1, // left click
            0, 1, 7, 0, // macro
            0x90, 5, 0, 1, // opaque, extra parameter
            0x80, 2, 1, 6, // Ctrl+C
            0xff, 0xff, 0xff, 0xff, // unset
        ]);
        bytes
    }

    #[test]
    fn updates_only_explicit_physical_rows_and_preserves_every_other_byte() {
        let before = fixture();
        let current = ButtonAssignments::decode(&before, 10, true).unwrap();
        assert_eq!(current.bindings(ButtonLayer::Primary).len(), 5);
        assert_eq!(current.bindings(ButtonLayer::Primary)[2].action(), None);
        let mut target = current.clone();
        target
            .set(ButtonLayer::Primary, 1, ButtonAction::GShift)
            .unwrap();
        target
            .set(ButtonLayer::GShift, 4, ButtonAction::CycleDpi)
            .unwrap();
        let mut after = before;
        assert!(current.write_changes(&target, &mut after, false).unwrap());
        let mut expected = before;
        expected[0x34..0x38].copy_from_slice(&[0x90, 0x0b, 0, 0]);
        expected[0x80..0x84].copy_from_slice(&[0x90, 5, 0, 0]);
        assert_eq!(after, expected);
    }

    #[test]
    fn left_click_can_move_but_cannot_be_removed_from_the_primary_layer() {
        let before = fixture();
        let current = ButtonAssignments::decode(&before, 5, true).unwrap();
        let mut target = current.clone();
        let mut after = before;
        target
            .set(ButtonLayer::Primary, 0, ButtonAction::Disabled)
            .unwrap();
        target
            .set(ButtonLayer::GShift, 1, ButtonAction::LeftClick)
            .unwrap();
        assert!(current.write_changes(&target, &mut after, false).is_err());
        assert_eq!(after, before);
        target
            .set(ButtonLayer::Primary, 1, ButtonAction::LeftClick)
            .unwrap();
        assert!(current.write_changes(&target, &mut after, false).unwrap());

        let mut target = current.clone();
        target
            .set_macro(
                ButtonLayer::Primary,
                0,
                vec![MacroChord {
                    key: 4,
                    modifiers: 0,
                    delay_ms: 0,
                }],
            )
            .unwrap();
        let mut after = before;
        assert!(current.write_changes(&target, &mut after, false).is_err());
        assert_eq!(after, before);
    }

    #[test]
    fn disables_selected_buttons_and_preserves_unassigned_records() {
        let before = fixture();
        let current = ButtonAssignments::decode(&before, 5, true).unwrap();
        let mut target = current.clone();
        target
            .set(ButtonLayer::Primary, 3, ButtonAction::Disabled)
            .unwrap();
        target
            .set(ButtonLayer::GShift, 1, ButtonAction::Disabled)
            .unwrap();
        let mut after = before;
        assert!(current.write_changes(&target, &mut after, false).unwrap());
        let mut expected = before;
        expected[0x3c..0x40].copy_from_slice(&[0x80, 0, 0, 0]);
        expected[0x74..0x78].copy_from_slice(&[0x80, 0, 0, 0]);
        assert_eq!(after, expected);
        assert_eq!(ButtonAssignments::decode(&after, 5, true), Some(target));
        assert_eq!(ButtonBinding { raw: [0xff; 4] }.action(), None);
    }

    #[test]
    fn gates_g_shift_and_rejects_stale_records_before_any_mutation() {
        let before = fixture();
        let current = ButtonAssignments::decode(&before, 4, false).unwrap();
        assert_eq!(current.bindings(ButtonLayer::Primary).len(), 4);
        assert!(current.bindings(ButtonLayer::GShift).is_empty());
        assert!(ButtonAssignments::decode(&before[..0x40], 4, true).is_none());
        let mut target = current.clone();
        assert!(
            target
                .set(ButtonLayer::Primary, 1, ButtonAction::GShift)
                .is_err()
        );
        assert!(
            target
                .set(ButtonLayer::GShift, 0, ButtonAction::RightClick)
                .is_err()
        );
        assert!(
            !ButtonAction::choices(ButtonLayer::Primary, false, false)
                .contains(&ButtonAction::CycleProfiles)
        );
        target
            .set(ButtonLayer::Primary, 1, ButtonAction::DpiShift)
            .unwrap();
        let mut stale = before;
        stale[0x3f] ^= 1;
        let expected = stale;
        assert!(current.write_changes(&target, &mut stale, false).is_err());
        assert_eq!(stale, expected);
    }

    #[test]
    fn encodes_keyboard_shortcuts_and_common_consumer_usages() {
        let shortcut = ButtonAction::Keyboard {
            key: 0x06,
            modifiers: 0x43,
        };
        assert_eq!(shortcut.record(), [0x80, 2, 0x43, 0x06]);
        assert_eq!(
            ButtonBinding {
                raw: shortcut.record()
            }
            .action(),
            Some(shortcut)
        );
        for (action, usage) in [
            (ButtonAction::PlayPause, 0xcd),
            (ButtonAction::NextTrack, 0xb5),
            (ButtonAction::PreviousTrack, 0xb6),
            (ButtonAction::Mute, 0xe2),
            (ButtonAction::VolumeUp, 0xe9),
            (ButtonAction::VolumeDown, 0xea),
        ] {
            let raw = [0x80, 3, 0, usage];
            assert_eq!(action.record(), raw);
            assert_eq!(ButtonBinding { raw }.action(), Some(action));
        }
        assert_eq!(
            ButtonBinding {
                raw: [0x80, 3, 1, 0xcd]
            }
            .action(),
            None
        );
        for key in [0x00, 0x01, 0x66, 0xe0, 0xff] {
            assert_eq!(
                ButtonBinding {
                    raw: [0x80, 2, 0, key]
                }
                .action(),
                None
            );
        }
    }

    #[test]
    fn stages_shortcuts_and_media_beside_opaque_bindings_and_restores_exactly() {
        let mut original = fixture();
        original[0x40..0x44].copy_from_slice(&[0x80, 3, 1, 0xcd]);
        let current = ButtonAssignments::decode(&original, 5, true).unwrap();
        let mut draft = current.clone();
        let invalid = ButtonAction::Keyboard {
            key: 0xe0,
            modifiers: 0,
        };
        assert!(draft.set(ButtonLayer::Primary, 3, invalid).is_err());
        let shortcut = ButtonAction::Keyboard {
            key: 0x2c,
            modifiers: 0x88,
        };
        draft.set(ButtonLayer::Primary, 3, shortcut).unwrap();
        draft
            .set(ButtonLayer::GShift, 0, ButtonAction::NextTrack)
            .unwrap();
        let mut actual = original;
        assert!(current.write_changes(&draft, &mut actual, false).unwrap());
        let mut expected = original;
        expected[0x3c..0x40].copy_from_slice(&[0x80, 2, 0x88, 0x2c]);
        expected[0x70..0x74].copy_from_slice(&[0x80, 3, 0, 0xb5]);
        assert_eq!(actual, expected);
        draft.restore(ButtonLayer::Primary, 3, &current);
        draft.restore(ButtonLayer::GShift, 0, &current);
        assert_eq!(draft, current);
    }
}

use super::{
    Device, DialMode, Error, Indicator, IndicatorColor, SettingsResource, StoredProfileSettings,
};
use corsair_hid::Transport;
use corsair_protocol::{REPORT_BYTES, Read};

/// Windows key, Alt+Tab, Alt+F4 and Shift+Tab in the stored shortcut mask.
pub const STORED_SHORTCUT_MASK: u32 = 0x0f;
const STOCK_DIAL_MODES: [u8; 5] = [13, 1, 4, 5, 7];
const MAX_EDITABLE_RESOURCE: usize = REPORT_BYTES - 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredProfileSettingsDraft {
    pub indicators: Vec<IndicatorColor>,
    pub dial_mode_index: Option<u32>,
    pub shortcut_mask: Option<u32>,
    pub dial_modes: Vec<DialMode>,
    editable_dial: bool,
    editable_map: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoredSettingsConflict {
    Dial,
    Indicator(Indicator),
}

pub struct StoredSettingsReview {
    pub draft: StoredProfileSettingsDraft,
    pub conflicts: Vec<StoredSettingsConflict>,
}

impl StoredProfileSettings {
    pub fn editable_draft(&self) -> Option<StoredProfileSettingsDraft> {
        let editable_map = self
            .property_map
            .as_ref()
            .is_some_and(|map| map.data.len() <= MAX_EDITABLE_RESOURCE);
        let editable_dial = self
            .dial_table
            .as_ref()
            .is_some_and(|dial| dial.data.len() <= MAX_EDITABLE_RESOURCE);
        (editable_map || editable_dial).then(|| StoredProfileSettingsDraft {
            indicators: self
                .indicators
                .iter()
                .filter(|entry| entry.indicator != Indicator::FlashTap)
                .cloned()
                .collect(),
            dial_mode_index: self.stored_dial_mode_index,
            shortcut_mask: self.shortcut_mask,
            dial_modes: self.dial_modes.clone(),
            editable_dial,
            editable_map,
        })
    }

    /// Carry pending edits onto a fresh reading of the same slot when changes
    /// do not overlap. The mode list and selected dial index move together.
    pub fn rebase_settings_draft(
        &self,
        expected: &Self,
        proposed: &StoredProfileSettingsDraft,
    ) -> Option<StoredProfileSettingsDraft> {
        let review = self.review_settings_draft(expected, proposed, &[])?;
        review.conflicts.is_empty().then_some(review.draft)
    }

    /// Resolve conflicts against this fresh reading. Only explicitly selected
    /// conflicting fields use the pending value. Other edits are carried over.
    pub fn review_settings_draft(
        &self,
        expected: &Self,
        proposed: &StoredProfileSettingsDraft,
        keep_draft: &[StoredSettingsConflict],
    ) -> Option<StoredSettingsReview> {
        if self.profile.slot != expected.profile.slot
            || self.profile.descriptor_resource != expected.profile.descriptor_resource
            || self.profile.primary_actuation_resource
                != expected.profile.primary_actuation_resource
        {
            return None;
        }
        let before = expected.editable_draft()?;
        let current = self.editable_draft()?;
        let mut rebased = current.clone();
        let mut conflicts = Vec::new();
        if proposed.dial_modes != before.dial_modes
            || proposed.dial_mode_index != before.dial_mode_index
        {
            let unchanged = current.dial_modes == before.dial_modes
                && current.dial_mode_index == before.dial_mode_index;
            let applied = current.dial_modes == proposed.dial_modes
                && current.dial_mode_index == proposed.dial_mode_index;
            let conflict = !unchanged && !applied;
            if conflict {
                conflicts.push(StoredSettingsConflict::Dial);
            }
            if !conflict || keep_draft.contains(&StoredSettingsConflict::Dial) {
                rebased.dial_modes.clone_from(&proposed.dial_modes);
                rebased.dial_mode_index = proposed.dial_mode_index;
            }
        }
        if before.indicators.len() != proposed.indicators.len() {
            return None;
        }
        for (original, pending) in before.indicators.iter().zip(&proposed.indicators) {
            if original == pending {
                continue;
            }
            if original.indicator != pending.indicator {
                return None;
            }
            let latest = rebased
                .indicators
                .iter_mut()
                .find(|entry| entry.indicator == original.indicator)?;
            let field = StoredSettingsConflict::Indicator(original.indicator);
            let conflict = latest != original && latest != pending;
            if conflict {
                conflicts.push(field);
            }
            if !conflict || keep_draft.contains(&field) {
                latest.rgb = pending.rgb;
            }
        }
        if before.shortcut_mask != proposed.shortcut_mask {
            let original = before.shortcut_mask?;
            let pending = proposed.shortcut_mask?;
            let latest = current.shortcut_mask?;
            let changed = original ^ pending;
            if changed & !STORED_SHORTCUT_MASK != 0 {
                return None;
            }
            rebased.shortcut_mask = Some((latest & !changed) | (pending & changed));
        }
        patch_properties(self, &current, &rebased).ok()?;
        patch_dial_modes(self, &current, &rebased).ok()?;
        Some(StoredSettingsReview {
            draft: rebased,
            conflicts,
        })
    }
}

impl StoredProfileSettingsDraft {
    pub fn can_edit_properties(&self) -> bool {
        self.editable_map
    }

    pub fn can_edit_dial_colors(&self) -> bool {
        self.editable_dial
    }

    pub fn can_reorder_dial_modes(&self) -> bool {
        self.can_change_dial_modes() && self.dial_modes.len() > 1
    }

    pub fn can_change_dial_modes(&self) -> bool {
        self.editable_dial
            && self.editable_map
            && self
                .dial_mode_index
                .is_some_and(|index| (index as usize) < self.dial_modes.len())
            && self.dial_modes.iter().enumerate().all(|(index, mode)| {
                STOCK_DIAL_MODES.contains(&mode.code)
                    && mode.action_count == 0
                    && mode.actions.is_empty()
                    && !self.dial_modes[..index]
                        .iter()
                        .any(|other| other.code == mode.code)
            })
    }

    pub fn available_dial_modes(&self) -> impl Iterator<Item = u8> + '_ {
        STOCK_DIAL_MODES.into_iter().filter(|code| {
            self.can_change_dial_modes() && !self.dial_modes.iter().any(|mode| mode.code == *code)
        })
    }

    pub fn add_dial_mode(&mut self, code: u8) -> bool {
        if !self
            .available_dial_modes()
            .any(|available| available == code)
        {
            return false;
        }
        // K70 PRO TKL F12 indicator colors from the stock profiles and manual.
        let rgba = match code {
            13 => [255, 255, 255, 255],
            1 => [255, 0, 0, 255],
            4 => [0, 255, 0, 255],
            5 => [255, 255, 0, 255],
            7 => [0, 0, 255, 255],
            _ => return false,
        };
        self.dial_modes.push(DialMode {
            code,
            rgba,
            action_count: 0,
            actions: Vec::new(),
        });
        true
    }

    pub fn remove_dial_mode(&mut self, index: usize) -> bool {
        if !self.can_reorder_dial_modes() || index >= self.dial_modes.len() {
            return false;
        }
        self.dial_modes.remove(index);
        if let Some(selected) = &mut self.dial_mode_index {
            let removed = index as u32;
            if *selected > removed {
                *selected -= 1;
            } else if *selected == removed {
                *selected = removed.min(self.dial_modes.len() as u32 - 1);
            }
        }
        true
    }
}

impl<T: Transport> Device<T> {
    /// Edit existing onboard properties and the enabled stock dial modes.
    ///
    /// If one resource is saved and a subsequent write fails, read the slot again
    /// before retrying.
    pub fn set_stored_profile_settings(
        &mut self,
        expected: &StoredProfileSettings,
        draft: &StoredProfileSettingsDraft,
    ) -> Result<StoredProfileSettings, Error> {
        self.require_onboard_memory()?;
        if self.session.read(Read::DeviceMode)?.value() != 1 {
            return Err(Error::StoredSettingsMode);
        }
        let slot = expected.profile.slot;
        if &self.stored_profile_settings(slot)? != expected {
            return Err(Error::StoredSettingsChanged);
        }
        let original = expected
            .editable_draft()
            .ok_or(Error::StoredSettingsProposal)?;
        let proposed_dial = patch_dial_modes(expected, &original, draft)?;
        let proposed_map = patch_properties(expected, &original, draft)?;
        if expected.property_map == proposed_map && expected.dial_table == proposed_dial {
            return Ok(expected.clone());
        }
        let mut updates = [
            (18, &expected.dial_table, &proposed_dial),
            (8, &expected.property_map, &proposed_map),
        ];
        if draft.dial_modes.len() < original.dial_modes.len()
            && original
                .dial_mode_index
                .is_some_and(|index| index as usize >= draft.dial_modes.len())
        {
            updates.swap(0, 1);
        }
        let changed = updates.iter().filter_map(|&(offset, old, new)| {
            (old != new).then_some((offset, old.as_ref()?, new.as_ref()?))
        });
        for (offset, _, resource) in changed.clone() {
            self.check_profile_setting_ownership(
                &expected.profile,
                &expected.descriptor,
                resource.id,
                offset,
            )?;
        }
        if &self.stored_profile_settings(slot)? != expected {
            return Err(Error::StoredSettingsChanged);
        }
        for (verified, (_, old, resource)) in changed.enumerate() {
            let write = (|| {
                if old.data.len() == resource.data.len() {
                    self.session
                        .replace_small_resource(resource.id, &resource.data)?;
                } else {
                    self.session.resize_small_resource(
                        resource.id,
                        old.data.len(),
                        &resource.data,
                    )?;
                }
                let actual = self
                    .session
                    .read_resource(resource.id, MAX_EDITABLE_RESOURCE as u16)?;
                if actual != resource.data {
                    return Err(Error::StoredSettingsReadback);
                }
                Ok(())
            })();
            write.map_err(|source| Error::StoredSettingsWrite {
                resource: resource.id,
                verified,
                source: Box::new(source),
            })?;
        }
        let actual = self
            .stored_profile_settings(slot)
            .map_err(|error| Error::StoredSettingsVerify(Box::new(error)))?;
        if actual.profile != expected.profile
            || actual.descriptor != expected.descriptor
            || actual.property_map != proposed_map
            || actual.dial_table != proposed_dial
            || actual.editable_draft().as_ref() != Some(draft)
        {
            return Err(Error::StoredSettingsReadback);
        }
        Ok(actual)
    }
}

fn indicator_property(indicator: Indicator) -> u16 {
    match indicator {
        Indicator::Profile => 0x49,
        Indicator::WinLock => 0x5d,
        Indicator::CapsLock => 0x9e,
        Indicator::ScrollLock => 0x9f,
        Indicator::FnShortcut => 0xcf,
        Indicator::FlashTap => 0xfd,
        Indicator::RapidTrigger => 0x117,
    }
}

fn patch_properties(
    expected: &StoredProfileSettings,
    original: &StoredProfileSettingsDraft,
    draft: &StoredProfileSettingsDraft,
) -> Result<Option<SettingsResource>, Error> {
    if original.indicators == draft.indicators
        && original.shortcut_mask == draft.shortcut_mask
        && original.dial_mode_index == draft.dial_mode_index
    {
        return Ok(expected.property_map.clone());
    }
    let mut resource = expected
        .property_map
        .clone()
        .filter(|resource| resource.data.len() <= MAX_EDITABLE_RESOURCE)
        .ok_or(Error::StoredSettingsProposal)?;
    if original.indicators.len() != draft.indicators.len() {
        return Err(Error::StoredSettingsProposal);
    }
    for (old, new) in original.indicators.iter().zip(&draft.indicators) {
        if old.indicator != new.indicator {
            return Err(Error::StoredSettingsProposal);
        }
        if old.rgb != new.rgb {
            let [red, green, blue] = new.rgb;
            patch_property(
                &mut resource,
                indicator_property(old.indicator),
                [blue, green, red, 0],
            )?;
        }
    }
    if original.dial_mode_index != draft.dial_mode_index {
        let index = draft
            .dial_mode_index
            .filter(|&index| {
                original.dial_mode_index.is_some() && (index as usize) < draft.dial_modes.len()
            })
            .ok_or(Error::StoredSettingsProposal)?;
        patch_property(&mut resource, 0x6c, index.to_le_bytes())?;
    }
    if original.shortcut_mask != draft.shortcut_mask {
        let old = original
            .shortcut_mask
            .ok_or(Error::StoredSettingsProposal)?;
        let new = draft.shortcut_mask.ok_or(Error::StoredSettingsProposal)?;
        if (old ^ new) & !STORED_SHORTCUT_MASK != 0 {
            return Err(Error::StoredSettingsProposal);
        }
        patch_property(&mut resource, 0x4a, new.to_le_bytes())?;
    }
    Ok(Some(resource))
}

fn patch_property(
    resource: &mut SettingsResource,
    property: u16,
    value: [u8; 4],
) -> Result<(), Error> {
    let record = resource.data[4..]
        .as_chunks_mut::<6>()
        .0
        .iter_mut()
        .find(|record| record[..2] == property.to_le_bytes())
        .ok_or(Error::StoredSettingsProposal)?;
    record[2..6].copy_from_slice(&value);
    Ok(())
}

fn patch_dial_modes(
    expected: &StoredProfileSettings,
    original: &StoredProfileSettingsDraft,
    draft: &StoredProfileSettingsDraft,
) -> Result<Option<SettingsResource>, Error> {
    if original.dial_modes == draft.dial_modes {
        return Ok(expected.dial_table.clone());
    }
    let table = expected
        .dial_table
        .as_ref()
        .filter(|resource| resource.data.len() <= MAX_EDITABLE_RESOURCE)
        .ok_or(Error::StoredSettingsProposal)?;
    let structural = !original
        .dial_modes
        .iter()
        .map(|mode| mode.code)
        .eq(draft.dial_modes.iter().map(|mode| mode.code));
    if structural && !(original.can_change_dial_modes() && draft.can_change_dial_modes()) {
        return Err(Error::StoredSettingsProposal);
    }
    let mut used = vec![false; original.dial_modes.len()];
    let mut start = 4;
    let rows: Vec<_> = original
        .dial_modes
        .iter()
        .map(|mode| {
            let end = start + 6 + usize::from(mode.action_count) * 6;
            let row = &table.data[start..end];
            start = end;
            row
        })
        .collect();
    let mut updated = table.data[..4].to_vec();
    updated[2..4].copy_from_slice(&(draft.dial_modes.len() as u16).to_le_bytes());
    for (index, new) in draft.dial_modes.iter().enumerate() {
        let old_index = if structural {
            original
                .dial_modes
                .iter()
                .position(|old| old.code == new.code)
        } else {
            Some(index)
        };
        let Some(old_index) = old_index else {
            let [red, green, blue, alpha] = new.rgba;
            if alpha != 255 {
                return Err(Error::StoredSettingsProposal);
            }
            updated.extend_from_slice(&[new.code, alpha, blue, green, red, 0]);
            continue;
        };
        let old = &original.dial_modes[old_index];
        if std::mem::replace(&mut used[old_index], true) || !same_dial_action(old, new) {
            return Err(Error::StoredSettingsProposal);
        }
        let offset = updated.len();
        updated.extend_from_slice(rows[old_index]);
        let [red, green, blue, _] = new.rgba;
        updated[offset + 2..offset + 5].copy_from_slice(&[blue, green, red]);
    }
    Ok(Some(SettingsResource {
        id: table.id,
        data: updated,
    }))
}

fn same_dial_action(old: &DialMode, new: &DialMode) -> bool {
    old.code == new.code
        && old.rgba[3] == new.rgba[3]
        && old.action_count == new.action_count
        && old.actions == new.actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProfileSlot, profile_settings::parse_dial_modes};

    #[test]
    fn fresh_profile_preserves_unrelated_changes_and_rejects_an_overlapping_dial_edit() {
        let data = vec![0x16, 0, 1, 0, 13, 0xff, 3, 2, 1, 0];
        let original = StoredProfileSettings {
            profile: ProfileSlot {
                slot: 1,
                name: "Original".into(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            indicators: vec![IndicatorColor {
                indicator: Indicator::CapsLock,
                rgb: [1, 2, 3],
            }],
            dial_modes: parse_dial_modes(0x6d94, &data).unwrap(),
            stored_dial_mode_index: Some(0),
            shortcut_mask: Some(1),
            flash_tap: None,
            editable_flash_tap: None,
            descriptor: Vec::new(),
            property_map: Some(SettingsResource {
                id: 0x6d67,
                data: vec![
                    0x3d, 0xd4, 3, 0, 0x6c, 0, 0, 0, 0, 0, 0x4a, 0, 1, 0, 0, 0, 0x9e, 0, 3, 2, 1, 0,
                ],
            }),
            dial_table: Some(SettingsResource { id: 0x6d94, data }),
        };
        let mut proposed = original.editable_draft().unwrap();
        assert!(proposed.add_dial_mode(1));
        proposed.shortcut_mask = Some(3);

        let mut fresh = original.clone();
        let mut changed = fresh.editable_draft().unwrap();
        changed.shortcut_mask = Some(5);
        changed.indicators[0].rgb = [9, 8, 7];
        fresh.property_map =
            patch_properties(&fresh, &fresh.editable_draft().unwrap(), &changed).unwrap();
        fresh.indicators = changed.indicators;
        fresh.shortcut_mask = changed.shortcut_mask;
        fresh.profile.name = "Renamed".into();

        let rebased = fresh.rebase_settings_draft(&original, &proposed).unwrap();
        assert_eq!(rebased.dial_modes, proposed.dial_modes);
        assert_eq!(rebased.indicators, fresh.indicators);
        assert_eq!(rebased.shortcut_mask, Some(7));
        let current = fresh.editable_draft().unwrap();
        let map = patch_properties(&fresh, &current, &rebased)
            .unwrap()
            .unwrap();
        assert_eq!(&map.data[12..16], &[7, 0, 0, 0]);
        assert_eq!(&map.data[18..22], &[7, 8, 9, 0]);

        let mut conflicting = current.clone();
        conflicting.dial_modes[0].rgba[0] = 10;
        fresh.dial_table = patch_dial_modes(&fresh, &current, &conflicting).unwrap();
        fresh.dial_modes = conflicting.dial_modes;
        assert!(fresh.rebase_settings_draft(&original, &proposed).is_none());
        proposed.indicators[0].rgb = [4, 5, 6];
        let prefer_keyboard = fresh
            .review_settings_draft(&original, &proposed, &[])
            .unwrap();
        assert_eq!(
            prefer_keyboard.conflicts,
            [
                StoredSettingsConflict::Dial,
                StoredSettingsConflict::Indicator(Indicator::CapsLock),
            ]
        );
        assert_eq!(prefer_keyboard.draft.dial_modes, fresh.dial_modes);
        assert_eq!(prefer_keyboard.draft.indicators, fresh.indicators);
        assert_eq!(prefer_keyboard.draft.shortcut_mask, Some(7));

        let keep_dial = fresh
            .review_settings_draft(&original, &proposed, &[StoredSettingsConflict::Dial])
            .unwrap();
        assert_eq!(keep_dial.draft.dial_modes, proposed.dial_modes);
        assert_eq!(keep_dial.draft.indicators, fresh.indicators);
        assert_eq!(keep_dial.draft.shortcut_mask, Some(7));
    }

    #[test]
    fn stock_mode_resize_preserves_existing_rows_and_tracks_the_selected_mode() {
        let data = vec![
            0x16, 0, 3, 0, 13, 0x80, 3, 2, 1, 0, 1, 255, 255, 255, 0, 0, 4, 255, 0, 127, 255, 0,
        ];
        let settings = StoredProfileSettings {
            profile: ProfileSlot {
                slot: 1,
                name: String::new(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            indicators: Vec::new(),
            dial_modes: parse_dial_modes(0x6d94, &data).unwrap(),
            stored_dial_mode_index: Some(2),
            shortcut_mask: None,
            flash_tap: None,
            editable_flash_tap: None,
            descriptor: Vec::new(),
            property_map: Some(SettingsResource {
                id: 0x6d67,
                data: vec![0x3d, 0xd4, 1, 0, 0x6c, 0, 2, 0, 0, 0],
            }),
            dial_table: Some(SettingsResource {
                id: 0x6d94,
                data: data.clone(),
            }),
        };
        let original = settings.editable_draft().unwrap();
        let mut draft = original.clone();
        assert!(draft.remove_dial_mode(1));
        assert_eq!(draft.dial_mode_index, Some(1));
        assert_eq!(draft.available_dial_modes().collect::<Vec<_>>(), [1, 5, 7]);
        let shrunk = patch_dial_modes(&settings, &original, &draft)
            .unwrap()
            .unwrap();
        assert_eq!(&shrunk.data[..4], &[0x16, 0, 2, 0]);
        assert_eq!(&shrunk.data[4..10], &data[4..10]);
        assert_eq!(&shrunk.data[10..16], &data[16..22]);
        let map = patch_properties(&settings, &original, &draft)
            .unwrap()
            .unwrap();
        assert_eq!(&map.data[6..10], &[1, 0, 0, 0]);
        let mut reduced = settings;
        reduced.dial_modes = draft.dial_modes.clone();
        reduced.stored_dial_mode_index = draft.dial_mode_index;
        reduced.dial_table = Some(shrunk);
        reduced.property_map = Some(map);
        let reduced_original = draft.clone();
        assert!(draft.add_dial_mode(1));
        assert!(!draft.add_dial_mode(1));
        assert!(!draft.add_dial_mode(14));
        let grown = patch_dial_modes(&reduced, &reduced_original, &draft)
            .unwrap()
            .unwrap();
        assert_eq!(&grown.data[16..22], &[1, 255, 0, 0, 255, 0]);
        assert!(draft.remove_dial_mode(1));
        assert_eq!(draft.dial_mode_index, Some(1));
        assert!(draft.remove_dial_mode(1));
        assert_eq!(draft.dial_mode_index, Some(0));
        assert!(!draft.remove_dial_mode(0));
        draft.dial_modes[0].rgba[3] = 0xff;
        assert!(matches!(
            patch_dial_modes(&reduced, &reduced_original, &draft),
            Err(Error::StoredSettingsProposal)
        ));
    }

    #[test]
    fn preserves_custom_dial_action_row_and_alpha_when_editing_color() {
        let data = vec![
            0x16, 0, 1, 0, 0, 0x80, 3, 2, 1, 1, 2, 0xa5, 0x34, 0x12, 0x80, 0x6d,
        ];
        let settings = StoredProfileSettings {
            profile: ProfileSlot {
                slot: 1,
                name: String::new(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d69,
            },
            indicators: Vec::new(),
            dial_modes: parse_dial_modes(0x6d94, &data).unwrap(),
            stored_dial_mode_index: None,
            shortcut_mask: None,
            flash_tap: None,
            editable_flash_tap: None,
            descriptor: Vec::new(),
            property_map: None,
            dial_table: Some(SettingsResource {
                id: 0x6d94,
                data: data.clone(),
            }),
        };
        let original = settings.editable_draft().unwrap();
        let mut draft = original.clone();
        assert!(!draft.can_reorder_dial_modes());
        draft.dial_modes[0].rgba = [4, 5, 6, 0x80];
        let actual = patch_dial_modes(&settings, &original, &draft)
            .unwrap()
            .unwrap();
        let mut expected = data;
        expected[6..9].copy_from_slice(&[6, 5, 4]);
        assert_eq!(actual.data, expected);
        draft.dial_modes[0].actions[0].trigger = 1;
        assert!(matches!(
            patch_dial_modes(&settings, &original, &draft),
            Err(Error::StoredSettingsProposal)
        ));
    }
}

use crate::{
    draft_review::{Choice, Conflict, Merge, conflict_row},
    language::Language,
};
use corsair_devices::{RapidTriggerEntry, RapidTriggerTable, iso_actuation_usage};
use eframe::egui;
use std::collections::BTreeMap;

use super::rapid_trigger_mode;

pub(super) struct ConflictReview {
    pub(super) saved: RapidTriggerTable,
    choices: Vec<Option<Choice>>,
}

impl ConflictReview {
    pub(super) fn new(saved: RapidTriggerTable) -> Self {
        Self {
            saved,
            choices: Vec::new(),
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        lang: Language,
        names: &[(u16, &'static str)],
        original: &[RapidTriggerEntry],
        draft: &BTreeMap<u8, RapidTriggerEntry>,
        editable: bool,
    ) -> (Option<BTreeMap<u8, RapidTriggerEntry>>, bool) {
        let Some(merged) = merge_changes(
            lang,
            names,
            original,
            &self.saved.entries,
            draft,
            &self.choices,
        ) else {
            return (None, true);
        };
        let Some(profile) = &self.saved.profile else {
            return (None, true);
        };
        self.choices.resize(merged.conflicts.len(), None);
        let resolved = self.choices.iter().all(Option::is_some);
        let viewport = ctx.content_rect();
        let review = egui::Modal::new(egui::Id::unique(("rapid-trigger-conflicts", profile.slot)))
            .show(ctx, |ui| {
                ui.set_width((viewport.width() - 48.0).clamp(270.0, 620.0));
                ui.heading(lang.text("Review keyboard changes", "Revisar cambios del teclado"));
                ui.strong(crate::profile_settings::slot_label(
                    lang,
                    std::slice::from_ref(profile),
                    profile.slot,
                ));
                ui.label(lang.text(
                    "Choose which value to keep for each setting that changed in both places.",
                    "Elige qué valor conservar en cada ajuste que cambió en ambos sitios.",
                ));
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height((viewport.height() - 205.0).clamp(100.0, 385.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, conflict) in merged.conflicts.into_iter().enumerate() {
                            ui.push_id(index, |ui| {
                                conflict_row(
                                    ui,
                                    lang,
                                    conflict,
                                    &mut self.choices[index],
                                    lang.text("Use keyboard value", "Usar valor del teclado"),
                                );
                            });
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    let back = ui
                        .button(lang.text("Back to editing", "Volver a la edición"))
                        .clicked();
                    let update = ui
                        .add_enabled(
                            editable && resolved,
                            egui::Button::new(lang.text("Update draft", "Actualizar borrador"))
                                .fill(ui.visuals().selection.bg_fill),
                        )
                        .clicked();
                    (update, back || update)
                })
                .inner
            });
        let changes = if review.inner.0 {
            merge_changes(
                lang,
                names,
                original,
                &self.saved.entries,
                draft,
                &self.choices,
            )
            .map(|merged| merged.changes)
        } else {
            None
        };
        (changes, review.inner.1 || review.should_close())
    }
}

pub(super) struct MergedChanges {
    pub(super) changes: BTreeMap<u8, RapidTriggerEntry>,
    pub(super) conflicts: Vec<Conflict>,
}

pub(super) fn merge_changes(
    lang: Language,
    names: &[(u16, &'static str)],
    original: &[RapidTriggerEntry],
    current: &[RapidTriggerEntry],
    draft: &BTreeMap<u8, RapidTriggerEntry>,
    choices: &[Option<Choice>],
) -> Option<MergedChanges> {
    let mut merge = Merge::new(choices);
    let mut changes = BTreeMap::new();
    for (&id, proposed) in draft {
        let before = original.iter().find(|entry| entry.key_id == id)?;
        let saved = current.iter().find(|entry| entry.key_id == id)?;
        let usage = iso_actuation_usage(id)?;
        let name = names.iter().find(|&&(key, _)| key == usage)?.1;
        let mode = merge.value(
            format!("{name} · {}", lang.text("Mode", "Modo")),
            (&before.mode, &saved.mode, &proposed.mode),
            |mode| rapid_trigger_mode(lang, *mode).to_owned(),
            true,
        );
        let mut sensitivity = |label, original, saved, draft| {
            merge.value(
                format!("{name} · {label}"),
                (original, saved, draft),
                |value| lang.distance(*value),
                (1..=10).contains(draft),
            )
        };
        let press_tenths_mm = sensitivity(
            lang.text("Press sensitivity", "Sensibilidad al pulsar"),
            &before.press_tenths_mm,
            &saved.press_tenths_mm,
            &proposed.press_tenths_mm,
        );
        let release_tenths_mm = sensitivity(
            lang.text("Release sensitivity", "Sensibilidad al soltar"),
            &before.release_tenths_mm,
            &saved.release_tenths_mm,
            &proposed.release_tenths_mm,
        );
        let merged = RapidTriggerEntry {
            mode,
            press_tenths_mm,
            release_tenths_mm,
            ..saved.clone()
        };
        if merged != *saved {
            changes.insert(id, merged);
        }
    }
    Some(MergedChanges {
        changes,
        conflicts: merge.into_conflicts(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard;
    use corsair_devices::{RapidTriggerMode, iso_actuation_key_id};
    use corsair_profiles::Layout;

    #[test]
    fn a_fresh_read_merges_fields_and_keeps_unedited_keyboard_values() {
        let w = RapidTriggerEntry {
            key_id: iso_actuation_key_id(0x1a).unwrap(),
            mode: RapidTriggerMode::Enabled,
            actuation_tenths_mm: 19,
            press_tenths_mm: 2,
            release_tenths_mm: 3,
        };
        let a = RapidTriggerEntry {
            key_id: iso_actuation_key_id(0x04).unwrap(),
            ..w.clone()
        };
        let proposed_w = RapidTriggerEntry {
            press_tenths_mm: 4,
            ..w.clone()
        };
        let proposed_a = RapidTriggerEntry {
            release_tenths_mm: 8,
            ..a.clone()
        };
        let saved_w = RapidTriggerEntry {
            mode: RapidTriggerMode::Continuous,
            actuation_tenths_mm: 25,
            release_tenths_mm: 6,
            ..w.clone()
        };
        let lang = Language::English;
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        let original = [w.clone(), a];
        let draft = BTreeMap::from([
            (w.key_id, proposed_w),
            (proposed_a.key_id, proposed_a.clone()),
        ]);
        let current = [saved_w.clone(), proposed_a];
        let merged = merge_changes(lang, &names, &original, &current, &draft, &[]).unwrap();
        assert!(merged.conflicts.is_empty());
        assert_eq!(
            merged.changes,
            BTreeMap::from([(
                w.key_id,
                RapidTriggerEntry {
                    press_tenths_mm: 4,
                    ..saved_w
                }
            )]),
        );
        assert!(merge_changes(lang, &names, &original, &current[..1], &draft, &[]).is_none());
    }

    #[test]
    fn conflict_choices_only_update_the_overlapping_setting() {
        let w = RapidTriggerEntry {
            key_id: iso_actuation_key_id(0x1a).unwrap(),
            mode: RapidTriggerMode::Enabled,
            actuation_tenths_mm: 19,
            press_tenths_mm: 2,
            release_tenths_mm: 3,
        };
        let original = [w.clone()];
        let current = [RapidTriggerEntry {
            press_tenths_mm: 5,
            ..w.clone()
        }];
        let draft = BTreeMap::from([(
            w.key_id,
            RapidTriggerEntry {
                press_tenths_mm: 7,
                release_tenths_mm: 9,
                ..w.clone()
            },
        )]);
        let lang = Language::Spanish;
        let names = keyboard::named_keys(Layout::IsoEs, lang);
        for (choice, press) in [(Choice::Saved, 5), (Choice::Draft, 7)] {
            let merged =
                merge_changes(lang, &names, &original, &current, &draft, &[Some(choice)]).unwrap();
            assert_eq!(merged.conflicts.len(), 1);
            assert_eq!(merged.conflicts[0].setting, "W · Sensibilidad al pulsar");
            assert_eq!(merged.conflicts[0].original, "0,2 mm");
            assert_eq!(merged.conflicts[0].saved, "0,5 mm");
            assert_eq!(merged.conflicts[0].draft, "0,7 mm");
            assert_eq!(
                merged.changes[&w.key_id],
                RapidTriggerEntry {
                    press_tenths_mm: press,
                    release_tenths_mm: 9,
                    ..w.clone()
                }
            );
        }
    }
}

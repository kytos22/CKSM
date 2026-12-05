use super::{
    AnimatedLightingControls, LightingEffect, RANDOM_COLOR, SPECIFIED_COLOR, animation_controls,
    encode_animation, lighting_layer,
};
use crate::Error;

// Key order from the onboard static and Watercolor effects of the K70 PRO TKL ISO.
const ISO_SOLID_KEYS: [u8; 87] = [
    0x29, 0x3a, 0x3b, 0x3c, 0x3d, 0x3e, 0x3f, 0x40, 0x41, 0x42, 0x43, 0x44, 0x35, 0x1e, 0x1f, 0x20,
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2d, 0x2b, 0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18,
    0x0c, 0x12, 0x13, 0x2f, 0x39, 0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34,
    0x6a, 0x64, 0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0x69, 0x6c, 0x6b, 0x2c,
    0x6f, 0x65, 0x45, 0x49, 0x4a, 0x4b, 0x30, 0x32, 0x28, 0x2e, 0x2a, 0x4c, 0x4d, 0x4e, 0x6e, 0x6d,
    0x52, 0x50, 0x51, 0x4f, 0x7c, 0x7a, 0x82,
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LightingPreset {
    Static {
        rgb: [u8; 3],
    },
    Animated {
        effect: LightingEffect,
        controls: AnimatedLightingControls,
    },
}

impl LightingPreset {
    pub const EFFECTS: [LightingEffect; 8] = [
        LightingEffect::Static,
        LightingEffect::Watercolor,
        LightingEffect::SpiralRainbow,
        LightingEffect::Rain,
        LightingEffect::RainbowWave,
        LightingEffect::ColorWave,
        LightingEffect::ColorShift,
        LightingEffect::ColorPulse,
    ];

    pub fn for_effect(effect: LightingEffect) -> Option<Self> {
        if effect == LightingEffect::Static {
            return Some(Self::Static { rgb: [255; 3] });
        }
        let (_, controls) = animation_template(effect)?;
        Some(Self::Animated { effect, controls })
    }

    pub fn effect(&self) -> LightingEffect {
        match self {
            Self::Static { .. } => LightingEffect::Static,
            Self::Animated { effect, .. } => *effect,
        }
    }

    pub(crate) fn preset_bytes(&self) -> Result<Vec<u8>, Error> {
        match self {
            Self::Static { rgb: [r, g, b] } => {
                let mut bytes = vec![0x7e, 0x20, SPECIFIED_COLOR, 0, 0, 0, 1, 0xff, *b, *g, *r];
                bytes.push(ISO_SOLID_KEYS.len() as u8);
                bytes.extend(ISO_SOLID_KEYS);
                Ok(bytes)
            }
            Self::Animated { effect, controls } => {
                let (bytes, defaults) =
                    animation_template(*effect).ok_or(Error::LightingPresetProposal)?;
                encode_animation(*effect, bytes, &defaults, controls)
                    .map_err(|_| Error::LightingPresetProposal)
            }
        }
    }
}

fn animation_template(effect: LightingEffect) -> Option<(Vec<u8>, AnimatedLightingControls)> {
    use LightingEffect::{
        ColorPulse, ColorShift, ColorWave, Rain, RainbowWave, SpiralRainbow, Watercolor,
    };
    let (code, direction) = match effect {
        Watercolor => ([0x22, 0x00], 0),
        SpiralRainbow => ([0x87, 0xab], 6),
        Rain => ([0x7e, 0xa0], 1),
        RainbowWave => ([0x4c, 0xb9], 4),
        ColorWave => ([0xff, 0x7b], 4),
        ColorShift => ([0xfa, 0xa5], 0),
        ColorPulse => ([0x4f, 0xad], 0),
        _ => return None,
    };
    let mut bytes = code.to_vec();
    if effect == Watercolor {
        bytes.extend([RANDOM_COLOR | SPECIFIED_COLOR, 4, direction, 0, 1]);
        bytes.extend([0xff; 4]);
        bytes.push(ISO_SOLID_KEYS.len() as u8);
        bytes.extend(ISO_SOLID_KEYS);
    } else {
        // Reuse the board's observed 93-ID animation map for the full-board
        // Shift and Pulse presets. Their own physical key order has not been captured.
        bytes.extend([RANDOM_COLOR, 4, direction, 0, 0, 93]);
        bytes.extend(0x04..=0x45);
        bytes.extend(0x49..=0x52);
        bytes.extend([0x64, 0x65]);
        bytes.extend(0x69..=0x6f);
        bytes.extend(0x73..=0x77);
        bytes.extend([0x7a, 0x7c, 0x82]);
    }
    let layer = lighting_layer(0, 8, &bytes).ok()?;
    let controls = animation_controls(&layer, &bytes)?;
    Some((bytes, controls))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_decode_to_the_captured_effects_and_key_counts() {
        for effect in LightingPreset::EFFECTS {
            let preset = LightingPreset::for_effect(effect).unwrap();
            let bytes = preset.preset_bytes().unwrap();
            let layer = lighting_layer(0, 8, &bytes).unwrap();
            assert_eq!(layer.effect, effect);
            let keys = layer.parameters.unwrap().key_ids;
            let count = if matches!(effect, LightingEffect::Static | LightingEffect::Watercolor) {
                87
            } else {
                93
            };
            assert_eq!(keys.len(), count);
            assert_eq!(
                keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
                count
            );
        }
    }

    #[test]
    fn shift_and_pulse_encode_two_palette_modes_without_direction() {
        for (effect, code) in [
            (LightingEffect::ColorShift, [0xfa, 0xa5]),
            (LightingEffect::ColorPulse, [0x4f, 0xad]),
        ] {
            let random = LightingPreset::for_effect(effect).unwrap();
            let raw = random.preset_bytes().unwrap();
            assert_eq!(raw[..2], code);
            assert_eq!(&raw[2..8], &[2, 4, 0, 0, 0, 93]);
            assert_eq!(raw.len(), 101);
            let LightingPreset::Animated { mut controls, .. } = random else {
                panic!("expected animated preset");
            };
            assert!(effect.has_two_color_modes());
            assert_eq!(controls.direction, None);
            assert_eq!(controls.random_colors, Some(true));
            controls.speed = 3;
            controls.random_colors = Some(false);
            controls.colors = Some(vec![[1, 2, 3], [4, 5, 6]]);
            let fixed = LightingPreset::Animated {
                effect,
                controls: controls.clone(),
            };
            let fixed = fixed.preset_bytes().unwrap();
            assert_eq!(fixed.len(), 109);
            assert_eq!(
                &fixed[2..16],
                &[1, 3, 0, 0, 2, 255, 3, 2, 1, 255, 6, 5, 4, 93]
            );
            assert_eq!(&fixed[16..], &raw[8..]);
            let current = lighting_layer(0, 8, &fixed).unwrap();
            assert_eq!(animation_controls(&current, &fixed), Some(controls.clone()));
            let mut stored = fixed;
            stored[2] |= 0x10;
            stored[4] = 0xfe;
            stored[5] = 0x8c;
            let stored_layer = lighting_layer(0, 8, &stored).unwrap();
            let current = animation_controls(&stored_layer, &stored).unwrap();
            let mut random = current.clone();
            random.random_colors = Some(true);
            random.colors = None;
            let converted = encode_animation(effect, stored.clone(), &current, &random).unwrap();
            assert_eq!(&converted[2..8], &[0x12, 3, 0xfe, 0x8c, 0, 93]);
            assert_eq!(&converted[8..], &stored[16..]);
            assert!(animation_controls(&lighting_layer(0, 0, &stored).unwrap(), &stored).is_none());
            controls.direction = Some(4);
            let invalid = LightingPreset::Animated { effect, controls };
            assert!(invalid.preset_bytes().is_err());
        }
    }
    #[test]
    fn animated_presets_validate_the_selected_controls() {
        let effect = LightingEffect::ColorWave;
        let Some(LightingPreset::Animated { mut controls, .. }) =
            LightingPreset::for_effect(effect)
        else {
            panic!("Color Wave preset is missing");
        };
        controls.speed = 5;
        controls.direction = Some(2);
        controls.colors = Some(vec![[18, 105, 212], [212, 41, 142]]);
        controls.random_colors = Some(false);
        let mut preset = LightingPreset::Animated {
            effect,
            controls: controls.clone(),
        };
        let bytes = preset.preset_bytes().unwrap();
        let layer = lighting_layer(0, 8, &bytes).unwrap();
        assert_eq!(animation_controls(&layer, &bytes), Some(controls));
        if let LightingPreset::Animated { controls, .. } = &mut preset {
            controls.direction = Some(7);
        }
        assert!(matches!(
            preset.preset_bytes(),
            Err(Error::LightingPresetProposal)
        ));
        assert!(LightingPreset::for_effect(LightingEffect::Unknown).is_none());
    }
}

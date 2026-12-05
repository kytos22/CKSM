use crate::{Error, OnboardColor, ProfileSlot};
use corsair_protocol::REPORT_BYTES;
use serde::Serialize;

mod preset;
pub use preset::LightingPreset;

const SPECIFIED_COLOR: u8 = 0x01;
const RANDOM_COLOR: u8 = 0x02;
const PALETTE_OFFSET: usize = 7;
const COLOR_BYTES: usize = 4;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StoredLighting {
    pub profile: ProfileSlot,
    pub layers: Vec<LightingLayer>,
    #[serde(skip)]
    pub(crate) editable_color: Option<OnboardColor>,
    #[serde(skip)]
    pub(crate) descriptor: Vec<u8>,
    #[serde(skip)]
    pub(crate) index: Vec<u8>,
    #[serde(skip)]
    pub(crate) resource_bytes: Vec<Vec<u8>>,
    #[serde(skip)]
    pub(crate) static_layers: Option<Vec<StaticLightingLayer>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaticLightingLayer {
    pub resource: u16,
    pub rgb: [u8; 3],
    pub key_ids: Vec<u8>,
}

/// Convert an ISO physical keyboard usage to a stored lighting key ID.
pub fn iso_lighting_key_id(usage: u16) -> Option<u8> {
    match usage {
        0x04..=0x30 | 0x32..=0x45 | 0x49..=0x52 | 0x64 | 0x65 => Some(usage as u8),
        0xe0 => Some(0x69),
        0xe1 => Some(0x6a),
        0xe2 => Some(0x6b),
        0xe3 => Some(0x6c),
        0xe4 => Some(0x6d),
        0xe5 => Some(0x6e),
        0xe6 => Some(0x6f),
        0x409 => Some(0x7a),
        _ => None,
    }
}

pub(super) fn mapped_lighting_key(key_id: u8) -> bool {
    matches!(key_id, 0x69..=0x6f | 0x7a) || iso_lighting_key_id(u16::from(key_id)) == Some(key_id)
}

impl StoredLighting {
    pub fn editable_color(&self) -> Option<&OnboardColor> {
        self.editable_color.as_ref()
    }

    pub fn editable_static_layers(&self) -> Option<&[StaticLightingLayer]> {
        self.static_layers.as_deref()
    }

    pub fn editable_animation(&self, index: usize) -> Option<AnimatedLightingControls> {
        let layer = self.layers.get(index)?;
        if self
            .layers
            .iter()
            .filter(|other| other.resource == layer.resource)
            .count()
            != 1
        {
            return None;
        }
        animation_controls(layer, self.resource_bytes.get(index)?)
    }

    pub(super) fn patch_animation(
        &self,
        index: usize,
        proposed: &AnimatedLightingControls,
    ) -> Result<Vec<u8>, Error> {
        let current = self
            .editable_animation(index)
            .ok_or(Error::AnimatedLightingProposal)?;
        encode_animation(
            self.layers[index].effect,
            self.resource_bytes[index].clone(),
            &current,
            proposed,
        )
    }

    pub fn update_verified_color(&mut self, color: OnboardColor) {
        if self.profile == color.profile
            && self.editable_color.is_some()
            && let [layer] = self.layers.as_mut_slice()
            && let Some(parameters) = &mut layer.parameters
            && let [entry] = parameters.colors.as_mut_slice()
        {
            let [r, g, b] = color.color();
            [entry[0], entry[1], entry[2]] = [r, g, b];
            if let [bytes] = self.resource_bytes.as_mut_slice() {
                bytes[8..11].copy_from_slice(&[b, g, r]);
            }
            if let Some([layer]) = self.static_layers.as_deref_mut() {
                layer.rgb = [r, g, b];
            }
            self.editable_color = Some(color);
        }
    }
}

fn animation_controls(layer: &LightingLayer, bytes: &[u8]) -> Option<AnimatedLightingControls> {
    let parameters = layer.parameters.as_ref()?;
    let wire_colors = usize::from(*bytes.get(PALETTE_OFFSET - 1)?);
    if layer.activation_flags != 8
        || bytes.len() > REPORT_BYTES - 8
        || bytes.len() <= PALETTE_OFFSET + COLOR_BYTES * wire_colors
        || parameters.colors.len() != wire_colors
        || !matches!(
            layer.effect,
            LightingEffect::Watercolor
                | LightingEffect::SpiralRainbow
                | LightingEffect::Rain
                | LightingEffect::RainbowWave
                | LightingEffect::ColorWave
                | LightingEffect::ColorShift
                | LightingEffect::ColorPulse
        )
        || !(3..=5).contains(&parameters.speed)
    {
        return None;
    }
    let direction = layer
        .animation_directions()
        .contains(&parameters.direction)
        .then_some(parameters.direction);
    let random = parameters.flags & RANDOM_COLOR != 0;
    let watercolor_palette = layer.effect == LightingEffect::Watercolor
        && parameters.flags & SPECIFIED_COLOR != 0
        && parameters.colors.len() == 1;
    let two_color_palette =
        layer.effect.has_two_color_modes() && !random && parameters.colors.len() == 2;
    let color_mode = parameters.flags & (SPECIFIED_COLOR | RANDOM_COLOR);
    let can_switch_two_color_mode = layer.effect.has_two_color_modes()
        && matches!(
            (color_mode, wire_colors),
            (RANDOM_COLOR, 0) | (SPECIFIED_COLOR, 2)
        );
    Some(AnimatedLightingControls {
        speed: parameters.speed,
        direction,
        colors: (watercolor_palette || two_color_palette).then(|| {
            parameters
                .colors
                .iter()
                .map(|&[r, g, b, _]| [r, g, b])
                .collect()
        }),
        random_colors: (watercolor_palette || can_switch_two_color_mode).then_some(random),
    })
}

fn encode_animation(
    effect: LightingEffect,
    mut bytes: Vec<u8>,
    current: &AnimatedLightingControls,
    proposed: &AnimatedLightingControls,
) -> Result<Vec<u8>, Error> {
    let invalid = || Error::AnimatedLightingProposal;
    let two_color_mode = effect.has_two_color_modes() && current.random_colors.is_some();
    let color_count = proposed.colors.as_ref().map(Vec::len);
    let compatible_colors = if two_color_mode {
        matches!(
            (proposed.random_colors, color_count),
            (Some(true), None) | (Some(false), Some(2))
        )
    } else {
        current.colors.as_ref().map(Vec::len) == color_count
    };
    if !(3..=5).contains(&proposed.speed)
        || current.direction.is_some() != proposed.direction.is_some()
        || proposed
            .direction
            .is_some_and(|direction| !effect.animation_directions().contains(&direction))
        || current.random_colors.is_some() != proposed.random_colors.is_some()
        || !compatible_colors
    {
        return Err(invalid());
    }
    bytes[3] = proposed.speed;
    if let Some(direction) = proposed.direction {
        bytes[4] = direction;
    }
    if let Some(random) = proposed.random_colors {
        if two_color_mode {
            bytes[2] &= !(SPECIFIED_COLOR | RANDOM_COLOR);
            bytes[2] |= if random {
                RANDOM_COLOR
            } else {
                SPECIFIED_COLOR
            };
        } else {
            bytes[2] = (bytes[2] & !RANDOM_COLOR) | (u8::from(random) << 1);
        }
    }
    if let Some(colors) = proposed.colors.as_deref() {
        replace_animation_palette(&mut bytes, colors);
    } else if two_color_mode {
        replace_animation_palette(&mut bytes, &[]);
    }
    if bytes.len() > REPORT_BYTES - 8 {
        return Err(invalid());
    }
    Ok(bytes)
}

fn replace_animation_palette(bytes: &mut Vec<u8>, colors: &[[u8; 3]]) {
    let old_count = usize::from(bytes[PALETTE_OFFSET - 1]);
    let old_end = PALETTE_OFFSET + old_count * COLOR_BYTES;
    let old_palette = &bytes[PALETTE_OFFSET..old_end];
    let new_palette: Vec<_> = colors
        .iter()
        .enumerate()
        .flat_map(|(index, &[r, g, b])| {
            let alpha = old_palette
                .get(index * COLOR_BYTES)
                .copied()
                .unwrap_or(0xff);
            [alpha, b, g, r]
        })
        .collect();
    bytes.splice(PALETTE_OFFSET..old_end, new_palette);
    bytes[PALETTE_OFFSET - 1] = colors.len() as u8;
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LightingLayer {
    pub resource: u16,
    pub activation_flags: u16,
    pub effect_code: u16,
    pub effect: LightingEffect,
    pub bytes: usize,
    pub parameters: Option<LightingParameters>,
}

impl LightingLayer {
    /// Directions offered by Corsair Web Hub for these onboard animations.
    pub fn animation_directions(&self) -> &'static [u8] {
        self.effect.animation_directions()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnimatedLightingControls {
    pub speed: u8,
    pub direction: Option<u8>,
    pub colors: Option<Vec<[u8; 3]>>,
    pub random_colors: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LightingParameters {
    pub flags: u8,
    pub speed: u8,
    pub direction: u8,
    pub colors: Vec<[u8; 4]>,
    pub key_ids: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightingEffect {
    SpiralRainbow,
    ColorWave,
    Visor,
    Rain,
    TypeRipple,
    TypeGradient,
    RainbowWave,
    ColorShift,
    ColorPulse,
    Static,
    Solid,
    Gradient,
    Ripple,
    Wave,
    Horizon,
    Watercolor,
    Type,
    RainbowLighting,
    Unknown,
}

impl LightingEffect {
    pub fn has_two_color_modes(self) -> bool {
        matches!(
            self,
            Self::Rain | Self::ColorWave | Self::ColorShift | Self::ColorPulse
        )
    }

    /// Directions offered by Corsair Web Hub for these onboard animations.
    pub fn animation_directions(self) -> &'static [u8] {
        match self {
            Self::SpiralRainbow => &[6, 7],
            Self::RainbowWave | Self::ColorWave => &[1, 2, 4, 5],
            _ => &[],
        }
    }
}

pub(super) fn lighting_index(index: u16, data: &[u8]) -> Result<Vec<(u16, u16)>, Error> {
    let [0x69, 0x6c, count_low, count_high, entries @ ..] = data else {
        return Err(Error::MemoryFormat(index));
    };
    if entries.len() != 4 * usize::from(u16::from_le_bytes([*count_low, *count_high])) {
        return Err(Error::MemoryFormat(index));
    }
    Ok(entries
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[flags_lo, flags_hi, id_lo, id_hi]| {
            (
                u16::from_le_bytes([flags_lo, flags_hi]),
                u16::from_le_bytes([id_lo, id_hi]),
            )
        })
        .collect())
}

pub(super) fn lighting_layer(
    resource: u16,
    activation_flags: u16,
    data: &[u8],
) -> Result<LightingLayer, Error> {
    let Some(&[lo, hi]) = data.first_chunk() else {
        return Err(Error::MemoryFormat(resource));
    };
    let effect = match [lo, hi] {
        [0x87, 0xab] => LightingEffect::SpiralRainbow,
        [0xff, 0x7b] => LightingEffect::ColorWave,
        [0xc0, 0x90] => LightingEffect::Visor,
        [0x7e, 0xa0] => LightingEffect::Rain,
        [0xa2, 0x09] => LightingEffect::TypeRipple,
        [0xf9, 0xb1] => LightingEffect::TypeGradient,
        [0x4c, 0xb9] => LightingEffect::RainbowWave,
        [0xfa, 0xa5] => LightingEffect::ColorShift,
        [0x4f, 0xad] => LightingEffect::ColorPulse,
        [0x7e, 0x20] => LightingEffect::Static,
        [0x87, 0x00] => LightingEffect::Solid,
        [0xf4, 0xeb] => LightingEffect::Gradient,
        [0xae, 0x0a] => LightingEffect::Ripple,
        [0xea, 0x1f] => LightingEffect::Wave,
        [0x65, 0x00] => LightingEffect::Horizon,
        [0x22, 0x00] => LightingEffect::Watercolor,
        [0x28, 0x00] => LightingEffect::Type,
        [0x02, 0xa4] => LightingEffect::RainbowLighting,
        _ => LightingEffect::Unknown,
    };
    let parameters = (effect != LightingEffect::Unknown)
        .then(|| decode_parameters(resource, &data[2..]))
        .transpose()?;
    Ok(LightingLayer {
        resource,
        activation_flags,
        effect_code: u16::from_le_bytes([lo, hi]),
        effect,
        bytes: data.len(),
        parameters,
    })
}

fn decode_parameters(resource: u16, data: &[u8]) -> Result<LightingParameters, Error> {
    let invalid = || Error::MemoryFormat(resource);
    let [flags, speed, direction, _, colors, payload @ ..] = data else {
        return Err(invalid());
    };
    let (colors, tail) = payload
        .split_at_checked(4 * usize::from(*colors))
        .ok_or_else(invalid)?;
    let [count, keys @ ..] = tail else {
        return Err(invalid());
    };
    if usize::from(*count) != keys.len() {
        return Err(invalid());
    }
    Ok(LightingParameters {
        flags: *flags,
        speed: *speed,
        direction: *direction,
        colors: colors
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[a, b, g, r]| [r, g, b, a])
            .collect(),
        key_ids: keys.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animation(bytes: &[u8]) -> StoredLighting {
        StoredLighting {
            profile: ProfileSlot {
                slot: 1,
                name: String::new(),
                descriptor_resource: 0x6d60,
                primary_actuation_resource: 0x6d61,
            },
            layers: vec![lighting_layer(0x6d91, 8, bytes).unwrap()],
            editable_color: None,
            descriptor: Vec::new(),
            index: Vec::new(),
            resource_bytes: vec![bytes.to_vec()],
            static_layers: None,
        }
    }

    #[test]
    fn rain_and_color_wave_round_trip_between_random_and_two_fixed_colors() {
        for (code, direction) in [([0x7e, 0xa0], 1), ([0xff, 0x7b], 4)] {
            let original = [code[0], code[1], 0x82, 4, direction, 0x77, 0, 2, 0x21, 0x08];
            let effect = animation(&original);
            let random = effect.editable_animation(0).unwrap();
            assert_eq!(random.random_colors, Some(true));
            assert!(random.colors.is_none());

            let mut fixed = random.clone();
            fixed.random_colors = Some(false);
            assert!(effect.patch_animation(0, &fixed).is_err());
            fixed.colors = Some(vec![[0x12, 0x69, 0xd4], [0xd4, 0x29, 0x8e]]);
            let fixed_bytes = effect.patch_animation(0, &fixed).unwrap();
            assert_eq!(fixed_bytes.len(), original.len() + 8);
            assert_eq!(
                &fixed_bytes[..7],
                &[code[0], code[1], 0x81, 4, direction, 0x77, 2]
            );
            assert_eq!(
                &fixed_bytes[7..],
                &[
                    0xff, 0xd4, 0x69, 0x12, 0xff, 0x8e, 0x29, 0xd4, 2, 0x21, 0x08
                ]
            );
            let saved = animation(&fixed_bytes);
            assert_eq!(saved.editable_animation(0), Some(fixed.clone()));
            assert_eq!(saved.patch_animation(0, &random).unwrap(), original);

            fixed.random_colors = Some(true);
            assert!(saved.patch_animation(0, &fixed).is_err());
        }
    }

    #[test]
    fn keeps_overlay_order_and_reads_saved_color_and_key_ids() {
        let index = [0x69, 0x6c, 2, 0, 8, 0, 0x91, 0x6d, 8, 0, 0x92, 0x6d];
        assert_eq!(
            lighting_index(9, &index).unwrap(),
            [(8, 0x6d91), (8, 0x6d92)]
        );
        assert!(lighting_index(9, &index[..11]).is_err());
        let data = [
            0x7e, 0x20, 1, 0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff, 2, 0x21, 8,
        ];
        let effect = lighting_layer(0x6d91, 8, &data).unwrap();
        assert_eq!(effect.effect, LightingEffect::Static);
        let settings = effect.parameters.unwrap();
        assert_eq!(settings.colors, [[255, 255, 255, 255]]);
        assert_eq!(settings.key_ids, [0x21, 8]);
        assert!(lighting_layer(0x6d91, 8, &data[..13]).is_err());
    }

    #[test]
    fn distinguishes_animated_and_unknown_effect_types() {
        let data = [0xff, 0x7b, 2, 4, 4, 0, 0, 2, 4, 5];
        let layer = lighting_layer(1, 8, &data).unwrap();
        assert_eq!(layer.effect, LightingEffect::ColorWave);
        let settings = layer.parameters.unwrap();
        assert_eq!((settings.speed, settings.direction), (4, 4));
        assert!(settings.colors.is_empty());
        assert_eq!(settings.key_ids, [4, 5]);
        assert!(
            lighting_layer(1, 8, &[0x59, 0xff])
                .unwrap()
                .parameters
                .is_none()
        );
    }
}

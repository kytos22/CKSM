use crate::peripherals::AstroEqBand;
use std::f64::consts::TAU;

const MODEL_SAMPLE_RATE_HZ: f64 = 48_000.0;
const MIN_HZ: u16 = 20;
const MAX_HZ: u16 = 20_000;
const SAMPLE_INTERVALS: u32 = 128;

struct Peak {
    center_cos: f64,
    numerator_scale: f64,
    denominator_scale: f64,
}

/// Estimate the combined response of peaking filters at a modeled 48 kHz rate.
///
/// The filter model follows the W3C Audio EQ Cookbook and does not measure the
/// device DSP. A nonzero gain with an unknown Q makes the estimate unavailable.
pub(super) fn estimate(bands: &[AstroEqBand; 10]) -> Option<Vec<(f32, f32)>> {
    let min_hz = f64::from(MIN_HZ);
    let frequency_ratio = f64::from(MAX_HZ) / min_hz;
    let mut frequencies: Vec<f32> = (0..=SAMPLE_INTERVALS)
        .map(|index| {
            let fraction = f64::from(index) / f64::from(SAMPLE_INTERVALS);
            (min_hz * frequency_ratio.powf(fraction)) as f32
        })
        .collect();
    let mut peaks = Vec::with_capacity(bands.len());
    for band in bands {
        if !(MIN_HZ..=MAX_HZ).contains(&band.frequency) || !(-120..=120).contains(&band.gain_steps)
        {
            return None;
        }
        if band.gain_steps == 0 {
            continue;
        }
        if band.q_steps == 0 {
            return None;
        }

        frequencies.push(f32::from(band.frequency));
        let w0 = TAU * f64::from(band.frequency) / MODEL_SAMPLE_RATE_HZ;
        let q = f64::from(band.q_steps) / 32.0;
        let gain_db = f64::from(band.gain_steps) / 20.0;
        let (center_sin, center_cos) = w0.sin_cos();
        let alpha = center_sin / (2.0 * q);
        let amplitude = 10.0_f64.powf(gain_db / 40.0);
        peaks.push(Peak {
            center_cos,
            numerator_scale: alpha * amplitude,
            denominator_scale: alpha / amplitude,
        });
    }

    frequencies.sort_unstable_by(f32::total_cmp);
    frequencies.dedup();
    Some(
        frequencies
            .into_iter()
            .map(|frequency| {
                let w = TAU * f64::from(frequency) / MODEL_SAMPLE_RATE_HZ;
                let (sin, cos) = w.sin_cos();
                let gain_db = peaks
                    .iter()
                    .map(|peak| {
                        // The common phase and factor of two cancel when
                        // evaluating the biquad numerator and denominator.
                        let distance = (cos - peak.center_cos).powi(2);
                        let numerator = distance + (peak.numerator_scale * sin).powi(2);
                        let denominator = distance + (peak.denominator_scale * sin).powi(2);
                        10.0 * (numerator / denominator).log10()
                    })
                    .sum::<f64>();
                (frequency, gain_db as f32)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: AstroEqBand = AstroEqBand {
        frequency: 1_000,
        q_steps: 0,
        gain_steps: 0,
    };

    fn band(frequency: u16, gain_steps: i8, q_steps: u16) -> AstroEqBand {
        AstroEqBand {
            frequency,
            q_steps,
            gain_steps,
        }
    }

    #[test]
    fn neutral_bands_with_zero_q_have_an_ordered_flat_response() {
        let response = estimate(&[FLAT; 10]).unwrap();
        assert_eq!(response.len(), SAMPLE_INTERVALS as usize + 1);
        assert_eq!(response.first(), Some(&(20.0, 0.0)));
        assert_eq!(response.last(), Some(&(20_000.0, 0.0)));
        assert!(response.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(response.iter().all(|&(_, gain)| gain == 0.0));
    }

    #[test]
    fn includes_the_exact_peaking_frequency_and_gain() {
        let mut bands = [FLAT; 10];
        bands[0] = band(1234, 120, 32);
        let response = estimate(&bands).unwrap();
        let (frequency, gain) = response
            .iter()
            .copied()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert_eq!(frequency, 1234.0);
        assert!((gain - 6.0).abs() < 1e-5);
    }

    #[test]
    fn opposite_filters_with_equal_centers_and_q_cancel() {
        let mut bands = [FLAT; 10];
        bands[0] = band(1234, 80, 63);
        bands[1] = band(1234, -80, 63);
        let response = estimate(&bands).unwrap();
        assert_eq!(response.iter().filter(|&&(hz, _)| hz == 1234.0).count(), 1);
        assert!(response.iter().all(|&(_, gain)| gain.abs() < 1e-5));
    }

    #[test]
    fn lower_q_has_wider_positive_gain_away_from_the_center() {
        let mut bands = [FLAT; 10];
        bands[0] = band(1_000, 120, 16);
        let broad = estimate(&bands).unwrap();
        bands[0].q_steps = 128;
        let narrow = estimate(&bands).unwrap();
        let off_center = broad.iter().position(|&(hz, _)| hz > 1_500.0).unwrap();
        assert_eq!(broad[off_center].0, narrow[off_center].0);
        assert!(broad[off_center].1 > narrow[off_center].1);
        assert!(narrow[off_center].1 > 0.0);
    }

    #[test]
    fn unavailable_for_unknown_active_q_or_invalid_band_values() {
        let mut bands = [FLAT; 10];
        for invalid in [band(1000, 1, 0), band(19, 0, 32), band(1000, 121, 32)] {
            bands[0] = invalid;
            assert!(estimate(&bands).is_none());
        }
    }
}

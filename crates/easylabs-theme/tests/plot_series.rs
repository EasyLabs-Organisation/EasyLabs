//! The colours of the curves are told apart by eyes that see red, green or blue weakly as well.
//! This holds for the first ones of every theme: whoever draws a few things that differ takes
//! those.

use easylabs_theme::{DesignTokens, Rgba8, ThemeKind};

/// What eyes see of a colour in linear light: every colour, or without the cones for red, for
/// green or for blue (Machado, Oliveira and Fernandes, "A Physiologically-based Model for
/// Simulation of Color Vision Deficiency", 2009, at full severity).
const EYES: [[[f64; 3]; 3]; 4] = [
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ],
    [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ],
    [
        [1.255_528, -0.076_749, -0.178_779],
        [-0.078_411, 0.930_809, 0.147_602],
        [0.004_733, 0.691_367, 0.303_900],
    ],
];

/// One part of a colour in linear light.
fn linear(part: u8) -> f64 {
    let part = f64::from(part) / 255.0;
    if part <= 0.040_45 {
        part / 12.92
    } else {
        ((part + 0.055) / 1.055).powf(2.4)
    }
}

/// A colour in linear light in OKLab (Björn Ottosson, 2020), where the same distance looks
/// about the same everywhere.
fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

/// How far `a` and `b` lie apart for the eyes that tell them apart worst.
fn apart(a: Rgba8, b: Rgba8) -> f64 {
    let seen = |color: Rgba8, eyes: &[[f64; 3]; 3]| {
        let light = [color.r, color.g, color.b].map(linear);
        let part = |row: [f64; 3]| row[0] * light[0] + row[1] * light[1] + row[2] * light[2];
        oklab(eyes.map(|row| part(row).clamp(0.0, 1.0)))
    };
    let distance = |eyes: &[[f64; 3]; 3]| {
        let (a, b) = (seen(a, eyes), seen(b, eyes));
        let squares = a.iter().zip(b).map(|(a, b)| (a - b).powi(2));
        squares.sum::<f64>().sqrt()
    };
    EYES.iter().map(distance).fold(f64::INFINITY, f64::min)
}

#[test]
fn the_first_curves_are_told_apart_by_eyes_that_see_colours_weakly() {
    let tokens = DesignTokens::builtin().unwrap();
    // From about 0.02 on a difference is seen at all.
    for (count, least) in [(2, 0.08), (3, 0.05), (4, 0.03)] {
        for kind in ThemeKind::ALL {
            let first = &tokens.palette(kind).plot_series[..count];
            for (at, one) in first.iter().enumerate() {
                for other in &first[at + 1..] {
                    let apart = apart(*one, *other);
                    assert!(
                        apart >= least,
                        "{kind}: of the first {count}, {one} and {other} lie {apart:.3} apart"
                    );
                }
            }
        }
    }
}

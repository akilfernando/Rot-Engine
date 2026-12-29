use super::*;
use crate::{Texture, TextureFormat, TextureMip, TextureRole, TextureSampling};

fn flat(size: [f32; 2], height: f32, columns: usize, rows: usize) -> Terrain {
    Terrain::flat(size, height, columns, rows).unwrap()
}

/// 64-bit FNV-1a over the stored heights.
fn sum(terrain: &Terrain) -> u64 {
    terrain
        .heights
        .iter()
        .flat_map(|height| height.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn grey(width: u32, height: u32, at: impl Fn(u32, u32) -> u8) -> TerrainPicture {
    let bytes = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| at(x, y))
        .collect();
    TerrainPicture::from_texture(&texture(TextureFormat::R8Unorm, width, height, bytes)).unwrap()
}

fn texture(format: TextureFormat, width: u32, height: u32, bytes: Vec<u8>) -> Texture {
    Texture {
        role: TextureRole::BaseColor,
        sampling: TextureSampling::default(),
        width,
        height,
        format,
        mips: vec![TextureMip {
            width,
            height,
            bytes,
        }],
    }
}

fn shaped(terrain: &Terrain, shape: &TerrainShape) -> ShapedTerrain {
    terrain
        .shaped(Some(shape), None, &mut |_| true)
        .unwrap()
        .expect("never stopped")
}

fn noise(noise: TerrainNoise, height: f32) -> TerrainShape {
    TerrainShape::Noise { noise, height }
}

fn erosion(passes: u32) -> TerrainShape {
    TerrainShape::Erosion {
        erosion: TerrainErosion::DEFAULT,
        strength: 0.5,
        passes,
    }
}

fn stamp(terrain: &Terrain, brush: TerrainBrush, picture: &TerrainPicture) -> Terrain {
    let mut stamped = terrain.clone();
    stamped.sculpt_with(&brush, Some(picture)).unwrap();
    stamped
}

fn stamp_brush(stamp: TerrainStamp, center: [f32; 2], radius: f32, strength: f32) -> TerrainBrush {
    TerrainBrush {
        mode: TerrainBrushMode::Stamp(stamp),
        center,
        radius,
        strength,
        height: 0.0,
    }
}

/// Noise hills on level ground, samples half a unit apart.
fn hills_of(samples: usize) -> Terrain {
    let side = (samples - 1) as f32 / 2.0;
    shaped(
        &flat([side, side], 40.0, samples, samples),
        &noise(TerrainNoise::DEFAULT, 24.0),
    )
    .terrain
}

fn hills() -> Terrain {
    hills_of(257)
}

fn total(terrain: &Terrain) -> f64 {
    terrain
        .heights
        .iter()
        .map(|&height| f64::from(height))
        .sum()
}

/// The largest height between neighbours along the border, and inside it.
fn steps(terrain: &Terrain) -> (u16, u16) {
    let (columns, rows) = (terrain.columns, terrain.rows);
    let (mut border, mut inside) = (0, 0);
    for row in 0..rows {
        for column in 0..columns {
            let here = terrain.heights[row * columns + column];
            for (right, down) in [(1, 0), (0, 1)] {
                let (x, z) = (column + right, row + down);
                if x == columns || z == rows {
                    continue;
                }
                let step = here.abs_diff(terrain.heights[z * columns + x]);
                let edge = |at: usize, count: usize| at < 2 || at + 2 >= count;
                if edge(column, columns) || edge(row, rows) {
                    border = border.max(step);
                } else {
                    inside = inside.max(step);
                }
            }
        }
    }
    (border, inside)
}

#[test]
fn the_same_seed_gives_the_same_bytes_and_another_seed_others() {
    let ground = flat([64.0, 64.0], 20.0, 65, 65);
    let bytes = |shape: &TerrainShape| shaped(&ground, shape).terrain.to_bytes().unwrap();
    let one = noise(TerrainNoise::DEFAULT, 10.0);
    let two = noise(
        TerrainNoise {
            seed: 2,
            ..TerrainNoise::DEFAULT
        },
        10.0,
    );
    assert_eq!(bytes(&one), bytes(&one));
    assert_ne!(bytes(&one), bytes(&two));

    let ground = shaped(&ground, &one).terrain;
    let wear = |seed| TerrainShape::Erosion {
        erosion: TerrainErosion {
            seed,
            ..TerrainErosion::DEFAULT
        },
        strength: 0.5,
        passes: 3,
    };
    let bytes = |shape: &TerrainShape| shaped(&ground, shape).terrain.to_bytes().unwrap();
    assert_eq!(bytes(&wear(1)), bytes(&wear(1)));
    assert_ne!(bytes(&wear(1)), bytes(&wear(2)));
}

/// The stored heights of every shape, pinned. Hosted CI runs this on Linux
/// and Windows, so a machine or compiler that rounds otherwise shows here.
#[test]
fn every_shape_gives_the_pinned_heights_on_every_machine() {
    let ground = flat([64.0, 48.0], 20.0, 65, 33);
    let smooth = shaped(&ground, &noise(TerrainNoise::DEFAULT, 10.0)).terrain;
    let ridged = shaped(
        &ground,
        &noise(
            TerrainNoise {
                ridges: true,
                terraces: 6,
                ..TerrainNoise::DEFAULT
            },
            10.0,
        ),
    )
    .terrain;
    let cone = grey(32, 24, |x, y| {
        let (x, y) = (x as i32 - 16, y as i32 - 12);
        (255 - (x * x + y * y)).max(0) as u8
    });
    let turned = TerrainStamp {
        turn: 33.0,
        ..TerrainStamp::DEFAULT
    };
    let pressed = stamp(&smooth, stamp_brush(turned, [3.0, -4.0], 14.0, 6.0), &cone);
    let worn = shaped(&smooth, &erosion(4)).terrain;
    let sums = [&smooth, &ridged, &pressed, &worn].map(sum);
    assert_eq!(sums, PINNED, "{sums:#x?}");
}

/// Noise, ridges with terraces, a turned stamp, erosion.
const PINNED: [u64; 4] = [
    0xf792_2e4e_c694_a29a,
    0x14ef_0258_eff1_a6e6,
    0xd92d_682c_cf90_d7c8,
    0x6495_0f92_5370_2996,
];

#[test]
fn turns_match_the_library_s_sine_and_cosine() {
    for step in -72..=72 {
        let degrees = f64::from(step) * 5.0;
        let (sine, cosine) = sin_cos(degrees);
        let radians = degrees.to_radians();
        assert!((sine - radians.sin()).abs() < 1e-12, "{degrees}");
        assert!((cosine - radians.cos()).abs() < 1e-12, "{degrees}");
    }
    assert_eq!(sin_cos(90.0), (1.0, 0.0));
    assert!((slope_of(45.0) - 1.0).abs() < 1e-12);
}

#[test]
fn noise_makes_hills_up_to_its_height_with_no_tear_at_the_border() {
    let ground = flat([128.0, 128.0], 40.0, 257, 257);
    let base = f64::from(ground.heights[0]);
    for (ridges, terraces) in [(false, 0), (true, 0), (false, 8)] {
        let hills = shaped(
            &ground,
            &noise(
                TerrainNoise {
                    ridges,
                    terraces,
                    ..TerrainNoise::DEFAULT
                },
                24.0,
            ),
        );
        assert_eq!(hills.stopped, 0);
        let heights = &hills.terrain.heights;
        let unit = 40.0 / 65535.0;
        let low = (f64::from(*heights.iter().min().unwrap()) - base) * unit;
        let high = (f64::from(*heights.iter().max().unwrap()) - base) * unit;
        assert!(low >= -unit && high <= 24.0 + unit, "{low} to {high}");
        assert!(high - low > 12.0, "believable hills: {low} to {high}");
        let (border, inside) = steps(&hills.terrain);
        assert!(border <= inside + inside / 4, "{border} against {inside}");
    }
}

#[test]
fn terraces_are_level_and_ridges_are_sharper_than_round_hills() {
    let ground = flat([128.0, 128.0], 40.0, 257, 257);
    let make = |ridges, terraces| {
        shaped(
            &ground,
            &noise(
                TerrainNoise {
                    detail: 1,
                    ridges,
                    terraces,
                    ..TerrainNoise::DEFAULT
                },
                24.0,
            ),
        )
        .terrain
    };
    let level = |terrain: &Terrain| {
        terrain
            .heights
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
            .count()
    };
    assert!(level(&make(false, 5)) > 20 * level(&make(false, 0)).max(1000) / 20);
    // How sharply the ground turns down at its sharpest crest.
    let crest = |terrain: &Terrain| {
        terrain
            .heights
            .chunks(257)
            .flat_map(|row| row.windows(3))
            .map(|near| 2 * i32::from(near[1]) - i32::from(near[0]) - i32::from(near[2]))
            .max()
            .unwrap()
    };
    assert!(crest(&make(true, 0)) > 3 * crest(&make(false, 0)));
}

#[test]
fn shapes_are_in_units_on_a_terrain_much_longer_than_wide() {
    // Samples 2 units apart along X and a half along Z.
    let long = flat([512.0, 16.0], 40.0, 257, 33);
    let square = flat([16.0, 16.0], 40.0, 33, 33);
    let detail = TerrainNoise {
        size: 24.0,
        detail: 1,
        ..TerrainNoise::DEFAULT
    };
    let (long_hills, square_hills) = (
        shaped(&long, &noise(detail, 20.0)).terrain,
        shaped(&square, &noise(detail, 20.0)).terrain,
    );
    for x in [-8.0, -4.0, 0.0, 6.0] {
        for z in [-8.0, -2.5, 0.0, 8.0] {
            let [a, b] = [&long_hills, &square_hills].map(|t| t.height_at_point(x, z).unwrap());
            assert!((a - b).abs() < 0.01, "{x}, {z}: {a} against {b}");
        }
    }
    // A white square of 8 by 8 units, seen along both sides.
    let white = grey(16, 16, |_, _| 255);
    let hard = TerrainStamp {
        falloff: 0.0,
        ..TerrainStamp::DEFAULT
    };
    let stamped = stamp(&long, stamp_brush(hard, [0.0, 0.0], 4.0, 10.0), &white);
    let raised = |column, row| stamped.height_at(column, row) > long.height_at(column, row);
    assert_eq!((0..257).filter(|&column| raised(column, 16)).count(), 5);
    assert_eq!((0..33).filter(|&row| raised(128, row)).count(), 17);
    // Wearing it stays inside the limits and gives back the soil.
    let worn = shaped(&long_hills, &erosion(5)).terrain;
    assert_ne!(worn, long_hills);
    let kept = total(&worn) / total(&long_hills);
    assert!((kept - 1.0).abs() < 1e-4, "{kept}");
}

#[test]
fn ground_stops_at_the_lowest_and_highest_it_can_hold() {
    let ground = flat([64.0, 64.0], 20.0, 65, 65);
    let over = shaped(&ground, &noise(TerrainNoise::DEFAULT, 200.0));
    assert!(over.stopped > 100, "{}", over.stopped);
    assert!(over.terrain.heights.contains(&u16::MAX));
    let white = grey(4, 4, |_, _| 255);
    let sink = TerrainStamp {
        join: TerrainJoin::Subtract,
        ..TerrainStamp::DEFAULT
    };
    let sunk = stamp(&ground, stamp_brush(sink, [0.0, 0.0], 10.0, 100.0), &white);
    assert_eq!(sunk.height_at(32, 32), 0.0);
    // Erosion on ground that touches both ends keeps its soil too.
    let worn = shaped(&over.terrain, &erosion(5));
    let kept = total(&worn.terrain) / total(&over.terrain);
    assert!((kept - 1.0).abs() < 1e-3, "{kept}");
}

#[test]
fn erosion_moves_soil_and_keeps_its_total() {
    let hills = hills_of(129);
    for (water, slides) in [(true, false), (false, true), (true, true)] {
        let worn = shaped(
            &hills,
            &TerrainShape::Erosion {
                erosion: TerrainErosion {
                    water,
                    slides,
                    rest: 25.0,
                    ..TerrainErosion::DEFAULT
                },
                strength: 0.5,
                passes: 10,
            },
        );
        let kept = total(&worn.terrain) / total(&hills);
        let moved: f64 = worn
            .terrain
            .heights
            .iter()
            .zip(&hills.heights)
            .map(|(now, was)| f64::from(now.abs_diff(*was)))
            .sum::<f64>()
            / total(&hills);
        let (border, inside) = steps(&worn.terrain);
        println!(
            "water {water} slides {slides}: total {:+.6}%, moved {:.3}%, steps {border} {inside}, stopped {}",
            (kept - 1.0) * 100.0,
            moved * 100.0,
            worn.stopped
        );
        assert!((kept - 1.0).abs() < 1e-4, "{kept}");
        assert!(moved > 1e-3, "{moved}");
        assert_eq!(worn.stopped, 0);
        assert!(border <= inside + inside / 4, "{border} against {inside}");
    }
}

#[test]
fn slides_bring_steep_ground_to_its_angle_of_rest() {
    // A wall 10 high across 0.5 units.
    let mut wall = flat([32.0, 32.0], 20.0, 65, 65);
    for (index, height) in wall.heights.iter_mut().enumerate() {
        *height = if index % 65 < 32 { 0 } else { 32768 };
    }
    let slid = shaped(
        &wall,
        &TerrainShape::Erosion {
            erosion: TerrainErosion {
                water: false,
                rest: 45.0,
                ..TerrainErosion::DEFAULT
            },
            strength: 1.0,
            passes: 50,
        },
    )
    .terrain;
    let steepest = |terrain: &Terrain| {
        (1..65)
            .map(|x| terrain.height_at(x, 32) - terrain.height_at(x - 1, 32))
            .fold(0.0, f32::max)
            / 0.5
    };
    assert!((steepest(&wall) - 20.0).abs() < 0.1);
    assert!(steepest(&slid) < 1.6, "{}", steepest(&slid));
    assert_eq!(slid.heights.iter().max(), wall.heights.iter().max());
    // Ground at rest does not move.
    let level = flat([32.0, 32.0], 20.0, 65, 65);
    assert_eq!(shaped(&level, &erosion(3)).terrain, level);
}

#[test]
fn brushes_shape_only_the_ground_inside_their_ring() {
    let hills = hills();
    let white = grey(8, 8, |_, _| 255);
    for mode in [
        TerrainBrushMode::Noise(TerrainNoise::DEFAULT),
        TerrainBrushMode::Erode(TerrainErosion::DEFAULT),
        TerrainBrushMode::Stamp(TerrainStamp::DEFAULT),
    ] {
        let brush = TerrainBrush {
            mode,
            center: [10.0, -20.0],
            radius: 12.0,
            strength: 1.0,
            height: 0.0,
        };
        let mut sculpted = hills.clone();
        let changed = sculpted
            .sculpt_stroke_with(&[brush; 4], Some(&white))
            .unwrap();
        assert!(changed, "{mode:?}");
        // A stamp is as wide as its picture, corners and all.
        let reach = if mode.name() == "stamp" { 17.0 } else { 12.0 };
        for (index, (now, was)) in sculpted.heights.iter().zip(&hills.heights).enumerate() {
            let x = (index % 257) as f64 * 0.5 - 64.0 - 10.0;
            let z = (index / 257) as f64 * 0.5 - 64.0 + 20.0;
            if (x * x + z * z).sqrt() >= reach {
                assert_eq!(now, was, "{mode:?} at {x}, {z}");
            }
        }
        // The rim does not tear away from the ground beside it.
        let (_, before) = steps(&hills);
        let (_, after) = steps(&sculpted);
        assert!(after < before * 4, "{mode:?}: {after} from {before}");
        // Nothing under the brush: nothing changes.
        let far = TerrainBrush {
            center: [900.0, 0.0],
            ..brush
        };
        assert!(!sculpted.sculpt_with(&far, Some(&white)).unwrap());
    }
    // An eroding brush gives back what it digs.
    let brush = TerrainBrush {
        mode: TerrainBrushMode::Erode(TerrainErosion::DEFAULT),
        center: [0.0, 0.0],
        radius: 20.0,
        strength: 1.0,
        height: 0.0,
    };
    let mut worn = hills.clone();
    worn.sculpt_stroke(&[brush; 10]).unwrap();
    let kept = total(&worn) / total(&hills);
    assert!((kept - 1.0).abs() < 1e-4, "{kept}");
}

#[test]
fn a_stamp_is_turned_and_joined_as_asked() {
    let ground = flat([64.0, 64.0], 40.0, 129, 129);
    let level = Terrain::flat_level(40.0);
    // White on the right half, black on the left.
    let half = grey(32, 32, |x, _| if x < 16 { 0 } else { 255 });
    let at = |terrain: &Terrain, x, z| terrain.height_at_point(x, z).unwrap() - level;
    let press = |join, turn, terrain: &Terrain| {
        stamp(
            terrain,
            stamp_brush(
                TerrainStamp {
                    turn,
                    join,
                    falloff: 0.0,
                },
                [0.0, 0.0],
                16.0,
                8.0,
            ),
            &half,
        )
    };
    let plain = press(TerrainJoin::Add, 0.0, &ground);
    assert!((at(&plain, 8.0, 0.0) - 8.0).abs() < 0.01);
    assert!(at(&plain, -8.0, 0.0).abs() < 0.01);
    // Turned as an object with Rotation Y 90 is: +X goes to -Z.
    let turned = press(TerrainJoin::Add, 90.0, &ground);
    assert!((at(&turned, 0.0, -8.0) - 8.0).abs() < 0.01);
    assert!(at(&turned, 0.0, 8.0).abs() < 0.01);
    let sunk = press(TerrainJoin::Subtract, 0.0, &ground);
    assert!((at(&sunk, 8.0, 0.0) + 8.0).abs() < 0.01);

    // A plateau 12 up at +X and a pit 6 down at -X, level in the middle.
    let mut uneven = ground.clone();
    for (index, height) in uneven.heights.iter_mut().enumerate() {
        let x = (index % 129) as f32 * 0.5 - 32.0;
        let up = match x {
            x if x >= 6.0 => 12.0,
            x if x <= -6.0 => -6.0,
            _ => 0.0,
        };
        *height = ((level + up) / 40.0 * 65535.0).round() as u16;
    }
    let white = |terrain: &Terrain, join| {
        stamp(
            terrain,
            stamp_brush(
                TerrainStamp {
                    turn: 0.0,
                    join,
                    falloff: 0.0,
                },
                [0.0, 0.0],
                16.0,
                8.0,
            ),
            &grey(8, 8, |_, _| 255),
        )
    };
    let highest = white(&uneven, TerrainJoin::Highest);
    assert!((at(&highest, 10.0, 0.0) - 12.0).abs() < 0.01, "kept");
    assert!((at(&highest, 0.0, 0.0) - 8.0).abs() < 0.01);
    assert!((at(&highest, -10.0, 0.0) - 8.0).abs() < 0.01, "filled");
    let lowest = white(&uneven, TerrainJoin::Lowest);
    assert!((at(&lowest, 10.0, 0.0) + 8.0).abs() < 0.01, "dug through");
    // Black leaves the ground, also where it is above or below the middle.
    let highest = press(TerrainJoin::Highest, 0.0, &uneven);
    assert!((at(&highest, -10.0, 0.0) + 6.0).abs() < 0.01, "left alone");
}

#[test]
fn a_small_picture_spread_wide_leaves_no_terraces() {
    // Two pixels of ground for each step between greys.
    let ramp = grey(65, 65, |x, _| (x * 2) as u8);
    let ground = flat([128.0, 128.0], 100.0, 257, 257);
    let hard = TerrainStamp {
        falloff: 0.0,
        ..TerrainStamp::DEFAULT
    };
    let slope = stamp(&ground, stamp_brush(hard, [0.0, 0.0], 60.0, 50.0), &ramp);
    let row = &slope.heights[128 * 257 + 20..128 * 257 + 236];
    let steps: Vec<_> = row.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let (least, most) = (steps.iter().min().unwrap(), steps.iter().max().unwrap());
    assert!(*least > 0 && most - least <= 2, "{least} to {most}");
}

#[test]
fn pictures_that_cannot_be_a_stamp_say_why() {
    let bad = |texture: &Texture| {
        TerrainPicture::from_texture(texture)
            .unwrap_err()
            .to_string()
    };
    let hdr = texture(TextureFormat::Rgba16Float, 1, 1, vec![0; 8]);
    assert!(bad(&hdr).contains("8-bit"), "{}", bad(&hdr));
    for empty in [
        texture(TextureFormat::Rgba8Unorm, 0, 4, Vec::new()),
        texture(TextureFormat::Rgba8Unorm, 4, 4, vec![0; 63]),
        texture(TextureFormat::Rgba8Unorm, u32::MAX, u32::MAX, vec![0; 4]),
        Texture {
            mips: Vec::new(),
            ..texture(TextureFormat::Rgba8Unorm, 4, 4, vec![0; 64])
        },
    ] {
        assert!(bad(&empty).contains("no pixels"), "{}", bad(&empty));
    }
    // A picture larger than any terrain is kept small.
    let large = grey(2048, 512, |x, _| (x / 8) as u8);
    assert_eq!((large.levels[0].width, large.levels[0].height), (512, 128));
    // One black picture presses nothing and says so.
    let mut ground = flat([8.0, 8.0], 4.0, 9, 9);
    let brush = stamp_brush(TerrainStamp::DEFAULT, [0.0, 0.0], 4.0, 1.0);
    assert!(!ground
        .sculpt_with(&brush, Some(&grey(3, 3, |_, _| 0)))
        .unwrap());
    let missing = ground.sculpt(&brush).unwrap_err().to_string();
    assert!(missing.contains("needs a grey picture"), "{missing}");
}

#[test]
fn holes_and_paint_stay_and_the_ground_under_a_hole_is_shaped() {
    let mut ground = hills_of(129);
    let brush = |mode| TerrainBrush {
        mode,
        center: [0.0, 0.0],
        radius: 6.0,
        strength: 1.0,
        height: 0.0,
    };
    ground
        .sculpt(&brush(TerrainBrushMode::Hole { fill: false }))
        .unwrap();
    ground
        .sculpt(&brush(TerrainBrushMode::Paint { layer: 2 }))
        .unwrap();
    for shape in [noise(TerrainNoise::DEFAULT, 5.0), erosion(3)] {
        let shaped = shaped(&ground, &shape).terrain;
        assert_eq!(
            (&shaped.holes, &shaped.weights),
            (&ground.holes, &ground.weights)
        );
        let under = 64 * 129 + 64;
        assert_ne!(shaped.heights[under], ground.heights[under]);
    }
}

#[test]
fn paint_goes_by_slope_and_height() {
    // Level, then a slope of 45 degrees, then level and high.
    let mut ground = flat([64.0, 8.0], 32.0, 129, 17);
    for (index, height) in ground.heights.iter_mut().enumerate() {
        let x = (index % 129) as f32 * 0.5 - 32.0;
        *height = ((x + 14.0).clamp(0.0, 28.0) / 32.0 * 65535.0).round() as u16;
    }
    let rules = TerrainPaintRules {
        ground: 1,
        steep: 2,
        steep_from: 30.0,
        high: 3,
        high_from: 20.0,
    };
    let painted = ground
        .shaped(None, Some(&rules), &mut |_| true)
        .unwrap()
        .unwrap()
        .terrain;
    assert_eq!(painted.heights, ground.heights);
    let weights = painted.weights.as_ref().unwrap();
    let at = |x: f32| weights[8 * 129 + ((x + 32.0) * 2.0) as usize];
    assert_eq!(at(-24.0), [255, 0, 0]);
    assert_eq!(at(0.0), [0, 255, 0]);
    assert_eq!(at(24.0), [0, 0, 255]);
    painted.validate().unwrap();
    // All base keeps no weights in the file.
    let base = TerrainPaintRules {
        ground: 0,
        steep: 0,
        high: 0,
        ..rules
    };
    let bare = painted
        .shaped(None, Some(&base), &mut |_| true)
        .unwrap()
        .unwrap();
    assert_eq!(bare.terrain.weights, None);
}

#[test]
fn stopping_ends_the_work_early_and_gives_nothing() {
    let hills = hills_of(65);
    for shape in [noise(TerrainNoise::DEFAULT, 4.0), erosion(50)] {
        let (mut calls, mut last) = (0, 0.0);
        let stopped = hills
            .shaped(Some(&shape), None, &mut |done| {
                assert!((0.0..=1.0).contains(&done) && done >= last);
                (calls, last) = (calls + 1, done);
                calls < 5
            })
            .unwrap();
        assert_eq!((stopped, calls), (None, 5));
        assert!(last < 0.1, "{last}");
    }
}

#[test]
fn settings_outside_their_limits_are_refused() {
    let ground = flat([8.0, 8.0], 4.0, 9, 9);
    let default = TerrainNoise::DEFAULT;
    let mut bad = vec![
        noise(default, 0.0),
        noise(default, f32::NAN),
        erosion(0),
        erosion(MAX_TERRAIN_EROSION_PASSES + 1),
    ];
    for wrong in [
        TerrainNoise {
            size: 0.0,
            ..default
        },
        TerrainNoise {
            size: f32::INFINITY,
            ..default
        },
        TerrainNoise {
            detail: 0,
            ..default
        },
        TerrainNoise {
            detail: 9,
            ..default
        },
        TerrainNoise {
            roughness: 1.5,
            ..default
        },
        TerrainNoise {
            terraces: 1,
            ..default
        },
        TerrainNoise {
            terraces: 33,
            ..default
        },
    ] {
        bad.push(noise(wrong, 1.0));
    }
    for (erosion, strength) in [
        (TerrainErosion::DEFAULT, 0.0),
        (TerrainErosion::DEFAULT, 1.1),
        (
            TerrainErosion {
                water: false,
                slides: false,
                ..TerrainErosion::DEFAULT
            },
            0.5,
        ),
        (
            TerrainErosion {
                rest: 90.0,
                ..TerrainErosion::DEFAULT
            },
            0.5,
        ),
    ] {
        bad.push(TerrainShape::Erosion {
            erosion,
            strength,
            passes: 1,
        });
    }
    let picture = std::sync::Arc::new(grey(2, 2, |_, _| 255));
    for (turn, falloff) in [(f32::NAN, 0.0), (361.0, 0.0), (0.0, 1.1), (0.0, -0.1)] {
        bad.push(TerrainShape::Stamp {
            brush: stamp_brush(
                TerrainStamp {
                    turn,
                    falloff,
                    ..TerrainStamp::DEFAULT
                },
                [0.0, 0.0],
                1.0,
                1.0,
            ),
            picture: std::sync::Arc::clone(&picture),
        });
    }
    bad.push(TerrainShape::Stamp {
        brush: TerrainBrush {
            mode: TerrainBrushMode::Raise,
            ..stamp_brush(TerrainStamp::DEFAULT, [0.0, 0.0], 1.0, 1.0)
        },
        picture,
    });
    for shape in bad {
        assert!(
            ground.shaped(Some(&shape), None, &mut |_| true).is_err(),
            "{shape:?}"
        );
    }
    let rules = TerrainPaintRules {
        ground: 0,
        steep: 1,
        steep_from: 30.0,
        high: 2,
        high_from: 2.0,
    };
    for wrong in [
        TerrainPaintRules { ground: 4, ..rules },
        TerrainPaintRules {
            steep_from: 4.0,
            ..rules
        },
        TerrainPaintRules {
            high_from: f32::NAN,
            ..rules
        },
    ] {
        assert!(ground.shaped(None, Some(&wrong), &mut |_| true).is_err());
    }
}

/// `cargo test -p rot-assets terrain_shape_times -- --ignored --nocapture`
/// prints the time of each shape. Say the build type and the machine's load
/// beside the figures.
#[test]
#[ignore = "prints timings"]
fn terrain_shape_times() {
    let hills = hills();
    let picture = std::sync::Arc::new(grey(256, 256, |x, y| (x ^ y) as u8));
    let time = |what: &str, work: &dyn Fn()| {
        let mut taken: Vec<_> = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                work();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        taken.sort_by(f64::total_cmp);
        println!("{what}: median {:.1} ms, {taken:.1?}", taken[2]);
    };
    time("noise, detail 5", &|| {
        shaped(&hills, &noise(TerrainNoise::DEFAULT, 5.0));
    });
    time("stamp over the whole", &|| {
        shaped(
            &hills,
            &TerrainShape::Stamp {
                brush: stamp_brush(TerrainStamp::DEFAULT, [0.0, 0.0], 64.0, 5.0),
                picture: picture.clone(),
            },
        );
    });
    for passes in [1, 10] {
        time(&format!("erosion, {passes} passes"), &|| {
            shaped(&hills, &erosion(passes));
        });
    }
    time("paint rules", &|| {
        let rules = TerrainPaintRules {
            ground: 0,
            steep: 1,
            steep_from: 30.0,
            high: 2,
            high_from: 20.0,
        };
        hills.shaped(None, Some(&rules), &mut |_| true).unwrap();
    });
    time("mesh", &|| {
        hills.to_mesh().unwrap();
    });
}

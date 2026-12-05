//! Sprite sheet frames, spin and trails on the CPU side of a system.
use super::*;

const TICK: f64 = 1.0 / 60.0;

fn still(system: ParticleSystem) -> ParticleSystem {
    ParticleSystem {
        emission_rate: 0.0,
        start_speed: [0.0; 2],
        shape: ParticleShape::Box { size: [0.0; 3] },
        play_on_start: false,
        ..system
    }
}

/// An emitter holding `count` particles, advanced to `ages` in turn, with
/// the frame drawn at each age.
fn frames_at(system: &ParticleSystem, count: u32, ages: &[f64]) -> Vec<ParticleFrame> {
    let mut emitter = Emitter::new("sparks", 0, system);
    assert_eq!(
        emitter.emit(count, usize::MAX, Mat4::IDENTITY),
        count as usize
    );
    let mut age = 0.0;
    ages.iter()
        .map(|&target| {
            emitter.integrate(target - age, Vec3::ZERO, Mat4::IDENTITY, None);
            age = target;
            let mut frame = ParticleFrame::default();
            emitter.extract(Mat4::IDENTITY, &mut frame);
            frame
        })
        .collect()
}

fn shown(frame: &ParticleFrame) -> Vec<u32> {
    frame.looks.iter().map(|look| look.cell & 0xffff).collect()
}

#[test]
fn a_sheet_plays_once_over_each_particles_lifetime() {
    let system = still(ParticleSystem {
        start_lifetime: [2.0; 2],
        sheet_columns: 2,
        sheet_rows: 2,
        ..Default::default()
    });
    let frames = frames_at(&system, 1, &[0.0, 0.2, 0.6, 1.1, 1.6, 1.99]);
    let shown: Vec<u32> = frames.iter().flat_map(shown).collect();
    assert_eq!(shown, [0, 0, 1, 2, 3, 3]);
    let first = &frames[0];
    assert_eq!(first.systems[0].looks, Some(0));
    assert!(first.systems[0].sheet);
    // Two columns and two rows travel with the frame for the shader.
    assert_eq!(first.looks[0].cell >> 16, 1 | 1 << 8);
}

#[test]
fn a_looping_sheet_cycles_at_its_frame_rate() {
    let system = still(ParticleSystem {
        start_lifetime: [10.0; 2],
        sheet_columns: 3,
        sheet_mode: SheetMode::Loop,
        sheet_frame_rate: 10.0,
        ..Default::default()
    });
    let frames = frames_at(&system, 1, &[0.05, 0.15, 0.25, 0.35, 0.45, 2.05]);
    let shown: Vec<u32> = frames.iter().flat_map(shown).collect();
    assert_eq!(shown, [0, 1, 2, 0, 1, 2]);
}

#[test]
fn a_random_frame_is_chosen_once_and_held() {
    let system = still(ParticleSystem {
        start_lifetime: [10.0; 2],
        sheet_columns: 4,
        sheet_rows: 2,
        sheet_mode: SheetMode::Random,
        ..Default::default()
    });
    let frames = frames_at(&system, 64, &[0.0, 1.0, 5.0]);
    let first = shown(&frames[0]);
    assert_eq!(first, shown(&frames[1]));
    assert_eq!(first, shown(&frames[2]));
    // Every one of the eight frames turns up among 64 particles.
    let mut seen = first.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, (0..8).collect::<Vec<_>>());
    // The same seed picks the same frames again.
    assert_eq!(first, shown(&frames_at(&system, 64, &[0.0])[0]));
}

#[test]
fn a_sheet_does_not_move_particles() {
    // Particles leave with their speeds and directions, so the emission
    // stream is in use; a random sheet draws from the look stream only.
    let moving = ParticleSystem {
        start_lifetime: [10.0; 2],
        start_speed: [1.0, 4.0],
        start_size: [0.5, 2.0],
        shape: ParticleShape::Sphere { radius: 1.0 },
        emission_rate: 0.0,
        play_on_start: false,
        ..Default::default()
    };
    let sheet = ParticleSystem {
        sheet_columns: 8,
        sheet_mode: SheetMode::Random,
        ..moving.clone()
    };
    let plain = frames_at(&moving, 32, &[0.5]);
    let drawn = frames_at(&sheet, 32, &[0.5]);
    assert_eq!(plain[0].particles, drawn[0].particles);
    assert!(plain[0].looks.is_empty() && plain[0].systems[0].looks.is_none());
    assert_eq!(drawn[0].looks.len(), 32);
}

#[test]
fn one_column_and_one_row_draw_a_plain_billboard() {
    let system = still(ParticleSystem {
        sheet_mode: SheetMode::Loop,
        sheet_frame_rate: 30.0,
        ..Default::default()
    });
    let frames = frames_at(&system, 3, &[0.5]);
    assert!(frames[0].looks.is_empty());
    assert_eq!(frames[0].systems[0].looks, None);
    assert!(!frames[0].systems[0].sheet);
}

#[test]
fn sheet_looks_line_up_with_their_particles_across_systems() {
    let components: Vec<_> = ["a-plain", "b-sheet", "c-after"]
        .into_iter()
        .map(|id| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::ParticleSystem(ParticleSystem {
                bursts: vec![rot_scene::particles::Burst {
                    time: 0.0,
                    count: 3,
                }],
                sheet_columns: if id == "b-sheet" { 2 } else { 1 },
                ..still(Default::default())
            }),
        })
        .collect();
    let mut preview = ParticlePreview::new(&components).unwrap();
    let frame = preview
        .advance(glam::DMat4::IDENTITY, None, TICK)
        .expect("particles");
    let looks: Vec<_> = frame.systems.iter().map(|system| system.looks).collect();
    assert_eq!(looks, [None, Some(0), None]);
    assert_eq!(frame.systems[1].start, 3);
    assert_eq!(frame.looks.len(), 3);
}

fn degrees(frame: &ParticleFrame) -> Vec<f32> {
    frame
        .looks
        .iter()
        .map(|look| (look.rotation.to_degrees() * 1000.0).round() / 1000.0)
        .collect()
}

#[test]
fn a_particle_turns_from_its_start_rotation_at_its_spin() {
    let system = still(ParticleSystem {
        start_lifetime: [10.0; 2],
        start_rotation: [30.0; 2],
        spin: [90.0; 2],
        ..Default::default()
    });
    let frames = frames_at(&system, 1, &[0.0, 1.0, 2.5, 4.0]);
    let turned: Vec<f32> = frames.iter().flat_map(degrees).collect();
    // A whole turn later it is back where it started.
    assert_eq!(turned, [30.0, 120.0, 255.0, 30.0]);
    // No sheet: the look carries one frame of a one by one grid.
    assert_eq!(frames[0].looks[0].cell, 0);
    assert!(!frames[0].systems[0].sheet);
    // Turning the other way.
    let backwards = still(ParticleSystem {
        spin: [-90.0; 2],
        ..system
    });
    let turned: Vec<f32> = frames_at(&backwards, 1, &[1.0, 2.0])
        .iter()
        .flat_map(degrees)
        .collect();
    assert_eq!(turned, [300.0, 210.0]);
}

#[test]
fn a_random_spin_direction_turns_some_each_way() {
    let system = still(ParticleSystem {
        start_lifetime: [10.0; 2],
        spin: [90.0; 2],
        random_spin_direction: true,
        ..Default::default()
    });
    let after_one = degrees(&frames_at(&system, 64, &[1.0])[0]);
    let forwards = after_one.iter().filter(|angle| **angle == 90.0).count();
    let backwards = after_one.iter().filter(|angle| **angle == 270.0).count();
    assert_eq!(forwards + backwards, 64, "{after_one:?}");
    assert!(forwards >= 16 && backwards >= 16, "{forwards} {backwards}");
    // Each keeps its direction, and the same seed chooses the same again.
    // Half a turn either way meets at 180 degrees.
    assert!(degrees(&frames_at(&system, 64, &[2.0])[0])
        .iter()
        .all(|angle| *angle == 180.0));
    let three = degrees(&frames_at(&system, 64, &[3.0])[0]);
    for (one, three) in after_one.iter().zip(&three) {
        assert_eq!(*three, if *one == 90.0 { 270.0 } else { 90.0 });
    }
    assert_eq!(after_one, degrees(&frames_at(&system, 64, &[1.0])[0]));
}

#[test]
fn start_rotations_spread_over_their_range_and_spin_does_not_move_particles() {
    let moving = ParticleSystem {
        start_lifetime: [10.0; 2],
        start_speed: [1.0, 4.0],
        shape: ParticleShape::Sphere { radius: 1.0 },
        emission_rate: 0.0,
        play_on_start: false,
        ..Default::default()
    };
    let spinning = ParticleSystem {
        start_rotation: [0.0, 360.0],
        spin: [-180.0, 180.0],
        random_spin_direction: true,
        sheet_columns: 2,
        sheet_mode: SheetMode::Random,
        ..moving.clone()
    };
    let plain = frames_at(&moving, 32, &[0.5]);
    let turned = frames_at(&spinning, 32, &[0.0, 0.5]);
    assert_eq!(plain[0].particles, turned[1].particles);
    let starts = degrees(&turned[0]);
    assert!(starts.iter().any(|angle| *angle < 90.0));
    assert!(starts.iter().any(|angle| *angle > 270.0));
}

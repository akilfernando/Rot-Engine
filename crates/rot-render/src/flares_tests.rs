//! Where a view puts flares and how they fade, without a GPU.
use super::*;
use wgpu::naga::{self, AddressSpace};

fn view() -> Mat4 {
    Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y)
}

fn perspective() -> Mat4 {
    Mat4::perspective_rh(90_f32.to_radians(), 2.0, 0.1, 100.0)
}

fn orthographic() -> Mat4 {
    Mat4::orthographic_rh(-20.0, 20.0, -10.0, 10.0, 0.1, 100.0)
}

fn near(left: Vec2, right: Vec2) -> bool {
    (left - right).abs().max_element() < 1.0e-5
}

#[test]
fn a_source_is_placed_by_either_camera_with_its_near_side_as_its_depth() {
    let at = FlareSource::Place(Vec3::new(4.0, 2.0, -10.0));
    let placed = place(at, 1.0, view(), perspective()).unwrap();
    assert!(near(placed.center, Vec2::new(0.2, 0.2)), "{placed:?}");
    assert!(near(placed.radius, Vec2::new(0.05, 0.1)), "{placed:?}");
    let surface = perspective().project_point3(Vec3::new(4.0, 2.0, -9.0)).z;
    assert!((placed.depth - surface).abs() < 1.0e-6, "{placed:?}");
    let flat = place(at, 1.0, view(), orthographic()).unwrap();
    assert!(near(flat.center, Vec2::new(0.2, 0.2)), "{flat:?}");
    assert!(near(flat.radius, Vec2::new(0.05, 0.1)), "{flat:?}");
    // The camera is inside the source: nothing can be in front of it.
    let around = place(
        FlareSource::Place(Vec3::new(0.0, 0.0, -1.0)),
        3.0,
        view(),
        perspective(),
    );
    assert_eq!(around.unwrap().depth, 0.0);
}

#[test]
fn a_source_behind_or_outside_the_view_and_a_flat_views_sun_have_no_place() {
    let perspective = |source| place(source, 0.1, view(), perspective());
    let orthographic = |source| place(source, 0.1, view(), orthographic());
    let at = |x, z| FlareSource::Place(Vec3::new(x, 0.0, z));
    assert!(perspective(at(0.0, 5.0)).is_none(), "behind");
    assert!(orthographic(at(0.0, 5.0)).is_none(), "behind");
    assert!(perspective(at(21.0, -10.0)).is_none(), "beside");
    assert!(perspective(at(19.0, -10.0)).is_some());
    // The sun is as far as an empty pixel, whatever the far plane.
    let sun = perspective(FlareSource::Sun(Vec3::NEG_Z)).unwrap();
    assert_eq!((sun.center, sun.depth), (Vec2::ZERO, 1.0));
    assert!(perspective(FlareSource::Sun(Vec3::Z)).is_none(), "behind");
    assert!(orthographic(FlareSource::Sun(Vec3::NEG_Z)).is_none());
}

#[test]
fn a_flare_is_whole_in_the_middle_and_gone_at_the_edge() {
    assert_eq!(edge_fade(Vec2::ZERO), 1.0);
    assert_eq!(edge_fade(Vec2::new(0.0, -EDGE_START)), 1.0);
    let half = edge_fade(Vec2::new((1.0 + EDGE_START) / 2.0, 0.0));
    assert!((half - 0.5).abs() < 1.0e-5);
    assert_eq!(edge_fade(Vec2::new(0.3, 1.0)), 0.0);
}

/// What a source fully hidden from the second draw on still shows, by the
/// rule the shader follows.
fn shown(fades: &mut Fades, buffers: &mut [Vec<f32>; 2], frame: Frame, seen: f32) -> f32 {
    let weight = fades.advance(Some(frame), &[7]);
    let earlier = fades.earlier(7);
    let value = if earlier == NONE {
        seen
    } else {
        let before = buffers[fades.current ^ 1][earlier as usize];
        before + (seen - before) * weight
    };
    buffers[fades.current] = vec![value];
    value
}

#[test]
fn a_fade_follows_game_time_holds_while_paused_and_starts_again_on_a_cut() {
    const TICK: f32 = 1.0 / 60.0;
    let at = |time: f32, shot: &str| Frame::new(time, shot);
    let mut fades = Fades::default();
    let mut buffers = [vec![0.0], vec![0.0]];
    let mut draw = |frame, seen| shown(&mut fades, &mut buffers, frame, seen);
    assert_eq!(
        draw(at(1.0, "a"), 1.0),
        1.0,
        "the first draw is not faded in"
    );
    let step = draw(at(1.0 + TICK, "a"), 0.0);
    assert!((step - (-TICK / FADE_SECONDS).exp()).abs() < 1.0e-4);
    // A paused game draws the same moment again and again.
    for _ in 0..5 {
        assert_eq!(draw(at(1.0 + TICK, "a"), 0.0), step);
    }
    let next = draw(at(1.0 + 2.0 * TICK, "a"), 0.0);
    assert!((next - step * step).abs() < 1.0e-4, "{next} after {step}");
    // Another camera, time going back and a long step each start again.
    assert_eq!(draw(at(1.0 + 3.0 * TICK, "b"), 1.0), 1.0);
    assert_eq!(draw(at(0.5, "b"), 0.0), 0.0);
    assert_eq!(draw(at(2.0, "b"), 1.0), 1.0);
}

#[test]
fn a_flare_keeps_its_fade_when_others_come_and_go() {
    let mut fades = Fades::default();
    let at = |tick: u32| Some(Frame::new(tick as f32 / 60.0, "a"));
    assert_eq!(fades.advance(at(1), &[10, 20]), 1.0);
    let first = fades.current;
    assert!(fades.advance(at(2), &[5, 20]) < 1.0);
    assert_ne!(fades.current, first, "each step writes the other buffer");
    assert_eq!((fades.earlier(20), fades.earlier(5)), (1, NONE));
    // A view that does not show the game does not fade.
    assert_eq!(fades.advance(None, &[20]), 1.0);
    assert_eq!(fades.earlier(20), NONE);
}

/// Nothing here comes near a limit: no more than three storage buffers and
/// one texture for any entry point.
#[test]
fn flare_shaders_stay_far_below_the_limits() {
    let source = include_str!("flares.wgsl");
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
    for (index, entry) in module.entry_points.iter().enumerate() {
        let used = |test: &dyn Fn(&naga::GlobalVariable) -> bool| {
            module
                .global_variables
                .iter()
                .filter(|(handle, variable)| {
                    !info.get_entry_point(index)[*handle].is_empty() && test(variable)
                })
                .count()
        };
        let storage = used(&|variable| matches!(variable.space, AddressSpace::Storage { .. }));
        let textures = used(&|variable| {
            matches!(
                module.types[variable.ty].inner,
                naga::TypeInner::Image { .. }
            )
        });
        let expected = match entry.name.as_str() {
            "measure_single" | "measure_many" => (3, 1),
            "vs" => (1, 0),
            "fs_shape" => (0, 0),
            "fs_picture" => (0, 1),
            name => panic!("an entry point this test does not know: {name}"),
        };
        assert_eq!((storage, textures), expected, "{}", entry.name);
    }
    assert_eq!(size_of::<Source>(), 32);
}

//! Physics Material files on Colliders: the combine rules, a missing file,
//! and one file shared by two Colliders changing both during Play.
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::physics_material::{CombineRule, PhysicsMaterial};
use rot_scene::{ColliderShape, RigidBodyType};

use super::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, LiveComponentPatch};

fn material(bounciness: f32, rule: Option<CombineRule>) -> PhysicsMaterial {
    PhysicsMaterial {
        bounciness,
        bounce_combine: rule,
        ..PhysicsMaterial::default()
    }
}

fn set_material(scene: &mut ComponentScene, object: &str, id: Option<&str>, bounciness: f32) {
    let object = scene.objects.iter_mut().find(|o| o.id == object).unwrap();
    for component in &mut object.components {
        if let Component::Collider {
            material,
            bounciness: own,
            ..
        } = &mut component.kind
        {
            *material = id.map(str::to_owned);
            *own = bounciness;
        }
    }
}

/// A floor and balls dropped from 3 m onto it, ball centres 2.5 m above
/// the floor's top.
fn drop_scene(balls: &[&str]) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [20.0, 0.5, 20.0],
        None,
    ));
    for (index, id) in balls.iter().enumerate() {
        let mut ball = box_object(
            id,
            [index as f32 * 3.0, 3.0, 0.0],
            [0.5; 3],
            Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
        );
        if let Component::Collider { shape, .. } = &mut ball.components[1].kind {
            *shape = ColliderShape::Sphere { radius: 0.5 };
        }
        scene.objects.push(ball);
    }
    scene
}

/// The highest each ball reaches after its first landing.
fn rebounds(
    scene: &ComponentScene,
    balls: &[&str],
    patch_at_tick_5: Option<&LiveComponentPatch>,
) -> Vec<f32> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut best = vec![0.0_f32; balls.len()];
    for tick in 0..150 {
        if tick == 5 {
            if let Some(patch) = patch_at_tick_5 {
                assert!(engine.apply_live_patch(&mut runtime, patch).unwrap());
            }
        }
        engine.step(&mut runtime).unwrap();
        if tick >= 46 {
            for (best, id) in best.iter_mut().zip(balls) {
                *best = best.max(runtime.object_translation(id).unwrap()[1]);
            }
        }
    }
    best
}

fn one_rebound(ball: Option<PhysicsMaterial>, floor: Option<PhysicsMaterial>) -> f32 {
    let mut scene = drop_scene(&["ball"]);
    for (object, material) in [("ball", ball), ("floor", floor)] {
        if let Some(material) = material {
            scene.physics_materials.insert(object.into(), material);
            set_material(&mut scene, object, Some(object), 0.0);
        }
    }
    rebounds(&scene, &["ball"], None)[0]
}

// A ball that rests at once has its centre at 0.5. Restitution r sends it
// back up r² of the 2.5 m it fell.
const RESTS: f32 = 0.6;

#[test]
fn a_maximum_bounce_ball_bounces_on_a_zero_bounce_floor() {
    let zero_floor = material(0.0, Some(CombineRule::Average));
    let ball = material(0.8, Some(CombineRule::Maximum));
    let height = one_rebound(Some(ball), Some(zero_floor));
    assert!(height > 1.8, "{height}");
    // A plain zero-bounce floor uses Maximum too, as before.
    let height = one_rebound(Some(ball), None);
    assert!(height > 1.8, "{height}");
}

#[test]
fn multiply_with_a_zero_on_one_side_does_not_bounce() {
    let ball = material(0.8, Some(CombineRule::Multiply));
    let floor = material(0.0, Some(CombineRule::Multiply));
    let height = one_rebound(Some(ball), Some(floor));
    assert!(height < RESTS, "{height}");
    // The other side zero instead: still no bounce.
    let height = one_rebound(Some(floor), Some(ball));
    assert!(height < RESTS, "{height}");
}

#[test]
fn a_mixed_pair_uses_the_higher_rule_in_priority_order() {
    // Average (0.8, 0.0 → 0.4) against Minimum: Minimum wins, so 0.
    let height = one_rebound(
        Some(material(0.8, Some(CombineRule::Average))),
        Some(material(0.0, Some(CombineRule::Minimum))),
    );
    assert!(height < RESTS, "Minimum over Average: {height}");
    // Multiply (0.8 × 0.5 = 0.4) against Minimum: Multiply wins.
    let multiply = one_rebound(
        Some(material(0.8, Some(CombineRule::Multiply))),
        Some(material(0.5, Some(CombineRule::Minimum))),
    );
    // 0.4² × 2.5 m = 0.4 m above rest.
    assert!(
        (0.7..1.1).contains(&multiply),
        "Multiply over Minimum: {multiply}"
    );
    // Maximum (0.8) against Multiply: Maximum wins.
    let maximum = one_rebound(
        Some(material(0.8, Some(CombineRule::Maximum))),
        Some(material(0.5, Some(CombineRule::Multiply))),
    );
    assert!(maximum > 1.8, "Maximum over Multiply: {maximum}");
    // A file with no rules uses today's: Maximum bounce, against Average.
    let left_out = one_rebound(
        Some(material(0.8, None)),
        Some(material(0.0, Some(CombineRule::Average))),
    );
    assert!(left_out > 1.8, "left-out rule: {left_out}");
}

#[test]
fn a_material_replaces_the_colliders_own_values_and_a_plain_collider_is_unchanged() {
    // The Collider's own bounciness is ignored while it names a file.
    let mut scene = drop_scene(&["ball"]);
    scene
        .physics_materials
        .insert("dead".into(), material(0.0, Some(CombineRule::Minimum)));
    set_material(&mut scene, "ball", Some("dead"), 0.9);
    assert!(rebounds(&scene, &["ball"], None)[0] < RESTS);
    // Without a file the Collider's own 0.9 applies, as before.
    set_material(&mut scene, "ball", None, 0.9);
    assert!(rebounds(&scene, &["ball"], None)[0] > 2.0);
}

#[test]
fn a_missing_material_file_stops_play_with_its_name() {
    let mut scene = drop_scene(&["ball"]);
    set_material(&mut scene, "ball", Some("physmat-gone"), 0.0);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let Err(error) = engine.reset_component(&scene, 0) else {
        panic!("Play started without the file");
    };
    let message = error.to_string();
    assert!(
        message.contains("physmat-gone") && message.contains("ball-col"),
        "{message}"
    );
}

#[test]
fn two_colliders_sharing_a_file_both_change_when_it_is_edited_in_play() {
    let balls = ["left", "right", "plain"];
    let mut scene = drop_scene(&balls);
    scene
        .physics_materials
        .insert("bouncy".into(), material(0.0, Some(CombineRule::Minimum)));
    set_material(&mut scene, "left", Some("bouncy"), 0.0);
    set_material(&mut scene, "right", Some("bouncy"), 0.0);
    let before = rebounds(&scene, &balls, None);
    assert!(before.iter().all(|height| *height < RESTS), "{before:?}");
    let patch = LiveComponentPatch {
        physics_materials: [("bouncy".into(), material(0.8, Some(CombineRule::Maximum)))].into(),
        ..Default::default()
    };
    let after = rebounds(&scene, &balls, Some(&patch));
    assert!(after[0] > 1.8 && after[1] > 1.8, "{after:?}");
    assert!((after[0] - after[1]).abs() < 1e-4, "{after:?}");
    // A Collider without the file is untouched.
    assert!(after[2] < RESTS, "{after:?}");
    // The scene diff the editor sends carries the same change, and
    // removing a file restarts Play instead.
    let mut edited = scene.clone();
    edited
        .physics_materials
        .insert("bouncy".into(), material(0.8, Some(CombineRule::Maximum)));
    let diff = LiveComponentPatch::from_scene_diff(&scene, &edited).unwrap();
    assert_eq!(diff.physics_materials, patch.physics_materials);
    assert!(diff.components.is_empty());
    edited.physics_materials.clear();
    assert!(LiveComponentPatch::from_scene_diff(&scene, &edited).is_none());
}

//! Each component kind a multi-selection edits: three objects with
//! differing values read as mixed, one edit sets all three, each keeps its
//! other fields, and one Undo restores all three.
use super::*;
use rot_scene::component_scene::{AnimatorStart, CameraView, ComponentScene, ComponentSession};
use rot_scene::{AnimationBinding, Scene, Session};

/// The demo scene's first three objects, holding one component each, and
/// a child `part-n` under each that an Animator can drive.
fn three(kinds: [Component; 3]) -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    assert!(scene.objects.len() >= 3);
    for (index, (object, kind)) in scene.objects.iter_mut().zip(kinds).enumerate() {
        object.components = vec![ComponentInstance {
            id: format!("shared-{index}"),
            enabled: true,
            kind,
        }];
    }
    for index in 0..3 {
        let mut part = scene.objects[index].clone();
        part.parent = Some(part.id.clone());
        part.id = format!("part-{index}");
        part.name = format!("Part {index}");
        part.components.clear();
        scene.objects.push(part);
    }
    scene
}

fn selected(scene: &ComponentScene) -> MultiInspector {
    let objects: Vec<&ObjectNode> = scene.objects.iter().take(3).collect();
    MultiInspector::new(objects.iter().copied())
        .unwrap()
        .with_scene(&scene.objects, &objects)
}

fn properties(batch: &mut MultiInspector) -> &mut Properties {
    &mut batch.components[0].properties
}

/// Commit the batch as one step, check each edited component against its
/// original, then Undo once and find the scene as it was.
fn commit(
    scene: &ComponentScene,
    batch: &MultiInspector,
    check: impl Fn(&Component, &Component),
) -> ComponentSession {
    let mut session = ComponentSession::new(scene.clone()).unwrap();
    let edited = scene.objects[..3]
        .iter()
        .map(|object| batch.edit(object))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(session.put_objects(0, edited).unwrap(), 1);
    assert_eq!(session.history_position(), (1, 1), "one Undo step");
    for (index, object) in session.scene().objects[..3].iter().enumerate() {
        check(
            &scene.objects[index].components[0].kind,
            &object.components[0].kind,
        );
    }
    session.undo(1).unwrap();
    assert_eq!(session.scene(), scene);
    session
}

fn camera(priority: i32, fov: f32, aspect: Option<f32>) -> Component {
    Component::Camera {
        view: CameraView::transform_perspective_with_lens(fov, aspect, None),
        priority,
        output: None,
        post_processing: Default::default(),
        hidden_layers: 0,
    }
}

fn fov(kind: &Component) -> (i32, f32, Option<f32>) {
    let Component::Camera {
        view: CameraView::Transform(rot_scene::component_scene::TransformLens::Perspective(lens)),
        priority,
        ..
    } = kind
    else {
        panic!("perspective camera")
    };
    (*priority, lens.vertical_fov_degrees, lens.aspect_ratio)
}

#[test]
fn cameras_share_fov_and_priority_and_keep_their_aspect() {
    let scene = three([
        camera(0, 40.0, None),
        camera(1, 50.0, Some(1.5)),
        camera(2, 60.0, Some(2.0)),
    ]);
    let mut batch = selected(&scene);
    let Properties::Camera(fields) = properties(&mut batch) else {
        panic!("shared camera")
    };
    let lens = fields.lens.as_mut().expect("transform cameras");
    let fov_field = lens.fov.as_mut().unwrap();
    assert!(fov_field.common.is_none(), "mixed field of view");
    assert!(fields.priority.common.is_none(), "mixed priority");
    fields.lens.as_mut().unwrap().fov.as_mut().unwrap().text = "70".into();
    fields.priority.text = "5".into();
    commit(&scene, &batch, |before, after| {
        let (_, _, aspect) = fov(before);
        assert_eq!(fov(after), (5, 70.0, aspect));
    });
}

#[test]
fn cameras_switch_projection_together() {
    let scene = three([
        camera(0, 40.0, None),
        camera(0, 50.0, None),
        camera(0, 60.0, None),
    ]);
    let mut batch = selected(&scene);
    let Properties::Camera(fields) = properties(&mut batch) else {
        panic!("shared camera")
    };
    let lens = fields.lens.as_mut().unwrap();
    lens.projection.set(camera::Projection::Orthographic);
    commit(&scene, &batch, |_, after| {
        let Component::Camera {
            view: CameraView::Transform(lens),
            ..
        } = after
        else {
            panic!("camera")
        };
        assert!(matches!(
            lens,
            rot_scene::component_scene::TransformLens::Orthographic(_)
        ));
    });
}

fn sprite(color: [f32; 4], flip_x: bool, order: i32, size: f32) -> Component {
    Component::SpriteRenderer(rot_scene::sprite::SpriteRenderer {
        color,
        flip_x,
        sorting_order: order,
        size: [size, size],
        ..Default::default()
    })
}

#[test]
fn sprites_share_colour_flip_and_order_and_keep_their_size() {
    let scene = three([
        sprite([1.0, 0.0, 0.0, 1.0], false, 0, 1.0),
        sprite([0.0, 1.0, 0.0, 1.0], true, 1, 2.0),
        sprite([0.0, 0.0, 1.0, 1.0], false, 2, 3.0),
    ]);
    let mut batch = selected(&scene);
    let Properties::Sprite(fields) = properties(&mut batch) else {
        panic!("shared sprite")
    };
    assert!(fields.color.current().is_none());
    assert!(fields.flip_x.current().is_none());
    assert!(fields.order.common.is_none());
    fields.color.set([1.0; 4]);
    fields.flip_x.set(true);
    fields.order.text = "+=10".into();
    commit(&scene, &batch, |before, after| {
        let (Component::SpriteRenderer(before), Component::SpriteRenderer(after)) = (before, after)
        else {
            panic!("sprite")
        };
        assert_eq!(after.color, [1.0; 4]);
        assert!(after.flip_x);
        assert_eq!(after.sorting_order, before.sorting_order + 10);
        assert_eq!(after.size, before.size, "untouched size kept");
    });
}

fn animator(part: usize, speed: f32, start: AnimatorStart) -> Component {
    Component::Animator {
        binding: AnimationBinding {
            clip: "walk".into(),
            looping: false,
            targets: [("Root".into(), format!("part-{part}"))].into(),
        },
        start_playback: start,
        playback_speed: speed,
        state_machine: None,
        root_motion: None,
    }
}

#[test]
fn animators_share_speed_and_root_motion_and_keep_their_start() {
    let on_button = AnimatorStart::OnButtonPress {
        action_id: "jump".into(),
    };
    let scene = three([
        animator(0, 1.0, AnimatorStart::default()),
        animator(1, 2.0, on_button.clone()),
        animator(2, 3.0, AnimatorStart::default()),
    ]);
    let mut batch = selected(&scene);
    let Properties::Animator(fields) = properties(&mut batch) else {
        panic!("shared animator")
    };
    assert!(fields.speed.common.is_none());
    fields.speed.text = "0.5".into();
    fields.root_motion.set(true);
    commit(&scene, &batch, |before, after| {
        let (
            Component::Animator {
                start_playback: start,
                ..
            },
            Component::Animator {
                playback_speed,
                root_motion,
                start_playback,
                ..
            },
        ) = (before, after)
        else {
            panic!("animator")
        };
        assert_eq!(*playback_speed, 0.5);
        assert_eq!(
            root_motion.as_ref().map(|root| root.node.as_str()),
            Some("Root")
        );
        assert_eq!(start_playback, start, "untouched start kept");
    });
}

#[test]
fn animation_players_share_loop_and_speed_and_keep_their_clip() {
    let player = |clip: &str, looping, speed| {
        Component::AnimationPlayer(rot_scene::animation_clip::AnimationPlayer {
            clip: clip.into(),
            play_on_start: true,
            looping,
            speed,
        })
    };
    let scene = three([
        player("a", true, 1.0),
        player("b", false, 2.0),
        player("c", true, 3.0),
    ]);
    let mut batch = selected(&scene);
    let Properties::Player(fields) = properties(&mut batch) else {
        panic!("shared player")
    };
    assert!(fields.looping.current().is_none());
    assert!(fields.speed.common.is_none());
    fields.looping.set(false);
    fields.speed.text = "1.5".into();
    commit(&scene, &batch, |before, after| {
        let (Component::AnimationPlayer(before), Component::AnimationPlayer(after)) =
            (before, after)
        else {
            panic!("player")
        };
        assert_eq!((after.looping, after.speed), (false, 1.5));
        assert_eq!(after.clip, before.clip, "untouched clip kept");
    });
}

fn controller(radius: f32, step: f32) -> Component {
    Component::CharacterController {
        radius,
        height: 2.0,
        offset: [0.0, radius, 0.0],
        slope_limit_degrees: 45.0,
        step_height: step,
        skin_width: 0.02,
        snap_to_ground: 0.1,
    }
}

#[test]
fn character_controllers_share_step_height_and_keep_their_radius() {
    let scene = three([
        controller(0.3, 0.2),
        controller(0.4, 0.3),
        controller(0.5, 0.4),
    ]);
    let mut batch = selected(&scene);
    let Properties::Controller(fields) = properties(&mut batch) else {
        panic!("shared controller")
    };
    assert!(fields.step.common.is_none());
    assert!(fields.radius.common.is_none());
    assert!(fields.offset.0[1].common.is_none());
    fields.step.text = "0.25".into();
    commit(&scene, &batch, |before, after| {
        let (
            Component::CharacterController {
                radius: kept,
                offset: kept_offset,
                ..
            },
            Component::CharacterController {
                radius,
                offset,
                step_height,
                ..
            },
        ) = (before, after)
        else {
            panic!("controller")
        };
        assert_eq!(*step_height, 0.25);
        assert_eq!((radius, offset), (kept, kept_offset), "untouched kept");
    });
}

fn agent(speed: f32, avoidance: bool) -> Component {
    Component::NavAgent(rot_scene::navigation::NavAgent {
        speed,
        avoidance,
        ..Default::default()
    })
}

#[test]
fn nav_agents_share_speed_and_keep_their_avoidance() {
    let scene = three([agent(1.0, true), agent(2.0, false), agent(3.0, true)]);
    let mut batch = selected(&scene);
    let Properties::Agent(fields) = properties(&mut batch) else {
        panic!("shared agent")
    };
    assert!(fields.speed.common.is_none());
    assert!(fields.avoidance.current().is_none());
    fields.speed.text = "4".into();
    commit(&scene, &batch, |before, after| {
        let (Component::NavAgent(before), Component::NavAgent(after)) = (before, after) else {
            panic!("agent")
        };
        assert_eq!(after.speed, 4.0);
        assert_eq!(after.avoidance, before.avoidance, "untouched kept");
    });
}

#[test]
fn ui_images_share_draw_as_and_keep_their_texture() {
    use rot_scene::game_ui::{UiImage, UiImageDrawAs};
    let image = |texture: &str, fill| {
        Component::UiImage(UiImage {
            texture: Some(texture.into()),
            fill,
            ..Default::default()
        })
    };
    let scene = three([image("a", 0.1), image("b", 0.5), image("c", 0.9)]);
    let mut batch = selected(&scene);
    let Properties::GameUi(fields) = properties(&mut batch) else {
        panic!("shared image")
    };
    let game_ui::Fields::Image {
        texture, draw_as, ..
    } = fields.as_mut()
    else {
        panic!("image")
    };
    assert!(texture.current().is_none(), "mixed texture");
    draw_as.set(UiImageDrawAs::Sliced);
    commit(&scene, &batch, |before, after| {
        let (Component::UiImage(before), Component::UiImage(after)) = (before, after) else {
            panic!("image")
        };
        assert_eq!(after.draw_as, UiImageDrawAs::Sliced);
        assert_eq!((&after.texture, after.fill), (&before.texture, before.fill));
    });
}

#[test]
fn particle_noise_strength_and_a_sub_emitter_trigger_edit_two_systems() {
    use rot_scene::particles::{ParticleNoise, ParticleSystem, SubEmitter, SubEmitterTrigger};
    let system = |strength, frequency, target: &str, count| {
        Component::ParticleSystem(ParticleSystem {
            noise: Some(ParticleNoise {
                strength,
                frequency,
                scroll_speed: 0.0,
            }),
            sub_emitters: vec![SubEmitter {
                trigger: SubEmitterTrigger::Death,
                target: target.into(),
                count,
            }],
            ..Default::default()
        })
    };
    // Two systems that fire the third object's plain one.
    let mut scene = three([
        system(1.0, 0.5, "", 10),
        system(2.0, 0.7, "", 20),
        Component::ParticleSystem(ParticleSystem::default()),
    ]);
    let target = scene.objects[2].id.clone();
    for object in &mut scene.objects[..2] {
        let Component::ParticleSystem(system) = &mut object.components[0].kind else {
            unreachable!()
        };
        system.sub_emitters[0].target = target.clone();
    }
    let objects: Vec<&ObjectNode> = scene.objects.iter().take(2).collect();
    let mut batch = MultiInspector::new(objects.into_iter()).unwrap();
    let Properties::Particles(fields) = properties(&mut batch) else {
        panic!("shared particles")
    };
    fields.edit_noise_strength(4.0);
    fields.edit_sub_trigger(0, SubEmitterTrigger::Collision);
    let mut session = ComponentSession::new(scene.clone()).unwrap();
    let edited = scene.objects[..2]
        .iter()
        .map(|object| batch.edit(object))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(session.put_objects(0, edited).unwrap(), 1);
    for (index, object) in session.scene().objects[..2].iter().enumerate() {
        let Component::ParticleSystem(system) = &object.components[0].kind else {
            panic!("particles")
        };
        let noise = system.noise.unwrap();
        assert_eq!(noise.strength, 4.0);
        assert_eq!(noise.frequency, [0.5, 0.7][index], "own frequency kept");
        assert_eq!(system.sub_emitters[0].trigger, SubEmitterTrigger::Collision);
        assert_eq!(
            system.sub_emitters[0].count,
            [10, 20][index],
            "own count kept"
        );
        assert_eq!(system.sub_emitters[0].target, target, "own target kept");
    }
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene);
}

#[test]
fn a_relative_edit_out_of_range_names_the_range() {
    let scene = three([
        agent(1.0, true),
        agent(NavAgent::MAX_SPEED, true),
        agent(3.0, true),
    ]);
    let mut batch = selected(&scene);
    let Properties::Agent(fields) = properties(&mut batch) else {
        panic!("shared agent")
    };
    fields.speed.text = "+=1".into();
    let refused = scene.objects[..3]
        .iter()
        .map(|object| batch.edit(object))
        .collect::<Result<Vec<_>, _>>()
        .unwrap_err();
    assert!(
        matches!(&refused, SceneError::Invalid(message) if message == "Speed: Enter 0 to 1000."),
        "{refused}"
    );
}

use rot_scene::navigation::NavAgent;

#[test]
fn lens_flares_share_intensity_and_size_and_keep_their_elements() {
    use rot_scene::lens_flare::{FlarePreset, LensFlare};
    let flare = |preset: FlarePreset, intensity| {
        Component::LensFlare(LensFlare {
            intensity,
            ..preset.flare()
        })
    };
    let [sun, lamp, streak] = FlarePreset::ALL;
    let scene = three([flare(sun, 1.0), flare(lamp, 2.0), flare(streak, 3.0)]);
    let mut batch = selected(&scene);
    let Properties::Flare(fields) = properties(&mut batch) else {
        panic!("shared flare")
    };
    assert!(fields.intensity.common.is_none());
    fields.intensity.text = "0.5".into();
    commit(&scene, &batch, |before, after| {
        let (Component::LensFlare(before), Component::LensFlare(after)) = (before, after) else {
            panic!("flare")
        };
        let expected = LensFlare {
            intensity: 0.5,
            ..before.clone()
        };
        assert_eq!(after, &expected, "only Intensity changes");
    });
}

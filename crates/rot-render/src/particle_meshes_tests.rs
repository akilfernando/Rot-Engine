//! How mesh particles join a view's draw groups, without a GPU.
use super::*;
use crate::{
    build_draw_groups, build_draw_groups_for_capture, light_layers, DrawScene, PreparedDraws,
};
use rot_scene::{
    particles::DrawMesh, AlphaMode, Object, OpaqueMaterial, Primitive, Scene, SceneDrawFrame,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn particle(id: u32, position: [f32; 3], size: f32) -> DrawMeshParticle {
    DrawMeshParticle {
        position,
        size,
        rotation: [0.0, 0.0, 0.0, 1.0],
        color: [1.0; 4],
        id,
    }
}

pub(super) fn look(primitive: Option<Primitive>, material: Option<&str>) -> DrawMesh {
    DrawMesh {
        mesh: None,
        primitive,
        material: material.map(str::to_owned),
        cast_shadows: true,
    }
}

/// A frame of systems, each owned by the object of its name.
pub(super) fn particles(
    systems: Vec<(&str, DrawMesh, Vec<DrawMeshParticle>)>,
) -> Arc<ParticleFrame> {
    let mut frame = ParticleFrame::default();
    for (owner, look, particles) in systems {
        frame.mesh_systems.push(DrawMeshSystem {
            owner_id: Some(owner.into()),
            component_id: format!("{owner}-system").into(),
            draw: Arc::new(look),
            start: frame.meshes.len(),
            count: particles.len(),
        });
        frame.meshes.extend(particles);
    }
    Arc::new(frame)
}

fn material(alpha_mode: AlphaMode, tint: [f32; 3]) -> OpaqueMaterial {
    OpaqueMaterial {
        alpha_mode,
        tint,
        ..Default::default()
    }
}

fn frame(scene: &Scene, meshes: Arc<ParticleFrame>) -> SceneDrawFrame {
    let mut frame = SceneDrawFrame::new(scene.clone(), None);
    frame.set_particles(Some(meshes));
    frame
}

/// The view from z = 10 of ten units each side and five up and down.
fn prepare(draw: &DrawScene<'_>, shadows: bool, capture: bool) -> PreparedDraws {
    let view = Mat4::look_at_rh(Vec3::Z * 10., Vec3::ZERO, Vec3::Y);
    let projection = Mat4::orthographic_rh(-10., 10., -5., 5., 0.1, 30.);
    let build = if capture {
        build_draw_groups_for_capture
    } else {
        build_draw_groups::<false>
    };
    build(
        draw,
        draw.scene,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
        false,
        projection * view,
        [0., 0., 1., 0.],
        shadows,
    )
}

fn cube(id: &str, material: Option<&str>, translation: [f32; 3], scale: f32) -> Object {
    let mut cube = Object::cube(id, None);
    cube.transform.translation = translation;
    cube.transform.scale = [scale; 3];
    cube.material = material.map(str::to_owned);
    cube
}

#[test]
fn a_particle_is_the_instance_a_mesh_renderer_there_would_be() {
    let (at, size) = ([1.0, -2.0, 0.5], 0.75);
    for id in [None, Some("stone"), Some("cutout"), Some("gone")] {
        let mut scene = Scene::empty("rocks");
        scene
            .materials
            .insert("stone".into(), material(AlphaMode::Opaque, [0.5, 0.4, 0.3]));
        scene
            .materials
            .insert("cutout".into(), material(AlphaMode::Mask, [1.0; 3]));
        let mut objects = scene.clone();
        let mut object = cube("rock", id, at, size);
        object.color = [0.2, 0.6, 0.9, 1.0];
        objects.objects.push(object);
        let mut rock = particle(0, at, size);
        rock.color = [0.2, 0.6, 0.9, 1.0];
        let frame = frame(
            &scene,
            particles(vec![("blast", look(None, id), vec![rock])]),
        );
        let drawn = prepare(&DrawScene::from_frame(&frame), true, false);
        let expected = prepare(&(&objects).into(), true, false);
        assert_eq!(drawn.groups.len(), 1);
        let (left, right) = (&drawn.groups[0], &expected.groups[0]);
        assert_eq!(left.binding, right.binding);
        assert_eq!(left.alpha_mode, right.alpha_mode);
        assert_eq!((left.casts_shadows, &left.range), (true, &(0..1)));
        assert_eq!(
            bytemuck::cast_slice::<_, f32>(&left.instances),
            bytemuck::cast_slice::<_, f32>(&right.instances),
            "{id:?}"
        );
        assert_eq!(drawn.triangles, expected.triangles);
    }
}

#[test]
fn particles_batch_with_one_another_and_with_objects_that_look_alike() {
    let mut scene = Scene::empty("rocks");
    scene
        .materials
        .insert("stone".into(), material(AlphaMode::Opaque, [0.5; 3]));
    scene
        .objects
        .push(cube("boulder", Some("stone"), [0.0; 3], 2.0));
    let ball = Some(Primitive::Sphere);
    let frame = frame(
        &scene,
        particles(vec![
            (
                "left",
                look(None, Some("stone")),
                (0..300)
                    .map(|id| particle(id, [-1.0, 0.0, 0.0], 0.5))
                    .collect(),
            ),
            (
                "right",
                look(None, Some("stone")),
                (0..200)
                    .map(|id| particle(id, [1.0, 0.0, 0.0], 0.5))
                    .collect(),
            ),
            ("balls", look(ball, None), vec![particle(0, [0.0; 3], 1.0)]),
        ]),
    );
    let draw = DrawScene::from_frame(&frame);
    let drawn = prepare(&draw, true, false);
    let counts: Vec<_> = drawn
        .groups
        .iter()
        .map(|group| (group.primitive, group.instances.len()))
        .collect();
    assert_eq!(counts, [(None, 501), (ball, 1)]);
    // Picking and framing walk the scene's objects, which hold no particle.
    assert_eq!(draw.pickable_objects().count(), 1);
}

#[test]
fn a_particle_out_of_view_only_casts_and_only_while_it_may() {
    let scene = Scene::empty("rocks");
    let far = vec![
        particle(0, [0.0; 3], 1.0),
        particle(1, [500.0, 0.0, 0.0], 1.0),
        // Its corner reaches the view's edge at 10.
        particle(2, [10.4, 0.0, 0.0], 1.0),
    ];
    let counts = |cast_shadows: bool, shadows: bool| {
        let look = rot_scene::particles::DrawMesh {
            cast_shadows,
            ..look(None, None)
        };
        let frame = frame(&scene, particles(vec![("blast", look, far.clone())]));
        let drawn = prepare(&DrawScene::from_frame(&frame), shadows, false);
        let group = &drawn.groups[0];
        assert_eq!(group.casts_shadows, cast_shadows);
        assert_eq!(drawn.culled_objects, 1);
        (group.visible_range.len(), group.range.len())
    };
    assert_eq!(counts(true, true), (2, 3));
    assert_eq!(counts(true, false), (2, 2));
    assert_eq!(counts(false, true), (2, 2));
}

#[test]
fn blended_particles_sort_one_by_one_with_glass() {
    let mut scene = Scene::empty("rocks");
    scene
        .materials
        .insert("glass".into(), material(AlphaMode::Blend, [0.5; 3]));
    scene
        .materials
        .insert("ice".into(), material(AlphaMode::Blend, [0.9; 3]));
    scene
        .objects
        .push(cube("pane", Some("glass"), [0.0; 3], 1.0));
    let mut near = particle(1, [0.0, 0.0, 2.0], 0.5);
    near.color[3] = 0.25;
    let frame = frame(
        &scene,
        particles(vec![(
            "shards",
            look(None, Some("ice")),
            vec![near, particle(0, [0.0, 0.0, -2.0], 0.5)],
        )]),
    );
    let drawn = prepare(&DrawScene::from_frame(&frame), true, false);
    // Far to near: the shard behind, the pane, the shard in front.
    let depths: Vec<(f32, f32)> = drawn
        .groups
        .iter()
        .flat_map(|group| {
            assert_eq!(group.alpha_mode, AlphaMode::Blend);
            assert!(!group.casts_shadows);
            &group.instances
        })
        .map(|instance| (instance.model[3][2], instance.pbr_params[3]))
        .collect();
    assert_eq!(depths, [(-2.0, 1.0), (0.0, 1.0), (2.0, 0.25)]);
}

#[test]
fn particles_take_their_objects_layer_and_leave_with_it() {
    use rot_scene::component_scene::{ComponentScene, ObjectNode};
    const DEBRIS: u8 = 3;
    let mut settings = rot_scene::physics_settings::PhysicsSettings::default();
    settings
        .set_layer_name(DEBRIS, Some("Debris".into()))
        .unwrap();
    let mut authored =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("rocks")).unwrap())
            .unwrap();
    authored.objects.push(ObjectNode {
        id: "blast".into(),
        name: "Blast".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: DEBRIS,
        layer_generation: 0,
        transform: Default::default(),
        components: Vec::new(),
    });
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&authored, 1, &Default::default())
            .unwrap();
    frame.set_object_layers(Some(Arc::new(
        rot_scene::camera_culling::ObjectLayers::resolve(&authored, &settings, None),
    )));
    frame.set_particles(Some(particles(vec![(
        "blast",
        look(None, None),
        vec![particle(0, [0.0; 3], 1.0)],
    )])));
    let draw = DrawScene::from_frame(&frame);
    let drawn = prepare(&draw, true, false);
    assert_eq!(
        light_layers::object_layer(&drawn.groups[0].instances[0]),
        u32::from(DEBRIS)
    );
    let hidden = DrawScene {
        hidden_layers: 1 << DEBRIS,
        ..draw
    };
    assert!(prepare(&hidden, true, false).groups.is_empty());
}

#[test]
fn a_new_particle_in_an_old_ones_place_has_a_key_of_its_own() {
    let mut scene = Scene::empty("rocks");
    scene
        .objects
        .push(cube("boulder", None, [3.0, 0.0, 0.0], 1.0));
    let keys = |ids: [u32; 2]| {
        let frame = frame(
            &scene,
            particles(vec![(
                "blast",
                look(None, None),
                ids.map(|id| particle(id, [id as f32, 0.0, 0.0], 0.5))
                    .to_vec(),
            )]),
        );
        let draw = DrawScene {
            motion_vectors: true,
            ..DrawScene::from_frame(&frame)
        };
        let drawn = prepare(&draw, true, false);
        drawn.velocity.unwrap().instance_keys()
    };
    // The boulder, then the particles, whose places shift as 0 ends.
    let first = keys([0, 1]);
    let second = keys([1, 2]);
    assert_eq!(first.len(), 3);
    assert!(first.iter().chain(&second).all(Option::is_some));
    assert_eq!(first[0], second[0]);
    assert_eq!(first[2], second[1], "particle 1 is found again");
    assert!(!first.contains(&second[2]), "particle 2 is new");
}

#[test]
fn a_frame_capture_names_the_object_that_emitted_each_particle() {
    let mut scene = Scene::empty("rocks");
    scene
        .materials
        .insert("glass".into(), material(AlphaMode::Blend, [0.5; 3]));
    scene
        .objects
        .push(cube("boulder", None, [3.0, 0.0, 0.0], 1.0));
    let frame = frame(
        &scene,
        particles(vec![
            ("blast", look(None, None), vec![particle(0, [0.0; 3], 0.5)]),
            (
                "shards",
                look(None, Some("glass")),
                vec![particle(0, [0.0; 3], 0.5)],
            ),
        ]),
    );
    let drawn = prepare(&DrawScene::from_frame(&frame), true, true);
    let sources: Vec<_> = drawn
        .debug_sources
        .as_ref()
        .unwrap()
        .iter()
        .map(|source| (source.object.to_string(), source.material.as_deref()))
        .collect();
    assert_eq!(
        sources,
        [
            ("boulder".to_owned(), None),
            ("blast".to_owned(), None),
            ("shards".to_owned(), Some("glass")),
        ]
    );
}

#[test]
fn a_range_past_the_frame_draws_nothing() {
    let scene = Scene::empty("rocks");
    let mut broken = Arc::into_inner(particles(vec![(
        "blast",
        look(None, None),
        vec![particle(0, [0.0; 3], 0.5)],
    )]))
    .unwrap();
    broken.mesh_systems[0].count = 2;
    let frame = frame(&scene, Arc::new(broken));
    assert!(prepare(&DrawScene::from_frame(&frame), true, false)
        .groups
        .is_empty());
}

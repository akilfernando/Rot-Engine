use super::*;
use crate::component_scene::{ComponentInstance, ComponentSession};
use crate::sprite::SpriteDraw;
use crate::{ComponentDrawPlan, Scene, SceneDrawFrame, Session};

/// A strip of 40 by 10 pixels with an upper arm and a forearm, and a hand
/// bone turned up from it.
fn arm() -> Rig2d {
    let bone = |name: &str, parent: Option<&str>, from, to| RigBone {
        name: name.into(),
        parent: parent.map(str::to_owned),
        from,
        to,
        order: 0,
    };
    let rig = Rig2d {
        picture: [40, 10],
        rect: [0, 0, 40, 10],
        settings: RigSettings::default(),
        bones: vec![
            bone("upper", None, [0.0, 5.0], [20.0, 5.0]),
            bone("fore", Some("upper"), [20.0, 5.0], [35.0, 5.0]),
            bone("hand", Some("fore"), [35.0, 5.0], [40.0, 0.0]),
        ],
        outline: vec![vec![0, 1, 2, 3]],
        points: vec![[0.0, 0.0], [40.0, 0.0], [40.0, 10.0], [0.0, 10.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        weights: vec![
            vec![(0, 1.0)],
            vec![(2, 1.0)],
            vec![(1, 1.0)],
            vec![(0, 1.0)],
        ],
    };
    rig.validate().unwrap();
    rig
}

fn sprite() -> SpriteRenderer {
    SpriteRenderer {
        texture: Some("arm".into()),
        size: [4.0, 1.0],
        rig: Some("arm-rig".into()),
        ..SpriteRenderer::default()
    }
}

fn node(id: &str, parent: Option<&str>, transform: Transform, parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        transform,
        enabled: true,
        components: (parts.into_iter().enumerate())
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

/// A turned and stretched hero whose arm sprite has its bones as children.
fn scene(sprite: SpriteRenderer) -> ComponentScene {
    let rig = arm();
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("rig")).unwrap()).unwrap();
    let skin = Component::Skin {
        joints: rig.bones.iter().map(|bone| bone.name.clone()).collect(),
        inverse_bind_matrices: inverse_binds(&sprite, &rig),
    };
    let placed = Transform {
        translation: [3.0, -1.0, 0.5],
        rotation: [0.0, 0.0, 0.4],
        scale: [1.5, 1.5, 1.0],
    };
    let rests = rest_transforms(&sprite, &rig);
    scene.objects = vec![node(
        "hero",
        None,
        placed,
        vec![Component::SpriteRenderer(sprite), skin],
    )];
    for (bone, rest) in rig.bones.iter().zip(rests) {
        let parent = bone.parent.as_deref().unwrap_or("hero");
        scene
            .objects
            .push(node(&bone.name, Some(parent), rest, Vec::new()));
    }
    scene.validate().unwrap();
    scene
}

fn frame(scene: &ComponentScene) -> SceneDrawFrame {
    ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap()
}

fn skins(frame: &SceneDrawFrame) -> Vec<Mat4> {
    frame.hierarchy().unwrap().skin_matrices().to_vec()
}

#[track_caller]
fn same(found: &[Mat4], expected: &[Mat4]) {
    assert_eq!(found.len(), expected.len());
    for (a, b) in found.iter().zip(expected) {
        assert!(a.abs_diff_eq(*b, 2e-4), "{a}\n{b}");
    }
}

#[test]
fn bones_at_rest_leave_the_picture_as_it_is() {
    let scene = scene(sprite());
    let frame = frame(&scene);
    let draw = frame.hierarchy().unwrap();
    assert_eq!(draw.skin_range(0), (0, 3));
    let whole = draw.matrices()[0];
    same(draw.skin_matrices(), &[whole; 3]);
    let object = &frame.scene().objects[0];
    assert_eq!(object.mesh.as_deref(), Some("arm-rig"));
    assert_eq!(object.primitive, Some(crate::Primitive::Plane));
}

#[test]
fn a_turned_bone_carries_its_points_and_the_bones_on_it() {
    let mut scene = scene(sprite());
    // The forearm a quarter turn up, on the object's own axes.
    scene.objects[2].transform.rotation[2] += std::f32::consts::FRAC_PI_2;
    let skin = skins(&frame(&scene));
    let world = DMat4::from_scale_rotation_translation(
        DVec3::new(1.5, 1.5, 1.0),
        DQuat::from_rotation_z(f64::from(0.4_f32)),
        DVec3::new(3.0, -1.0, 0.5),
    );
    // The mesh's corners, in the Plane's space, and where they go in the
    // hero's: the elbow is at (0, 0) and the hand's corner at (2, 0.5).
    let at = |joint: usize, corner: [f32; 3]| skin[joint].transform_point3(corner.into());
    let place = |x: f64, y: f64| world.transform_point3(DVec3::new(x, y, 0.0)).as_vec3();
    for (joint, corner, expected) in [
        (0, [-5.0, 0.0, -5.0], place(-2.0, 0.5)),
        (1, [5.0, 0.0, 5.0], place(0.5, 2.0)),
        (2, [5.0, 0.0, -5.0], place(-0.5, 2.0)),
    ] {
        let found = at(joint, corner);
        assert!((found - expected).length() < 1e-4, "{found} {expected}");
    }
}

#[test]
fn a_flip_mirrors_the_bent_picture_and_a_script_can_undo_it() {
    let bent = |flip_x, flip_y| {
        let mut scene = scene(SpriteRenderer {
            flip_x,
            flip_y,
            ..sprite()
        });
        scene.objects[2].transform.rotation[2] += 0.7;
        scene
    };
    let plain = frame(&bent(false, false));
    let flipped = frame(&bent(true, false));
    let world = DMat4::from_scale_rotation_translation(
        DVec3::new(1.5, 1.5, 1.0),
        DQuat::from_rotation_z(f64::from(0.4_f32)),
        DVec3::new(3.0, -1.0, 0.5),
    );
    let turned: Vec<Mat4> = (skins(&plain).iter())
        .map(|skin| {
            let own = world.inverse() * skin.as_dmat4();
            (world * DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0)) * own).as_mat4()
        })
        .collect();
    same(&skins(&flipped), &turned);
    // Its picture is not mirrored as well, nor are its bones moved.
    let material = |frame: &SceneDrawFrame| {
        let scene = frame.scene();
        scene.materials["sprite.hero-0"].uv_tiling
    };
    assert_eq!(material(&flipped), [1.0, 1.0]);
    // Scripts flip it through the sprite table, as often as they like.
    let table = |flips| {
        let draw = SpriteDraw {
            uv_transform: None,
            quad: None,
            sorting_order: 0,
            flips,
        };
        Some(Arc::new(SpriteFrame(
            [("sprite.hero-0".into(), draw)].into(),
        )))
    };
    let mut live = plain.clone();
    for _ in 0..3 {
        live.set_sprites(table(Some([true, false])));
        same(&skins(&live), &turned);
    }
    live.set_sprites(table(Some([true, true])));
    same(&skins(&live), &skins(&frame(&bent(true, true))));
    live.set_sprites(None);
    same(&skins(&live), &skins(&plain));
    same(&skins(&plain), &skins(&frame(&bent(false, false))));
}

#[test]
fn a_rig_without_a_skin_or_with_a_turned_off_one_shows_the_picture() {
    let mut scene = scene(sprite());
    scene.objects[0].components[1].enabled = false;
    let frame = frame(&scene);
    let draw = frame.hierarchy().unwrap();
    assert_eq!(draw.skin_range(0), (0, 1));
    same(draw.skin_matrices(), &[draw.matrices()[0]]);
}

#[test]
fn a_sprite_without_a_rig_draws_as_before() {
    let mut plain = scene(SpriteRenderer {
        rig: None,
        flip_x: true,
        ..sprite()
    });
    let drawn = frame(&plain);
    let draw = drawn.hierarchy().unwrap();
    assert!(draw.skin_matrices().is_empty() || draw.skin_range(0) == (0, 0));
    assert_eq!(drawn.scene().objects[0].mesh, None);
    assert_eq!(
        drawn.scene().materials["sprite.hero-0"].uv_tiling,
        [-1.0, 1.0]
    );
    // No field is written for it.
    plain.objects.truncate(1);
    let Component::SpriteRenderer(sprite) = &plain.objects[0].components[0].kind else {
        panic!()
    };
    assert!(!serde_json::to_string(sprite).unwrap().contains("rig"));
}

#[test]
fn a_change_of_size_or_rig_is_noticed_and_a_picture_of_the_same_size_is_not() {
    let rig = arm();
    let held = inverse_binds(&sprite(), &rig);
    assert!(matches_rig(&sprite(), &rig, &held));
    let other = SpriteRenderer {
        texture: Some("other".into()),
        flip_x: true,
        ..sprite()
    };
    assert!(matches_rig(&other, &rig, &held));
    let wider = SpriteRenderer {
        size: [4.1, 1.0],
        ..sprite()
    };
    assert!(!matches_rig(&wider, &rig, &held));
    let mut moved = rig.clone();
    moved.bones[1].from[0] += 1.0;
    assert!(!matches_rig(&sprite(), &moved, &held));
    moved = rig;
    moved.bones.pop();
    assert!(!matches_rig(&sprite(), &moved, &held));
}

#[test]
fn a_deleted_bone_hands_its_points_on_and_undo_brings_it_back() {
    let mut bent = scene(sprite());
    bent.objects[1].transform.rotation[2] += 0.5;
    bent.objects[2].transform.rotation[2] += 0.3;
    let before = skins(&frame(&bent));
    let mut session = ComponentSession::new(bent.clone()).unwrap();
    let revision = session.revision();
    let revision = session.remove_subtree(revision, "fore").unwrap();
    // The forearm and the hand on it now move as the upper arm does.
    let after = skins(&frame(session.scene()));
    same(&after, &[before[0]; 3]);
    let revision = session.undo(revision).unwrap();
    assert_eq!(session.scene().objects, bent.objects);
    // With no bone left it is the picture itself.
    session.remove_subtree(revision, "upper").unwrap();
    let gone = frame(session.scene());
    let whole = gone.hierarchy().unwrap().matrices()[0];
    same(&skins(&gone), &[whole; 3]);
}

#[test]
fn a_copy_of_a_character_has_bones_of_its_own() {
    let mut session = ComponentSession::new(scene(sprite())).unwrap();
    let revision = session.revision();
    session.duplicate_selection(revision, &["hero"]).unwrap();
    let copy = (session.scene().objects.iter())
        .find(|object| object.parent.is_none() && object.id != "hero")
        .unwrap();
    let Component::Skin { joints, .. } = &copy.components[1].kind else {
        panic!()
    };
    assert_eq!(joints.len(), 3);
    for joint in joints {
        assert!(!["upper", "fore", "hand"].contains(&joint.as_str()));
        assert!(session.scene().objects.iter().any(|o| o.id == *joint));
    }
}

/// Create Bones on a sprite, then the rig edited: a bone renamed, one moved,
/// one gone and one new.
#[test]
fn bones_are_created_and_follow_an_edit_of_the_rig() {
    let rig = arm();
    let mut bare = scene(sprite());
    bare.objects.truncate(1);
    bare.objects[0].components.truncate(1);
    let mut count = 0;
    let mut new_id = || {
        count += 1;
        format!("new-{count}")
    };
    let made = bone_objects(&bare, "hero", &rig, None, &mut new_id).unwrap();
    // The same bones as by hand, under names of their own.
    let by_hand = scene(sprite());
    assert_eq!(made.len(), 4);
    for (made, by_hand) in made.iter().zip(&by_hand.objects).skip(1) {
        assert_eq!(made.name, by_hand.name);
        assert_eq!(made.transform, by_hand.transform);
    }
    assert_eq!(made[1].parent.as_deref(), Some("hero"));
    assert_eq!(made[2].parent.as_ref(), Some(&made[1].id));
    let mut boned = bare.clone();
    boned.objects.clone_from(&made);
    boned.validate().unwrap();
    same(&skins(&frame(&boned)), &skins(&frame(&by_hand)));
    // Again changes nothing but a pose, and finds a bone by its name.
    boned.objects[2].transform.rotation[2] += 0.5;
    let again = bone_objects(&boned, "hero", &rig, None, &mut new_id).unwrap();
    assert_eq!(again, made);

    let mut edited = rig.clone();
    assert!(edited.rename_bone(1, "forearm"));
    edited.remove_bone(2);
    edited.bones[1].to = [30.0, 5.0];
    edited.bones.push(RigBone {
        name: "thumb".into(),
        parent: Some("forearm".into()),
        from: [30.0, 5.0],
        to: [34.0, 1.0],
        order: 0,
    });
    let before = RigBefore {
        rig: &rig,
        was: &[Some(0), Some(1), None],
    };
    boned.objects[1].transform.rotation[2] = 0.7;
    let after = bone_objects(&boned, "hero", &edited, Some(before), &mut new_id).unwrap();
    let (joints, binds) = skin_of(&after[0]).unwrap();
    let ids = [&made[1].id, &made[2].id, &after[3].id].map(Clone::clone);
    assert_eq!(joints, ids);
    assert!(matches_rig(&sprite(), &edited, binds));
    // The posed upper arm stays posed; the forearm took its new name. Its
    // turning point did not move, so nor did it.
    assert_eq!(after[1], boned.objects[1]);
    assert_eq!(after[2].name, "forearm");
    assert_eq!(after[2].transform, boned.objects[2].transform);
    assert_eq!(after[3].parent.as_ref(), Some(&made[2].id));
    assert!(!after.iter().any(|object| object.name == "hand"));

    assert!(bone_objects(&boned, "gone", &rig, None, &mut new_id).is_err());
    edited.bones.clear();
    assert!(bone_objects(&boned, "hero", &edited, None, &mut new_id).is_err());
}

#[test]
fn a_renamed_and_reparented_bone_still_bends() {
    // On another object, a bone goes on bending the picture.
    let mut moved = scene(sprite());
    let before = skins(&frame(&moved));
    moved.objects[3].name = "Hand of the hero".into();
    moved.objects[3].parent = None;
    moved.validate().unwrap();
    let after = skins(&frame(&moved));
    same(&after[..2], &before[..2]);
    assert!(!after[2].abs_diff_eq(before[2], 1e-3));
}

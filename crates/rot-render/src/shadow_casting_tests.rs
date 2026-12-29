//! Cast Shadows per renderer in the caster list: static, instanced and
//! skinned rows, the colour ranges, and the number of shadow draws.
use super::*;
use crate::{build_draw_groups, Camera, DrawGroup, PreparedDraws, ViewPreset};
use rot_scene::component_scene::{ComponentInstance, ObjectNode};
use rot_scene::{CastShadows, Session, Transform};

fn node(id: &str, x: f32, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform: Transform {
            translation: [x, 0.0, 0.0],
            ..Transform::default()
        },
        enabled: true,
        components,
    }
}

fn renderer(id: &str, geometry: Geometry, cast_shadows: CastShadows) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry,
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows,
            is_static: false,
        },
    }
}

fn skin(id: &str, bone: &str) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Skin {
            joints: vec![bone.into()],
            inverse_bind_matrices: vec![Mat4::IDENTITY.to_cols_array()],
        },
    }
}

/// Three cubes sharing one batch, and two skinned triangles sharing another.
fn scene(cubes: [CastShadows; 3], skinned: [CastShadows; 2]) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("cast-shadows")).unwrap()).unwrap();
    let tri = || Geometry::Imported {
        asset: "tri".into(),
    };
    scene.objects = vec![
        node("bone", 0.0, vec![]),
        node(
            "cube-a",
            -2.0,
            vec![renderer("ra", Geometry::Cube, cubes[0])],
        ),
        node(
            "cube-b",
            0.0,
            vec![renderer("rb", Geometry::Cube, cubes[1])],
        ),
        node(
            "cube-c",
            2.0,
            vec![renderer("rc", Geometry::Cube, cubes[2])],
        ),
        node(
            "skin-a",
            -1.0,
            vec![renderer("sa", tri(), skinned[0]), skin("ka", "bone")],
        ),
        node(
            "skin-b",
            1.0,
            vec![renderer("sb", tri(), skinned[1]), skin("kb", "bone")],
        ),
    ];
    scene
}

fn meshes() -> BTreeMap<String, Arc<rot_assets::Mesh>> {
    let mut mesh = rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    mesh.skin_joints = Some(vec![[0, 0, 0, 0]; 3]);
    mesh.skin_weights = Some(vec![[1.0, 0.0, 0.0, 0.0]; 3]);
    BTreeMap::from([("tri".into(), Arc::new(mesh))])
}

fn groups(
    preview: &ComponentPreview,
    selected: &[&str],
    selection_feedback: bool,
    shadow_enabled: bool,
) -> Vec<DrawGroup> {
    let mut camera = Camera {
        distance: 12.0,
        ..Default::default()
    };
    camera.set_preset(ViewPreset::Front);
    let (view, projection, _) = camera.matrices(16. / 9.);
    let draw = preview.draw_scene();
    let PreparedDraws { groups, .. } = build_draw_groups::<false>(
        &draw,
        preview.scene(),
        &meshes(),
        &BTreeMap::new(),
        selected,
        selection_feedback,
        projection * view,
        camera.eye_mode(),
        shadow_enabled,
    );
    groups
}

/// The shadow passes draw each casting group once per cascade or tile.
fn shadow_draws(groups: &[DrawGroup]) -> usize {
    groups
        .iter()
        .filter(|group| group.casts_shadows && !group.instances.is_empty())
        .count()
}

/// Instances the shadow passes draw, and instances the colour passes draw,
/// identified by their x translation and whether they are skinned.
type Drawn = Vec<(i32, bool)>;

fn casters_and_drawn(groups: &[DrawGroup]) -> (Drawn, Drawn) {
    let mut casters = Vec::new();
    let mut drawn = Vec::new();
    for group in groups {
        for (index, instance) in group.instances.iter().enumerate() {
            let skinned = instance.normal[1][3].to_bits() > 0;
            let key = (instance.model[3][0].round() as i32, skinned);
            if group.casts_shadows {
                casters.push(key);
            }
            if index < group.visible_range.len() {
                drawn.push(key);
            }
        }
    }
    casters.sort();
    drawn.sort();
    (casters, drawn)
}

#[test]
fn cast_shadows_selects_casters_for_static_instanced_and_skinned_rows() {
    use CastShadows::{Off, On, ShadowsOnly};
    let all_on = project(&scene([On; 3], [On; 2])).unwrap();
    let at_defaults = groups(&all_on, &[], true, true);
    // One instanced cube batch and one skinned batch.
    assert_eq!(shadow_draws(&at_defaults), 2);
    let (casters, drawn) = casters_and_drawn(&at_defaults);
    let every = vec![(-2, false), (-1, true), (0, false), (1, true), (2, false)];
    assert_eq!(casters, every);
    assert_eq!(drawn, every);

    let mixed = project(&scene([On, Off, ShadowsOnly], [Off, ShadowsOnly])).unwrap();
    let mixed_groups = groups(&mixed, &[], true, true);
    let (casters, drawn) = casters_and_drawn(&mixed_groups);
    // Off leaves the caster list; Shadows Only stays in it.
    assert_eq!(casters, vec![(-2, false), (1, true), (2, false)]);
    // Shadows Only leaves the colour draws; Off stays in them.
    assert_eq!(drawn, vec![(-2, false), (-1, true), (0, false)]);
    // Batches split by casting, never by Shadows Only: the On and Shadows
    // Only cubes still share one instanced group.
    let cube_casters = mixed_groups
        .iter()
        .find(|group| group.casts_shadows && group.mesh.is_none())
        .unwrap();
    assert_eq!(cube_casters.instances.len(), 2);
    assert_eq!(cube_casters.visible_range.len(), 1);
    // A skinned Shadows Only row draws in the skinned casting batch.
    assert_eq!(shadow_draws(&mixed_groups), 2);

    // Turning every renderer Off leaves nothing for the shadow passes.
    let none = project(&scene([Off; 3], [Off; 2])).unwrap();
    let none_groups = groups(&none, &[], true, true);
    assert_eq!(shadow_draws(&none_groups), 0);
    assert_eq!(casters_and_drawn(&none_groups).1, every);
}

#[test]
fn shadows_only_is_drawn_in_the_scene_view_only_while_selected() {
    use CastShadows::{On, ShadowsOnly};
    let preview = project(&scene([On, On, ShadowsOnly], [On; 2])).unwrap();
    let drawn = |selected: &[&str], feedback: bool| {
        casters_and_drawn(&groups(&preview, selected, feedback, true)).1
    };
    assert!(!drawn(&[], true).contains(&(2, false)));
    // The Scene view (selection feedback) shows a selected one as usual.
    assert!(drawn(&["cube-c"], true).contains(&(2, false)));
    // Game draws without selection feedback and never shows it.
    assert!(!drawn(&["cube-c"], false).contains(&(2, false)));
    // Without shadows it has nothing to do and is left out entirely.
    let unlit = groups(&preview, &[], true, false);
    assert!(unlit
        .iter()
        .flat_map(|group| &group.instances)
        .all(|instance| instance.model[3][0].round() as i32 != 2));
}

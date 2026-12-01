//! New Project templates. Each one builds an ordinary scene through the
//! normal `Session` edits, so a template scene is saved, reopened and edited
//! exactly like one a creator made by hand.
use rot_scene::{Object, PlayerAnchor, PlayerView, Scene, SceneError, Session, Transform};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::scene_editor) enum Template {
    /// A scene with only the default sun.
    Empty,
    /// Ground, sun, a cube and a game camera looking at it.
    #[default]
    Basic3d,
}

impl Template {
    pub(in crate::scene_editor) const ALL: [Self; 2] = [Self::Empty, Self::Basic3d];

    pub(in crate::scene_editor) fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::Basic3d => "Basic 3D",
        }
    }

    pub(in crate::scene_editor) fn tooltip(self) -> &'static str {
        match self {
            Self::Empty => "A scene with a sun and nothing else",
            Self::Basic3d => "Ground, sun, a cube and a game camera",
        }
    }

    /// The first scene of a new project made from this template.
    pub(in crate::scene_editor) fn save_new(self, path: &Path) -> Result<(), SceneError> {
        let mut session = Session::new(Scene::authored_empty("main"))?;
        enable_sun_shadow(&mut session)?;
        if self == Self::Basic3d {
            basic_3d(&mut session)?;
        }
        let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(&session)?;
        scene.apply_new_scene_look();
        scene.save_new(path)
    }
}

fn basic_3d(session: &mut Session) -> Result<(), SceneError> {
    let ids = session.allocate_object_ids(2)?;
    let mut ground = Object::cube(ids[0].clone(), Some("Ground".into()));
    ground.transform = Transform {
        translation: [0.0, -0.05, 0.0],
        scale: [20.0, 0.1, 20.0],
        ..Transform::default()
    };
    ground.color = [0.16, 0.18, 0.15, 1.0];
    let revision = session.create(session.scene().revision, ground)?;
    let mut cube = Object::cube(ids[1].clone(), Some("Cube".into()));
    cube.transform.translation = [0.0, 0.5, 0.0];
    cube.color = [0.8, 0.8, 0.8, 1.0];
    let mut revision = session.create(revision, cube)?;
    // Keep the sun's gizmo off the cube, as Unity places its Directional Light.
    let sun = session
        .scene()
        .lighting
        .lights()
        .next()
        .map(|(id, light)| (id.to_owned(), light.clone()));
    if let Some((id, mut light)) = sun {
        light.transform.translation = [-3.0, 3.0, -2.0];
        revision = session.set_light(revision, &id, light)?;
    }
    add_game_camera(session, revision)
}

const NEW_SCENE_DEPTH_BIAS: f32 = 1.5;
const NEW_SCENE_NORMAL_BIAS: f32 = 1.5;

/// A new scene's sun casts shadows, as the default directional light does
/// in Unity and Unreal. Lights a creator adds later keep the plain default.
pub(in crate::scene_editor) fn enable_sun_shadow(session: &mut Session) -> Result<u64, SceneError> {
    let revision = session.scene().revision;
    let sun = session
        .scene()
        .lighting
        .lights()
        .find(|(_, light)| matches!(light.kind, rot_scene::LightKind::Directional { .. }))
        .map(|(id, light)| (id.to_owned(), light.clone()));
    let Some((id, mut light)) = sun else {
        return Ok(revision);
    };
    if let rot_scene::LightKind::Directional { shadow } = &mut light.kind {
        shadow.enabled = true;
        // The stock biases leave acne on large flat ground under a low sun.
        shadow.depth_bias_texels = NEW_SCENE_DEPTH_BIAS;
        shadow.normal_bias_texels = NEW_SCENE_NORMAL_BIAS;
    }
    session.set_light(revision, &id, light)
}

/// The Gameplay Camera of a new scene: in front of the origin and a little
/// above it, as the Game view of the Basic 3D template looks at its cube.
pub(in crate::scene_editor) fn add_game_camera(
    session: &mut Session,
    revision: u64,
) -> Result<(), SceneError> {
    session.set_player_view(
        revision,
        Some(PlayerView {
            anchor: PlayerAnchor::Fixed {
                position: [0.0, 0.5, 0.0],
            },
            yaw: 0.0,
            pitch: 0.35,
            distance: 7.0,
            vertical_fov_degrees: 60.0,
        }),
    )?;
    Ok(())
}

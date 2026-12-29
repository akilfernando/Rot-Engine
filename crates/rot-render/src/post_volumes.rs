//! Post Process Volumes and the camera's own Post-processing, resolved for
//! one view.
use glam::Mat4;

use crate::DrawScene;

/// The post-processing a view with this view matrix draws: the frame's own
/// (the scene's, or what a script set), then the volumes that reach its
/// camera, then its camera's Post-processing choice
/// (`rot_scene::camera_post::resolve_view`). None leaves the frame's own
/// untouched.
///
/// The eye comes from the view matrix because a camera's drawn pose is only
/// final here, after blends and shake; an orthographic camera's packed eye
/// is a direction, not a position.
pub(crate) fn for_view(draw: &DrawScene<'_>, view: Mat4) -> Option<rot_scene::PostProcess> {
    if draw.post_volumes.is_empty() && draw.camera_post.is_none() {
        return None;
    }
    let eye = view.inverse().w_axis.truncate().as_dvec3();
    rot_scene::camera_post::resolve_view(
        draw.post_process,
        draw.post_volumes,
        eye.is_finite().then_some(eye),
        draw.camera_post,
    )
}

/// [`for_view`] for a single viewport: a camera's own Post-processing
/// applies only where the view draws the game, so the Scene view never
/// takes it, whichever camera is active.
pub(crate) fn for_single_view(
    draw: DrawScene<'_>,
    navigation: &crate::NavigationOptions,
    view: Mat4,
) -> Option<rot_scene::PostProcess> {
    for_view(
        &DrawScene {
            camera_post: draw.camera_post.filter(|_| navigation.player_view),
            ..draw
        },
        view,
    )
}

/// The Screen Color Shader a view with this view matrix draws: none for a
/// camera whose Post-processing is Off, the camera's own, the
/// highest-Priority volume's around its camera, or else the scene's
/// (`rot_scene::camera_post::view_screen_color`). A camera's or volume's
/// shader that is not ready yet draws none.
pub(crate) fn screen_color(
    draw: &DrawScene<'_>,
    navigation: &crate::NavigationOptions,
    view: Mat4,
) -> Option<crate::PreparedScreenColor> {
    use rot_scene::camera_post::ViewScreenColor;
    if draw.post_volumes.is_empty() && draw.camera_post.is_none() {
        return navigation.screen_color.clone();
    }
    let eye = view.inverse().w_axis.truncate().as_dvec3();
    match rot_scene::camera_post::view_screen_color(
        draw.post_volumes,
        eye.is_finite().then_some(eye),
        draw.camera_post,
    ) {
        ViewScreenColor::Scene => navigation.screen_color.clone(),
        ViewScreenColor::Off => None,
        ViewScreenColor::Source(source) => navigation.screen_colors.get(source).cloned(),
    }
}

/// [`screen_color`] for a single viewport, which takes a camera's own
/// choice only where it draws the game, as [`for_single_view`] does.
pub(crate) fn single_view_screen_color(
    draw: DrawScene<'_>,
    navigation: &crate::NavigationOptions,
    view: Mat4,
) -> Option<crate::PreparedScreenColor> {
    screen_color(
        &DrawScene {
            camera_post: draw.camera_post.filter(|_| navigation.player_view),
            ..draw
        },
        navigation,
        view,
    )
}

#[cfg(test)]
mod tests {
    use crate::*;
    use rot_scene::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        OrthographicClip, TransformLens, TransformOrthographic,
    };
    use rot_scene::{ComponentDrawPlan, OpaqueMaterial, Session};

    fn node(id: &str, translation: [f32; 3], scale: [f32; 3], kind: Component) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation,
                scale,
                ..Default::default()
            },
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: vec![ComponentInstance {
                id: format!("{id}-component"),
                enabled: true,
                kind,
            }],
        }
    }

    /// A red panel filling an orthographic Game camera at x 0, and, when
    /// given, a Saturation 0 volume at `volume_x` around the camera's height.
    fn scene(volume_x: Option<f32>) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("volume")).unwrap()).unwrap();
        scene.display = rot_scene::DisplayProfile::SurfaceHdr { exposure_stops: 0. };
        scene.objects.push(node(
            "camera",
            [0., 0., 5.],
            [1.; 3],
            Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(
                    TransformOrthographic::new(
                        2.,
                        None,
                        OrthographicClip {
                            near: 0.1,
                            far: 100.,
                        },
                    ),
                )),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        ));
        scene.materials.insert(
            "red".into(),
            OpaqueMaterial {
                response: rot_scene::MaterialResponse::Unlit,
                tint: [0.9, 0.1, 0.05],
                ..Default::default()
            },
        );
        scene.objects.push(node(
            "panel",
            [0., 0., 0.],
            [8., 8., 0.2],
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                material: Some("red".into()),
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                tint: [1.; 4],
                cast_shadows: Default::default(),
                is_static: false,
            },
        ));
        if let Some(x) = volume_x {
            scene.objects.push(node(
                "grey",
                [x, 0., 5.],
                [1.; 3],
                Component::PostProcessVolume(crate::camera_texture::tests::saturation_volume(
                    1., 0.,
                )),
            ));
        }
        scene
    }

    #[test]
    #[ignore = "requires a Vulkan adapter for viewport readback"]
    fn post_process_volume_gpu_probe() {
        let harness = crate::particle_probe::Harness::new([96, 64], 1);
        let draw = |scene: &ComponentScene| {
            let frame =
                ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
            for _ in 0..8 {
                let mut receipt = FrameReceipt::default();
                let pixels = harness.composite(true, |ui| {
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        let mut navigation = NavigationOptions {
                            view_key: ViewKey::Game,
                            player_view: true,
                            show_controls: false,
                            ..Default::default()
                        };
                        let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                        receipt = render_game_draw_frame(
                            ui,
                            &frame,
                            &[],
                            &BTreeMap::new(),
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        )
                        .receipt;
                    });
                });
                if receipt.is_fresh_painted() {
                    return pixels;
                }
            }
            panic!("the Game view never painted");
        };
        let centre = |pixels: &[u8]| {
            let i = 4 * (32 * 96 + 48);
            [pixels[i], pixels[i + 1], pixels[i + 2]].map(i32::from)
        };
        let plain = draw(&scene(None));
        let outside = draw(&scene(Some(40.)));
        let inside = draw(&scene(Some(0.)));
        let [r, g, b] = centre(&plain);
        eprintln!(
            "GPU probe: post process volume: plain {:?}, outside {:?}, inside {:?}",
            centre(&plain),
            centre(&outside),
            centre(&inside)
        );
        assert!(r > g + 60 && r > b + 60, "the scene draws red: {r} {g} {b}");
        assert!(
            plain == outside,
            "outside the volume the image is unchanged"
        );
        let [r, g, b] = centre(&inside);
        assert!(
            (r - g).abs() <= 3 && (g - b).abs() <= 3 && r > 10,
            "inside a Saturation 0 volume the panel is grey: {r} {g} {b}"
        );
    }
}

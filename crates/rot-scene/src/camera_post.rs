//! A Camera's Post-processing choice: the scene's look, none, or the
//! scene's look with chosen values of its own.
use crate::post_volume::{blend, resolve, screen_color_at, PostOverrides, VolumeFrame};
use crate::{PostProcess, SceneError};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Saved as `"off"` or `{"own": {"grading": {"saturation": 0}}}`; Scene
/// is the default and is not written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraPostProcessing {
    /// The scene's settings, a script's `host.post` values and volumes.
    #[default]
    Scene,
    /// Default values; anti-aliasing stays the scene's.
    Off,
    /// The scene's look with these values set at full weight, after
    /// volumes. Shaped like a Post Process Volume's overrides.
    Own(PostOverrides),
}

impl CameraPostProcessing {
    pub fn is_scene(&self) -> bool {
        matches!(self, Self::Scene)
    }

    /// Own values follow a volume's rules and ranges, with its messages.
    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        match self {
            Self::Own(overrides) => overrides
                .check()
                .map_err(|error| SceneError::Invalid(format!("Camera {component_id} {error}"))),
            Self::Scene | Self::Off => Ok(()),
        }
    }
}

/// One camera whose choice is not Scene, for a view to look up by ID.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraLook {
    pub camera: String,
    pub post: CameraPostProcessing,
}

/// Every Camera whose choice is not Scene, sorted by component ID; none in
/// a scene where every camera follows the scene.
pub fn camera_looks(scene: &crate::component_scene::ComponentScene) -> Option<Arc<[CameraLook]>> {
    let mut looks: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            crate::component_scene::Component::Camera {
                post_processing, ..
            } if !post_processing.is_scene() => Some(CameraLook {
                camera: component.id.clone(),
                post: post_processing.clone(),
            }),
            _ => None,
        })
        .collect();
    looks.sort_by(|a, b| a.camera.cmp(&b.camera));
    (!looks.is_empty()).then(|| looks.into())
}

/// The camera's choice in a sorted list from [`camera_looks`]; None when
/// it follows the scene.
pub fn look_of<'a>(looks: &'a [CameraLook], camera: &str) -> Option<&'a CameraPostProcessing> {
    looks
        .binary_search_by(|look| look.camera.as_str().cmp(camera))
        .ok()
        .map(|index| &looks[index].post)
}

/// The post-processing one view draws: `base` (the scene's own, or what a
/// script set with `host.post`), then every volume reaching `eye`, then the
/// view's camera. Off gives default values with `base`'s anti-aliasing;
/// Own sets its values at full weight, so a volume still moves the rest.
/// None when nothing changes, so `base` passes through as it is.
pub fn resolve_view(
    base: Option<&PostProcess>,
    volumes: &[VolumeFrame],
    eye: Option<DVec3>,
    camera: Option<&CameraPostProcessing>,
) -> Option<PostProcess> {
    let default;
    let scene = match base {
        Some(post) => post,
        None => {
            default = PostProcess::default();
            &default
        }
    };
    if let Some(CameraPostProcessing::Off) = camera {
        return Some(PostProcess {
            anti_aliasing: scene.anti_aliasing,
            ..Default::default()
        });
    }
    let reached = eye.and_then(|eye| resolve(scene, volumes, eye));
    match camera {
        Some(CameraPostProcessing::Own(own)) if !own.is_empty() => {
            let mut post = reached.unwrap_or_else(|| scene.clone());
            blend(&mut post, own, 1.0);
            Some(post)
        }
        _ => reached,
    }
}

/// The Screen Color Shader one view draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewScreenColor<'a> {
    /// The scene's own, or what a running game set.
    Scene,
    /// None: the camera's Post-processing is Off.
    Off,
    /// The camera's own, or that of the volume the camera is in.
    Source(&'a Arc<str>),
}

/// Which Screen Color Shader a view draws: none for a camera whose
/// Post-processing is Off, the camera's own when it has one, then that of
/// the highest-Priority volume the camera is inside, then the scene's.
pub fn view_screen_color<'a>(
    volumes: &'a [VolumeFrame],
    eye: Option<DVec3>,
    camera: Option<&'a CameraPostProcessing>,
) -> ViewScreenColor<'a> {
    match camera {
        Some(CameraPostProcessing::Off) => return ViewScreenColor::Off,
        Some(CameraPostProcessing::Own(own)) => {
            if let Some(source) = own.screen_color() {
                return ViewScreenColor::Source(source);
            }
        }
        _ => {}
    }
    eye.and_then(|eye| screen_color_at(volumes, eye))
        .map_or(ViewScreenColor::Scene, ViewScreenColor::Source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{
        CameraView, Component, ComponentInstance, ComponentScene, ObjectNode, OrthographicClip,
        TransformLens, TransformOrthographic,
    };
    use crate::post_volume::PostProcessVolume;
    use crate::{AntiAliasing, ColorGradingSettings};
    use glam::DMat4;
    use serde_json::json;

    fn own(values: serde_json::Value) -> CameraPostProcessing {
        CameraPostProcessing::Own(serde_json::from_value(values).unwrap())
    }

    fn global(values: serde_json::Value) -> VolumeFrame {
        VolumeFrame {
            volume: PostProcessVolume {
                global: true,
                overrides: serde_json::from_value(values).unwrap(),
                ..Default::default()
            },
            world: DMat4::IDENTITY,
        }
    }

    fn graded() -> PostProcess {
        PostProcess {
            anti_aliasing: AntiAliasing::Fxaa,
            grading: ColorGradingSettings {
                saturation: 1.5,
                contrast: 1.4,
                vignette: 0.8,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn scene_resolves_exactly_as_volumes_alone() {
        let base = graded();
        let volumes = [global(json!({"grading": {"contrast": 0.7}}))];
        let eye = Some(DVec3::ZERO);
        for camera in [
            None,
            Some(&CameraPostProcessing::Scene),
            Some(&own(json!({}))),
        ] {
            assert_eq!(resolve_view(Some(&base), &[], eye, camera), None);
            assert_eq!(
                resolve_view(Some(&base), &volumes, eye, camera),
                resolve(&base, &volumes, DVec3::ZERO)
            );
            assert_eq!(resolve_view(None, &[], None, camera), None);
        }
    }

    #[test]
    fn off_gives_defaults_with_the_scenes_anti_aliasing() {
        let volumes = [global(json!({"grading": {"contrast": 0.7}}))];
        let off = Some(&CameraPostProcessing::Off);
        let post = resolve_view(Some(&graded()), &volumes, Some(DVec3::ZERO), off).unwrap();
        assert_eq!(
            post,
            PostProcess {
                anti_aliasing: AntiAliasing::Fxaa,
                ..Default::default()
            }
        );
        // Without scene settings the anti-aliasing is the default, as before.
        assert_eq!(
            resolve_view(None, &[], None, off),
            Some(PostProcess::default())
        );
    }

    #[test]
    fn a_ticked_value_beats_volumes_and_scripts_and_an_unticked_one_follows_them() {
        // `base` stands for a script's host.post values: saturation 1.5.
        let base = graded();
        let volumes = [global(
            json!({"grading": {"saturation": 0.4, "contrast": 0.7}}),
        )];
        let camera = own(json!({"grading": {"saturation": 0.0}}));
        let post = resolve_view(Some(&base), &volumes, Some(DVec3::ZERO), Some(&camera)).unwrap();
        assert_eq!(post.grading.saturation, 0.0, "ticked beats the volume");
        assert_eq!(post.grading.contrast, 0.7, "unticked follows the volume");
        assert_eq!(post.grading.vignette, 0.8, "the rest is the script's");
        assert_eq!(post.anti_aliasing, AntiAliasing::Fxaa);
        // No volume: the script's value is beaten only by a ticked one.
        let post = resolve_view(Some(&base), &[], Some(DVec3::ZERO), Some(&camera)).unwrap();
        assert_eq!(post.grading.saturation, 0.0);
        assert_eq!(post.grading.contrast, 1.4);
        // An effect turned on is at its full value, not faded in.
        let bloom = own(json!({"bloom": {"enabled": true, "intensity": 0.6}}));
        let post = resolve_view(Some(&base), &[], None, Some(&bloom)).unwrap();
        assert!(post.bloom.enabled);
        assert_eq!(post.bloom.intensity, 0.6);
    }

    fn camera(post_processing: CameraPostProcessing) -> ComponentScene {
        let mut scene = ComponentScene::from_legacy(
            &crate::Session::new(crate::Scene::empty("looks")).unwrap(),
        )
        .unwrap();
        scene.objects.push(ObjectNode {
            id: "side".into(),
            name: "Side".into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: vec![ComponentInstance {
                id: "side-camera".into(),
                enabled: true,
                kind: Component::Camera {
                    view: CameraView::Transform(TransformLens::Orthographic(
                        TransformOrthographic::new(
                            2.0,
                            None,
                            OrthographicClip {
                                near: 0.1,
                                far: 100.0,
                            },
                        ),
                    )),
                    priority: 0,
                    output: None,
                    post_processing,
                    hidden_layers: 0,
                },
            }],
        });
        scene
    }

    #[test]
    fn saved_with_its_choice_and_refused_with_the_volumes_messages() {
        let scene = camera(CameraPostProcessing::Scene);
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        assert!(!String::from_utf8_lossy(&saved).contains("post_processing"));
        for (choice, text) in [
            (CameraPostProcessing::Off, "\"post_processing\": \"off\""),
            (own(json!({"grading": {"saturation": 0.0}})), "\"own\": {"),
            (
                own(json!({"motion_blur": {"strength": 0.6, "quality": "low"}})),
                "\"motion_blur\": {",
            ),
        ] {
            let scene = camera(choice);
            scene.validate().unwrap();
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            let written = String::from_utf8(saved.clone()).unwrap();
            assert!(written.contains(text), "{written}");
            assert_eq!(ComponentScene::read_json(saved.as_slice()).unwrap(), scene);
        }
        for (values, message) in [
            (
                json!({"grading": {"saturation": 3.0}}),
                "Camera side-camera override grading.saturation must be a number from 0 to 2",
            ),
            (
                json!({"anti_aliasing": "fxaa"}),
                "Camera side-camera cannot override anti_aliasing; it is set for the whole scene.",
            ),
            (
                json!({"color_lookup": {"texture": "lut"}}),
                "cannot override color_lookup.texture",
            ),
            (
                json!({"grading": {"saturaton": 1}}),
                "grading.saturaton is not a post-processing value",
            ),
            (
                json!({"auto_exposure": {"min_stops": 3.0, "max_stops": 1.0}}),
                "min_stops must not exceed max_stops",
            ),
        ] {
            let error = camera(own(values)).validate().unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn looks_list_only_cameras_off_the_scene_sorted_by_id() {
        let mut scene = camera(CameraPostProcessing::Scene);
        assert!(camera_looks(&scene).is_none());
        let last = scene.objects.len() - 1;
        let mut second = scene.objects[last].components[0].clone();
        second.id = "a-camera".into();
        let Component::Camera {
            post_processing, ..
        } = &mut second.kind
        else {
            unreachable!()
        };
        *post_processing = CameraPostProcessing::Off;
        scene.objects[last].components.push(second);
        let looks = camera_looks(&scene).unwrap();
        assert_eq!(looks.len(), 1);
        assert_eq!(
            look_of(&looks, "a-camera"),
            Some(&CameraPostProcessing::Off)
        );
        assert_eq!(look_of(&looks, "side-camera"), None);
    }
}

#[cfg(test)]
mod screen_color_tests {
    use super::*;
    use crate::post_volume::PostProcessVolume;
    use glam::DMat4;
    use serde_json::json;

    const FOG: &str =
        "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb * 0.5; }";
    const EDGE: &str =
        "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb.bgr; }";

    fn volume(source: &str, priority: i32, x: f64, global: bool) -> VolumeFrame {
        let mut volume = PostProcessVolume {
            size: [4.0; 3],
            priority,
            global,
            ..Default::default()
        };
        volume.overrides.set_screen_color(Some(source.into()));
        VolumeFrame {
            volume,
            world: DMat4::from_translation(DVec3::new(x, 0.0, 0.0)),
        }
    }

    fn source(view: ViewScreenColor<'_>) -> Option<&str> {
        match view {
            ViewScreenColor::Source(source) => Some(source),
            _ => None,
        }
    }

    #[test]
    fn the_highest_priority_volume_the_camera_is_in_wins_and_outside_the_scene_does() {
        // Two boxes overlapping between x 1 and 2; FOG has the higher priority.
        let volumes = [volume(EDGE, 0, 0.0, false), volume(FOG, 3, 3.0, false)];
        let at = |x: f64| view_screen_color(&volumes, Some(DVec3::new(x, 0.0, 0.0)), None);
        assert_eq!(source(at(1.5)), Some(FOG), "inside both, the higher wins");
        let reversed = [volumes[1].clone(), volumes[0].clone()];
        assert_eq!(
            source(view_screen_color(
                &reversed,
                Some(DVec3::new(1.5, 0.0, 0.0)),
                None
            )),
            Some(FOG),
            "whatever the order"
        );
        assert_eq!(source(at(-1.5)), Some(EDGE), "inside only the lower one");
        // In the blend distance but outside the box the scene's applies.
        assert_eq!(at(-2.5), ViewScreenColor::Scene);
        assert_eq!(at(40.0), ViewScreenColor::Scene, "outside both");
        assert_eq!(
            view_screen_color(&volumes, None, None),
            ViewScreenColor::Scene
        );
        // A Global volume applies everywhere, under a local one at equal Priority.
        let global = [volume(EDGE, 3, 0.0, true), volume(FOG, 3, 3.0, false)];
        let at = |x: f64| view_screen_color(&global, Some(DVec3::new(x, 0.0, 0.0)), None);
        assert_eq!(source(at(40.0)), Some(EDGE));
        assert_eq!(source(at(3.0)), Some(FOG));
        // Weight 0 switches a volume off; one without a shader is passed over.
        let mut off = volume(FOG, 9, 0.0, false);
        off.volume.weight = 0.0;
        let mut plain = volume(FOG, 9, 0.0, false);
        plain.volume.overrides.set_screen_color(None);
        let lower = volume(EDGE, 0, 0.0, false);
        assert_eq!(
            source(view_screen_color(
                &[off, plain, lower],
                Some(DVec3::ZERO),
                None
            )),
            Some(EDGE)
        );
    }

    #[test]
    fn a_cameras_own_shader_beats_volumes_and_off_draws_none() {
        let volumes = [volume(FOG, 0, 0.0, true)];
        let eye = Some(DVec3::ZERO);
        let mut own = PostOverrides::default();
        own.set_screen_color(Some(EDGE.into()));
        let camera = CameraPostProcessing::Own(own);
        assert_eq!(
            source(view_screen_color(&volumes, eye, Some(&camera))),
            Some(EDGE)
        );
        assert_eq!(
            view_screen_color(&volumes, eye, Some(&CameraPostProcessing::Off)),
            ViewScreenColor::Off
        );
        // Own values without a shader follow the volume, as unticked values do.
        let values = CameraPostProcessing::Own(PostOverrides::default());
        assert_eq!(
            source(view_screen_color(&volumes, eye, Some(&values))),
            Some(FOG)
        );
        assert_eq!(
            view_screen_color(&[], eye, Some(&values)),
            ViewScreenColor::Scene
        );
        // A shader alone changes no value.
        let mut only = PostOverrides::default();
        only.set_screen_color(Some(FOG.into()));
        assert!(only.is_empty());
        assert_eq!(
            resolve_view(None, &[], eye, Some(&CameraPostProcessing::Own(only))),
            None
        );
    }

    #[test]
    fn the_shader_saves_by_name_and_is_left_out_when_unset() {
        let mut overrides: PostOverrides =
            serde_json::from_value(json!({"grading": {"saturation": 0.2}})).unwrap();
        assert_eq!(overrides.screen_color(), None);
        assert!(!serde_json::to_string(&overrides)
            .unwrap()
            .contains("screen_color"));
        overrides.set_screen_color(Some(FOG.into()));
        let saved = serde_json::to_value(&overrides).unwrap();
        assert_eq!(saved["screen_color"], FOG);
        let read: PostOverrides = serde_json::from_value(saved).unwrap();
        assert_eq!(read, overrides);
        let cleared: PostOverrides = serde_json::from_value(json!({"screen_color": null})).unwrap();
        assert_eq!(cleared, PostOverrides::default());
        let camera = |values| CameraPostProcessing::Own(serde_json::from_value(values).unwrap());
        let error = camera(json!({"screen_color": 3}))
            .validate("c")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("screen_color must be WGSL source text or null"),
            "{error}"
        );
        let long = "x".repeat(crate::MAX_SCREEN_COLOR_BYTES + 1);
        let error = camera(json!({"screen_color": long}))
            .validate("c")
            .unwrap_err()
            .to_string();
        assert!(error.contains("screen_color exceeds 8 KiB"), "{error}");
        let mut volume = PostProcessVolume::default();
        volume.overrides.set_screen_color(Some(EDGE.into()));
        volume.validate("v").unwrap();
    }
}

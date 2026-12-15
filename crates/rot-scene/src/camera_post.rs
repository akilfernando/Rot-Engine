//! A Camera's Post-processing choice: the scene's look, none, or the
//! scene's look with chosen values of its own.
use crate::post_volume::{blend, resolve, PostOverrides, VolumeFrame};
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

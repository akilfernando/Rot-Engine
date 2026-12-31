//! Dependency restrictions for pasting objects into another live document.

use crate::strings::Text;
use rot_scene::audio_mixer::SFX_BUS;
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::{CameraView, Component, Geometry, ObjectClip};
use std::collections::HashSet;

pub(super) fn validate(clip: &ObjectClip) -> Result<(), String> {
    let ids: HashSet<_> = clip
        .objects()
        .iter()
        .map(|object| object.id.as_str())
        .collect();
    let components: HashSet<_> = clip
        .objects()
        .iter()
        .flat_map(|object| &object.components)
        .map(|component| component.id.as_str())
        .collect();
    for object in clip.objects() {
        for component in &object.components {
            if let Some(dependency) = unsupported(&component.kind, &ids, &components) {
                let summary = Text::ObjectPasteBlocked
                    .plain()
                    .replace("{name}", &object.name);
                return Err(format!("{summary} {dependency}"));
            }
        }
    }
    Ok(())
}

/// A material or imported mesh a component draws, from this project.
fn drawn(component: &Component) -> Option<String> {
    let (geometry, material, lod_levels) = component.render_geometry()?;
    if let Some(id) = material {
        return Some(
            Text::ObjectPasteClearDependency
                .plain()
                .replace("{field}", Text::ObjectPasteMaterial.plain())
                .replace("{id}", id),
        );
    }
    std::iter::once(geometry)
        .chain(lod_levels.iter().map(|level| &level.geometry))
        .find_map(|geometry| match geometry {
            Geometry::Imported { asset } => {
                Some(Text::ObjectPasteImportedMesh.plain().replace("{id}", asset))
            }
            Geometry::Cube | Geometry::Primitive { .. } => None,
        })
}

fn unsupported(
    component: &Component,
    ids: &HashSet<&str>,
    components: &HashSet<&str>,
) -> Option<String> {
    let outside = |id: &str, field: Text| {
        (!ids.contains(id)).then(|| {
            Text::ObjectPasteExternalReference
                .plain()
                .replace("{field}", field.plain())
                .replace("{id}", id)
        })
    };
    let clear = |id: &str, field: Text| {
        Text::ObjectPasteClearDependency
            .plain()
            .replace("{field}", field.plain())
            .replace("{id}", id)
    };
    let remove = |component: Text| {
        Text::ObjectPasteRemoveComponent
            .plain()
            .replace("{component}", component.plain())
    };
    match component {
        Component::AudioSource(source) => {
            if let Some(clip) = &source.clip {
                Some(clear(clip, Text::ObjectPasteAudioClip))
            } else if source.bus != SFX_BUS {
                Some(
                    Text::ObjectPasteDefaultBus
                        .plain()
                        .replace("{id}", &source.bus),
                )
            } else {
                None
            }
        }
        Component::ParticleSystem(particles) => particles
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteParticleTexture))
            .or_else(|| drawn(component)),
        Component::LineRenderer(line) => line
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteLineTexture)),
        Component::TrailRenderer(trail) => trail
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteTrailTexture)),
        Component::UiImage(image) => image
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteImageTexture)),
        Component::SpriteRenderer(sprite) => sprite
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteSpriteTexture))
            .or_else(|| {
                let rig = sprite.rig.as_ref();
                rig.map(|id| clear(id, Text::ObjectPasteSpriteRig))
            }),
        Component::ReflectionProbe(probe) => probe
            .panorama
            .as_ref()
            .map(|id| clear(id, Text::ReflectionProbePanorama)),
        Component::Tilemap(tilemap) => tilemap
            .texture
            .as_ref()
            .map(|id| clear(id, Text::ObjectPasteTilemapTexture)),
        Component::Camera { view, output, .. } => {
            match output {
                Some(CameraOutput::Texture { name, .. }) => {
                    return Some(
                        Text::ObjectPasteCameraTexture
                            .plain()
                            .replace("{id}", &name.0),
                    );
                }
                None | Some(CameraOutput::Viewport { .. }) => {}
            }
            view.followed_target()
                .and_then(|id| {
                    let label = if matches!(view, CameraView::ThirdPersonFollow(_)) {
                        Text::CameraThirdPersonFollow
                    } else {
                        Text::ObjectPasteOrbitTarget
                    };
                    outside(id, label)
                })
                .or_else(|| {
                    view.look_at_target()
                        .and_then(|id| outside(id, Text::CameraLookAt))
                })
                .or_else(|| {
                    view.follow_2d_target()
                        .and_then(|id| outside(id, Text::CameraFollowTarget))
                })
                .or_else(|| {
                    view.path_objects()
                        .find_map(|id| outside(id, Text::CameraPath))
                })
                .or_else(|| {
                    view.confine_object()
                        .and_then(|id| outside(id, Text::CameraConfineTo))
                })
        }
        Component::Animator { .. } => Some(remove(Text::ComponentAnimator)),
        Component::Script { .. } => Some(remove(Text::ComponentScript)),
        Component::MeshRenderer { .. } | Component::Foliage(_) => drawn(component),
        Component::Joint { connected_body, .. } => connected_body
            .as_deref()
            .and_then(|id| outside(id, Text::ObjectPasteJointTarget)),
        Component::Skin { joints, .. } => joints
            .iter()
            .find_map(|id| outside(id, Text::ComponentSkin)),
        Component::TwoBoneIk(ik) => [
            (&ik.target, Text::TwoBoneIkTarget),
            (&ik.pole, Text::TwoBoneIkPole),
        ]
        .into_iter()
        .chain(
            ik.stick_to_ground
                .iter()
                .map(|ground| (&ground.hips, Text::TwoBoneIkHips)),
        )
        .find_map(|(id, field)| id.as_deref().and_then(|id| outside(id, field))),
        Component::LookAt(look) => look
            .target
            .as_deref()
            .and_then(|id| outside(id, Text::LookAtTarget)),
        Component::CameraArea(area) => area
            .target
            .as_deref()
            .and_then(|id| outside(id, Text::CameraAreaTarget))
            .or_else(|| {
                area.camera
                    .as_deref()
                    .filter(|id| !components.contains(id))
                    .map(|id| clear(id, Text::CameraAreaCamera))
            }),
        Component::WorldPart(part) => part
            .from
            .as_deref()
            .and_then(|id| outside(id, Text::WorldPartFrom)),
        Component::Vehicle(vehicle) => vehicle.wheels.iter().find_map(|wheel| {
            wheel
                .object
                .as_deref()
                .and_then(|id| outside(id, Text::VehicleWheelObject))
        }),
        Component::AudioListener
        | Component::KeepAcrossScenes
        | Component::AudioReverbZone(_)
        | Component::PostProcessVolume(_)
        | Component::ForceVolume(_)
        | Component::WindZone(_)
        | Component::Breakable(_)
        | Component::AnimationPlayer(_)
        | Component::Path(_)
        | Component::PathMesh(_)
        | Component::TargetGroup(_)
        | Component::UiCanvas(_)
        | Component::UiRect(_)
        | Component::UiText(_)
        | Component::UiButton(_)
        | Component::UiSlider(_)
        | Component::UiToggle(_)
        | Component::UiInputField(_)
        | Component::NavLink(_)
        | Component::NavArea(_)
        | Component::NavObstacle(_)
        | Component::NavAgent(_)
        | Component::AiController(_)
        | Component::BehaviorTree(_)
        | Component::NetSync(_)
        | Component::Water(_)
        | Component::Decal(_)
        | Component::LensFlare(_)
        | Component::Light2d(_)
        | Component::Timeline(_)
        | Component::LightProbe(_)
        | Component::LightProbeVolume(_)
        | Component::UiLayout(_)
        | Component::UiDropdown(_)
        | Component::UiOnScreenControl(_)
        | Component::Light { .. }
        | Component::Collider { .. }
        | Component::RigidBody { .. }
        | Component::CharacterController { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ribbons_texture_stops_a_paste_into_another_project_by_name() {
        let none = HashSet::new();
        for (kind, field) in [
            ("line_renderer", Text::ObjectPasteLineTexture),
            ("trail_renderer", Text::ObjectPasteTrailTexture),
        ] {
            let read = |value| serde_json::from_value::<Component>(value).unwrap();
            let plain = read(serde_json::json!({"type": kind}));
            assert_eq!(unsupported(&plain, &none, &none), None);
            let textured = read(serde_json::json!({"type": kind, "texture": "rope"}));
            let says = unsupported(&textured, &none, &none).unwrap();
            assert!(says.contains(field.plain()), "{says}");
            assert!(says.contains("rope"), "{says}");
        }
    }
}

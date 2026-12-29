//! Identify the property for discrete Inspector edits that do not return a
//! field label directly.
use super::component_inspector::component_label;
use crate::strings::Text;
use rot_scene::component_scene::{ComponentInstance, ObjectNode};
use serde_json::Value;

pub(super) fn object(before: &ObjectNode, after: &ObjectNode) -> Option<Text> {
    if before.name != after.name {
        return Some(Text::ComponentName);
    }
    if before.enabled != after.enabled {
        return Some(Text::ComponentEnabled);
    }
    if before.layer_assignment() != after.layer_assignment() {
        return Some(Text::PhysicsLayer);
    }
    if before.transform.translation != after.transform.translation {
        return Some(Text::ComponentPosition);
    }
    if before.transform.rotation != after.transform.rotation {
        return Some(Text::ComponentRotation);
    }
    if before.transform.scale != after.transform.scale {
        return Some(Text::ComponentScale);
    }
    after.components.iter().find_map(|edited| {
        let original = before.components.iter().find(|part| part.id == edited.id)?;
        (original != edited).then(|| component(original, edited))
    })
}

fn component(before: &ComponentInstance, after: &ComponentInstance) -> Text {
    if before.enabled != after.enabled {
        return Text::ComponentEnabled;
    }
    let kind = component_label(&after.kind);
    serde_json::to_value(&before.kind)
        .ok()
        .zip(serde_json::to_value(&after.kind).ok())
        .and_then(|(before, after)| property(&before, &after, "", kind))
        .unwrap_or(kind)
}

fn property(before: &Value, after: &Value, owner: &str, kind: Text) -> Option<Text> {
    let (Some(before), Some(after)) = (before.as_object(), after.as_object()) else {
        return None;
    };
    if before.get("type") != after.get("type") {
        return label(owner, "type", kind);
    }
    for field in before.keys().chain(after.keys()) {
        let old = before.get(field).unwrap_or(&Value::Null);
        let new = after.get(field).unwrap_or(&Value::Null);
        if old != new {
            if let Some(text) =
                property(old, new, field, kind).or_else(|| label(owner, field, kind))
            {
                return Some(text);
            }
        }
    }
    None
}

fn label(owner: &str, field: &str, kind: Text) -> Option<Text> {
    Some(match (owner, field) {
        ("shadow", "enabled") | (_, "shadow") => Text::Shadows,
        ("shadow", "quality") => Text::Quality,
        ("shadow", "depth_bias_texels") => Text::ComponentShadowDepthBias,
        ("shadow", "normal_bias_texels") => Text::ComponentShadowNormalOffset,
        ("shadow", "softness") => Text::ShadowSoftness,
        (_, "cast_shadows") => Text::CastShadows,
        (_, "static") => Text::MeshStatic,
        (_, "cross_fade") => Text::MeshCrossFade,
        (_, "shapes") => Text::BlendShapes,
        ("view" | "lens", "type") | (_, "view") => Text::CameraProjection,
        (_, "aspect_ratio") => Text::CameraFixedAspect,
        (_, "snap_to_pixels") => Text::CameraSnapToPixels,
        (_, "geometry") => Text::ComponentGeometry,
        (_, "tint") => Text::ComponentTint,
        (_, "material") => Text::ComponentMaterial,
        (_, "intensity") => Text::Intensity,
        (_, "color") => Text::Color,
        (_, "range") => Text::Range,
        (_, "role") => Text::ComponentColliderRole,
        (_, "shape") | ("shape", "type") => Text::ComponentColliderShape,
        (_, "body_type") => Text::ComponentBodyType,
        (_, "lock_translation") => Text::ComponentFreezePosition,
        (_, "lock_rotation") => Text::ComponentFreezeRotation,
        (_, "ccd") => Text::ComponentContinuousCollision,
        (_, "kind") if kind == Text::ComponentJoint => Text::ComponentJointType,
        (_, "connected_body") => Text::ComponentConnectedBody,
        (_, "collide_connected") => Text::ComponentCollideConnected,
        (_, "break_force") => Text::JointBreakForce,
        (_, "break_torque") => Text::JointBreakTorque,
        (_, "limits") => Text::ComponentUseLimits,
        (_, "clip") if kind == Text::ComponentAnimator => Text::Clip,
        (_, "looping") => Text::Loop,
        (_, "movement") => Text::ScriptMovement,
        (_, "start_playback") | ("start_playback", "type") => Text::AnimatorStartPlayback,
        (_, "action_id") => Text::AnimatorButton,
        (_, "source_id") => Text::ComponentScript,
        (_, "parameters") => Text::AnimatorParameters,
        (_, "states") => Text::AnimatorStates,
        (_, "groups") if kind == Text::ComponentAnimator => Text::AnimatorGroups,
        (_, "transitions") => Text::AnimatorTransitions,
        (_, "entry_state") => Text::AnimatorEntryState,
        (_, "state_machine") => Text::AnimatorStateMachine,
        (_, "properties") => Text::ComponentProperties,
        _ => return None,
    })
}

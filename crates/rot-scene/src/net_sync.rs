//! Authored network replication data. The runtime that sends and smooths
//! poses lives in `rot-behavior`.
use crate::component_scene::{Component, ComponentInstance};
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// Sends an object's position and rotation from the game that owns it to
/// every other game in the session. Defaults follow Unity's
/// NetworkTransform where they apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetSync {
    /// Pose updates per second while the object moves.
    pub send_rate: u32,
    /// Blend between received poses instead of jumping to each one.
    pub interpolate: bool,
    /// Also send the object's Animator: its state, clocks, transition and
    /// parameters. Off unless set, and not written when off.
    #[serde(skip_serializing_if = "is_false")]
    pub sync_animator: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Default for NetSync {
    fn default() -> Self {
        Self {
            send_rate: 20,
            interpolate: true,
            sync_animator: false,
        }
    }
}

impl NetSync {
    pub const MIN_SEND_RATE: u32 = 1;
    pub const MAX_SEND_RATE: u32 = 60;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        if !(Self::MIN_SEND_RATE..=Self::MAX_SEND_RATE).contains(&self.send_rate) {
            return Err(SceneError::Invalid(format!(
                "NetSync {component_id} send rate must be {}..={} per second",
                Self::MIN_SEND_RATE,
                Self::MAX_SEND_RATE
            )));
        }
        Ok(())
    }
}

/// One Net Sync per object. Beside a Dynamic Rigid Body, the game that
/// controls the object simulates it and every other game drives it.
pub(crate) fn validate_net_sync(
    object_id: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut count = 0;
    for component in components {
        if let Component::NetSync(sync) = &component.kind {
            sync.validate(&component.id)?;
            count += 1;
        }
    }
    if count > 1 {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot have more than one NetSync component"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{ComponentScene, ObjectNode, RigidBodyType};

    fn part(id: &str, kind: Component) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        }
    }

    fn scene_with(components: Vec<ComponentInstance>) -> ComponentScene {
        let session = crate::Session::new(crate::Scene::empty("sync")).unwrap();
        let mut scene = ComponentScene::from_legacy(&session).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "runner".into(),
            name: "Runner".into(),
            enabled: true,
            parent: None,
            transform: crate::Transform::default(),
            components,
        });
        scene
    }

    fn body(body_type: RigidBodyType) -> ComponentInstance {
        part(
            "body",
            Component::RigidBody {
                body_type,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
            },
        )
    }

    #[test]
    fn net_sync_roundtrips_and_validates_its_fields_and_its_object() {
        let sync = |value: NetSync| part("sync", Component::NetSync(value));
        let good = scene_with(vec![
            sync(NetSync {
                send_rate: 60,
                interpolate: false,
                ..NetSync::default()
            }),
            body(RigidBodyType::Kinematic),
        ]);
        good.validate().unwrap();
        let mut bytes = Vec::new();
        good.write_json(&mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"type\": \"net_sync\""), "{text}");
        assert_eq!(ComponentScene::read_json(text.as_bytes()).unwrap(), good);
        // A scene file may leave every field out.
        let start = text.find("\"type\": \"net_sync\"").unwrap();
        let end = start + text[start..].find('}').unwrap();
        let bare = format!("{}\"type\": \"net_sync\"\n{}", &text[..start], &text[end..]);
        let read = ComponentScene::read_json(bare.as_bytes()).unwrap();
        assert!(read.objects.iter().any(|object| object
            .components
            .iter()
            .any(|component| component.kind == Component::NetSync(NetSync::default()))));
        assert_eq!(NetSync::default().send_rate, 20);
        assert!(NetSync::default().interpolate);
        let unknown = text.replacen("\"send_rate\"", "\"rate\"", 1);
        assert!(ComponentScene::read_json(unknown.as_bytes()).is_err());

        for rate in [0, 61, u32::MAX] {
            let bad = scene_with(vec![sync(NetSync {
                send_rate: rate,
                interpolate: true,
                ..NetSync::default()
            })]);
            assert!(bad.validate().is_err(), "{rate}");
        }
        for rate in [1, 20, 60] {
            let fine = scene_with(vec![sync(NetSync {
                send_rate: rate,
                interpolate: true,
                ..NetSync::default()
            })]);
            fine.validate().unwrap();
        }
        let two = scene_with(vec![
            sync(NetSync::default()),
            part("sync-2", Component::NetSync(NetSync::default())),
        ]);
        assert!(two.validate().is_err());
        let falling = scene_with(vec![sync(NetSync::default()), body(RigidBodyType::Dynamic)]);
        falling.validate().unwrap();
    }

    #[test]
    fn sync_animator_is_off_unless_set_and_written_only_when_on() {
        let text = |value: NetSync| {
            let mut bytes = Vec::new();
            scene_with(vec![part("sync", Component::NetSync(value))])
                .write_json(&mut bytes)
                .unwrap();
            String::from_utf8(bytes).unwrap()
        };
        assert!(!NetSync::default().sync_animator);
        assert!(!text(NetSync::default()).contains("sync_animator"));
        let on = NetSync {
            sync_animator: true,
            ..NetSync::default()
        };
        let written = text(on.clone());
        assert!(written.contains(r#""sync_animator": true"#), "{written}");
        let read = ComponentScene::read_json(written.as_bytes()).unwrap();
        assert!(read
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| component.kind == Component::NetSync(on.clone())));
    }
}

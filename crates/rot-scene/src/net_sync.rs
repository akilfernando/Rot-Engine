//! Authored network replication data. The runtime that sends and smooths
//! poses lives in `rot-behavior`.
use crate::component_scene::{Component, ComponentInstance};
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// Which games in a session are sent an object, chosen by the host for each
/// game. The host itself and the game that controls the object always have it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendTo {
    /// Every game.
    #[default]
    Everyone,
    /// Games that control an object within `near_distance` of this one.
    Near,
    /// Only the game that controls it.
    OwnerOnly,
}

impl SendTo {
    fn is_everyone(&self) -> bool {
        *self == Self::Everyone
    }
}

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
    /// The host decides where the object is, also while another game
    /// controls it: that game sends its input, runs the script's
    /// `on_predict` at once and corrects itself by the host's answers. Off
    /// unless set, and not written when off.
    #[serde(skip_serializing_if = "is_false")]
    pub host_decides: bool,
    /// Which games are sent the object. Not written for Everyone.
    #[serde(skip_serializing_if = "SendTo::is_everyone")]
    pub send_to: SendTo,
    /// With Near, how close an object a game controls must be, in world
    /// units. Written only when it is not the default.
    #[serde(skip_serializing_if = "is_default_distance")]
    pub near_distance: f32,
}

fn is_default_distance(value: &f32) -> bool {
    *value == NetSync::DEFAULT_NEAR_DISTANCE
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
            host_decides: false,
            send_to: SendTo::Everyone,
            near_distance: Self::DEFAULT_NEAR_DISTANCE,
        }
    }
}

impl NetSync {
    pub const MIN_SEND_RATE: u32 = 1;
    pub const MAX_SEND_RATE: u32 = 60;
    pub const DEFAULT_NEAR_DISTANCE: f32 = 50.0;
    pub const MIN_NEAR_DISTANCE: f32 = 1.0;
    pub const MAX_NEAR_DISTANCE: f32 = 10_000.0;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        if !(Self::MIN_SEND_RATE..=Self::MAX_SEND_RATE).contains(&self.send_rate) {
            return Err(SceneError::Invalid(format!(
                "NetSync {component_id} send rate must be {}..={} per second",
                Self::MIN_SEND_RATE,
                Self::MAX_SEND_RATE
            )));
        }
        if !(Self::MIN_NEAR_DISTANCE..=Self::MAX_NEAR_DISTANCE).contains(&self.near_distance) {
            return Err(SceneError::Invalid(format!(
                "NetSync {component_id} near distance must be {}..={}",
                Self::MIN_NEAR_DISTANCE,
                Self::MAX_NEAR_DISTANCE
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
                wind: 0.0,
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
    fn sync_animator_and_host_decides_are_off_unless_set_and_written_only_when_on() {
        let text = |value: NetSync| {
            let mut bytes = Vec::new();
            scene_with(vec![part("sync", Component::NetSync(value))])
                .write_json(&mut bytes)
                .unwrap();
            String::from_utf8(bytes).unwrap()
        };
        assert!(!NetSync::default().sync_animator);
        assert!(!text(NetSync::default()).contains("sync_animator"));
        assert!(!text(NetSync::default()).contains("host_decides"));
        let decides = NetSync {
            host_decides: true,
            ..NetSync::default()
        };
        let written = text(decides.clone());
        assert!(written.contains("\"host_decides\": true"), "{written}");
        let read = ComponentScene::read_json(written.as_bytes()).unwrap();
        let mut components = read.objects.iter().flat_map(|object| &object.components);
        assert!(components.any(|component| component.kind == Component::NetSync(decides.clone())));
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

    #[test]
    fn send_to_is_written_only_when_it_is_not_everyone() {
        let text = |value: NetSync| {
            let mut bytes = Vec::new();
            scene_with(vec![part("sync", Component::NetSync(value))])
                .write_json(&mut bytes)
                .unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let plain = text(NetSync::default());
        assert!(!plain.contains("send_to") && !plain.contains("near_distance"));
        let near = NetSync {
            send_to: SendTo::Near,
            near_distance: 30.0,
            ..NetSync::default()
        };
        let written = text(near.clone());
        assert!(written.contains(r#""send_to": "near""#), "{written}");
        assert!(written.contains(r#""near_distance": 30.0"#), "{written}");
        let read = ComponentScene::read_json(written.as_bytes()).unwrap();
        assert!(read
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .any(|component| component.kind == Component::NetSync(near.clone())));
        let owner = text(NetSync {
            send_to: SendTo::OwnerOnly,
            ..NetSync::default()
        });
        assert!(owner.contains(r#""send_to": "owner_only""#), "{owner}");
        assert!(!owner.contains("near_distance"), "{owner}");
        for distance in [0.0, -1.0, 10_001.0, f32::NAN, f32::INFINITY] {
            let bad = scene_with(vec![part(
                "sync",
                Component::NetSync(NetSync {
                    near_distance: distance,
                    ..near.clone()
                }),
            )]);
            assert!(bad.validate().is_err(), "{distance}");
        }
    }
}

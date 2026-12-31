//! The one walk over the object and component IDs a component names.
//! Duplicate, Paste and Change Prefab share it. The match has no `_` arm, so
//! a new component says here whether it names another object.
use super::{Component, ComponentInstance};
use crate::camera_output::CameraOutput;
use crate::{BindingTarget, SceneError};
use serde_json::Value;

/// One ID a component names, to read or rewrite.
pub(super) enum Named<'a> {
    Object(&'a mut String),
    Component(&'a mut String),
}

/// Call `each` with every object and component ID `kind` names.
pub(super) fn visit(kind: &mut Component, each: &mut dyn FnMut(Named)) {
    fn objects<'a>(ids: impl IntoIterator<Item = &'a mut String>, each: &mut dyn FnMut(Named<'_>)) {
        for id in ids {
            each(Named::Object(id));
        }
    }
    match kind {
        Component::Camera { view, output, .. } => {
            objects(view.followed_target_mut(), each);
            objects(view.look_at_target_mut(), each);
            objects(view.follow_2d_target_mut(), each);
            objects(view.path_objects_mut(), each);
            objects(view.confine_object_mut(), each);
            if let Some(CameraOutput::Texture {
                excluded_objects, ..
            }) = output
            {
                objects(excluded_objects, each);
            }
        }
        Component::Script { binding, .. } => {
            if let BindingTarget::Object(id) | BindingTarget::Group(id) = &mut binding.target {
                each(Named::Object(id));
            }
            for value in binding.properties.values_mut() {
                objects(value.object_ids_mut(), each);
            }
        }
        Component::Animator {
            binding,
            root_motion,
            ..
        } => {
            objects(binding.targets.values_mut(), each);
            objects(
                root_motion.as_mut().and_then(|root| root.target.as_mut()),
                each,
            );
        }
        Component::Skin { joints, .. } => objects(joints, each),
        Component::Joint { connected_body, .. } => objects(connected_body, each),
        Component::TwoBoneIk(ik) => {
            objects(&mut ik.target, each);
            objects(&mut ik.pole, each);
            objects(
                ik.stick_to_ground
                    .iter_mut()
                    .flat_map(|ground| ground.hips.iter_mut()),
                each,
            );
        }
        Component::LookAt(look) => objects(&mut look.target, each),
        Component::TargetGroup(group) => objects(
            group.members.iter_mut().map(|member| &mut member.object),
            each,
        ),
        Component::WorldPart(part) => objects(&mut part.from, each),
        Component::UiRect(rect) => {
            objects(rect.follow.as_mut().map(|follow| &mut follow.object), each)
        }
        Component::CameraArea(area) => {
            objects(&mut area.target, each);
            if let Some(camera) = &mut area.camera {
                each(Named::Component(camera));
            }
        }
        Component::Vehicle(vehicle) => objects(crate::vehicle::wheel_objects_mut(vehicle), each),
        Component::ParticleSystem(system) => objects(
            system.sub_emitters.iter_mut().map(|sub| &mut sub.target),
            each,
        ),
        Component::Timeline(timeline) => {
            objects(timeline.object_ids_mut(), each);
            for id in timeline.component_ids_mut() {
                each(Named::Component(id));
            }
        }
        Component::AudioSource(_)
        | Component::AudioListener
        | Component::KeepAcrossScenes
        | Component::SpriteRenderer(_)
        | Component::Tilemap(_)
        | Component::Water(_)
        | Component::Decal(_)
        | Component::LensFlare(_)
        | Component::Light2d(_)
        | Component::LineRenderer(_)
        | Component::TrailRenderer(_)
        | Component::ReflectionProbe(_)
        | Component::LightProbe(_)
        | Component::LightProbeVolume(_)
        | Component::UiCanvas(_)
        | Component::UiText(_)
        | Component::UiImage(_)
        | Component::UiButton(_)
        | Component::UiSlider(_)
        | Component::UiInputField(_)
        | Component::UiToggle(_)
        | Component::UiLayout(_)
        | Component::UiDropdown(_)
        | Component::UiOnScreenControl(_)
        | Component::NavAgent(_)
        | Component::NavLink(_)
        | Component::NavArea(_)
        | Component::NavObstacle(_)
        | Component::AiController(_)
        | Component::BehaviorTree(_)
        | Component::NetSync(_)
        | Component::Foliage(_)
        | Component::AudioReverbZone(_)
        | Component::PostProcessVolume(_)
        | Component::ForceVolume(_)
        | Component::WindZone(_)
        | Component::Breakable(_)
        | Component::AnimationPlayer(_)
        | Component::Path(_)
        | Component::PathMesh(_)
        | Component::MeshRenderer { .. }
        | Component::Light { .. }
        | Component::Collider { .. }
        | Component::RigidBody { .. }
        | Component::CharacterController { .. } => {}
    }
}

/// Large components that name nothing, so a scan need not copy them.
fn names_nothing(kind: &Component) -> bool {
    matches!(
        kind,
        Component::Tilemap(_)
            | Component::Foliage(_)
            | Component::MeshRenderer { .. }
            | Component::Path(_)
            | Component::PathMesh(_)
            | Component::Collider { .. }
            | Component::Light { .. }
    )
}

/// One field that named something gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cleared {
    /// The field's name in the file, or a Script property's name. Empty for
    /// a Timeline's tracks and entries.
    pub field: String,
    /// Where the field is in the component, as an override names it.
    pub path: String,
    /// The object it names now, when it cannot be empty.
    pub fallback: Option<String>,
}

/// The IDs that are going away, and the object a field that must name
/// something is pointed at instead.
pub(super) struct Gone<'a> {
    pub object: &'a dyn Fn(&str) -> bool,
    pub component: &'a dyn Fn(&str) -> bool,
    pub fallback: &'a dyn Fn(&str) -> String,
}

impl Gone<'_> {
    /// The gone IDs `component` names, each once.
    pub fn named_by(&self, component: &ComponentInstance) -> Vec<String> {
        let mut found = Vec::new();
        if names_nothing(&component.kind) {
            return found;
        }
        visit(&mut component.kind.clone(), &mut |named| {
            let (id, gone) = match named {
                Named::Object(id) => (&*id, (self.object)(id)),
                Named::Component(id) => (&*id, (self.component)(id)),
            };
            if gone && !found.contains(id) {
                found.push(id.clone());
            }
        });
        found
    }

    /// Clear every field of `component` that names something gone.
    pub fn clear_component(
        &self,
        component: &mut ComponentInstance,
    ) -> Result<Vec<Cleared>, SceneError> {
        if names_nothing(&component.kind) {
            return Ok(Vec::new());
        }
        let mut marked = component.clone();
        let mut gone: Vec<String> = Vec::new();
        visit(&mut marked.kind, &mut |named| {
            let id = match named {
                Named::Object(id) if (self.object)(id) => id,
                Named::Component(id) if (self.component)(id) => id,
                _ => return,
            };
            // A control character never starts an ID, so the mark is found
            // again in the file's form of the component.
            let mark = format!("\u{1}{}", gone.len());
            gone.push(std::mem::replace(id, mark));
        });
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        if let Component::Timeline(timeline) = &mut component.kind {
            timeline.drop_references(self.object, self.component);
            return Ok(vec![Cleared {
                field: String::new(),
                path: String::new(),
                fallback: None,
            }]);
        }
        let keep_length = matches!(component.kind, Component::Skin { .. });
        let mut value = serde_json::to_value(&marked).map_err(SceneError::Format)?;
        let mut out: Vec<Cleared> = Vec::new();
        for (index, id) in gone.iter().enumerate() {
            let mark = format!("\u{1}{index}");
            let mut path = Vec::new();
            // An earlier entry may have taken this one with it.
            if !find(&value, &mark, &mut path) {
                continue;
            }
            let empty = (!keep_length).then(|| emptied(&value, &path)).flatten();
            let fallback = empty.is_none().then(|| (self.fallback)(id));
            if let Some(next) = empty {
                value = next;
            } else if let Some(slot) = at(&mut value, &path) {
                *slot = Value::String((self.fallback)(id));
            }
            let cleared = Cleared {
                field: field_name(&path),
                path: keys(&path).join("."),
                fallback,
            };
            if !out.contains(&cleared) {
                out.push(cleared);
            }
        }
        *component = serde_json::from_value(value).map_err(SceneError::Format)?;
        Ok(out)
    }
}

#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(usize),
}

fn find(value: &Value, mark: &str, path: &mut Vec<Step>) -> bool {
    let mut inside = |step: Step, value: &Value| {
        path.push(step);
        let found = find(value, mark, path);
        if !found {
            path.pop();
        }
        found
    };
    match value {
        Value::String(text) => text == mark,
        Value::Array(items) => items
            .iter()
            .enumerate()
            .any(|(index, item)| inside(Step::Index(index), item)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, item)| inside(Step::Key(key.clone()), item)),
        _ => false,
    }
}

fn at<'a>(value: &'a mut Value, path: &[Step]) -> Option<&'a mut Value> {
    path.iter().try_fold(value, |value, step| match step {
        Step::Key(key) => value.get_mut(key),
        Step::Index(index) => value.get_mut(index),
    })
}

/// `value` with the entry at `path` empty: set to none, or taken out of its
/// list, or else the same for the setting it belongs to. `None` when the
/// component cannot do without it.
fn emptied(value: &Value, path: &[Step]) -> Option<Value> {
    for depth in [path.len(), path.len().saturating_sub(1)] {
        if depth == 0 {
            break;
        }
        let (last, parents) = path[..depth].split_last()?;
        let mut none = value.clone();
        *at(&mut none, &path[..depth])? = Value::Null;
        if serde_json::from_value::<ComponentInstance>(none.clone()).is_ok() {
            return Some(none);
        }
        let mut without = value.clone();
        match (at(&mut without, parents)?, last) {
            (Value::Array(items), Step::Index(index)) => {
                items.remove(*index);
            }
            (Value::Object(fields), Step::Key(key)) => {
                fields.remove(key);
            }
            _ => return None,
        }
        if serde_json::from_value::<ComponentInstance>(without.clone()).is_ok() {
            return Some(without);
        }
    }
    None
}

fn keys(path: &[Step]) -> Vec<&str> {
    path.iter()
        .filter_map(|step| match step {
            Step::Key(key) => Some(key.as_str()),
            Step::Index(_) => None,
        })
        .collect()
}

/// What a creator sees the field called: `connected_body`, `members`, or the
/// name of a Script's property.
fn field_name(path: &[Step]) -> String {
    match keys(path).as_slice() {
        ["binding", "properties", name, ..] => (*name).to_owned(),
        ["view", "target"] => "target".to_owned(),
        // `members[0].object` is one of the members, and `look_at.target`
        // is the camera's Look At.
        [.., setting, "object" | "target" | "target_id"] => (*setting).to_owned(),
        [.., last] => (*last).to_owned(),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn component(value: Value) -> ComponentInstance {
        let mut value = value;
        value["id"] = json!("part");
        value["enabled"] = json!(true);
        serde_json::from_value(value).unwrap()
    }

    fn clear(value: Value) -> (Vec<(String, bool)>, Value) {
        let mut component = component(value);
        let gone = Gone {
            object: &|id| id == "gone",
            component: &|id| id == "gone-part",
            fallback: &|_| "root".to_owned(),
        };
        let cleared = gone.clear_component(&mut component).unwrap();
        let cleared = cleared
            .into_iter()
            .map(|item| (item.field, item.fallback.is_some()))
            .collect();
        (cleared, serde_json::to_value(component).unwrap())
    }

    fn field(name: &str) -> Vec<(String, bool)> {
        vec![(name.into(), false)]
    }

    #[test]
    fn a_field_naming_something_gone_is_emptied_in_the_smallest_way() {
        let (cleared, value) = clear(json!({"type":"joint","connected_body":"gone"}));
        assert_eq!(cleared, field("connected_body"));
        assert_eq!(value.get("connected_body"), None);

        // One member of a list goes; the others stay in order.
        let (cleared, value) = clear(json!({"type":"target_group","members":[
            {"object":"a"}, {"object":"gone"}, {"object":"b"}]}));
        assert_eq!(cleared, field("members"));
        let members: Vec<_> = value["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|member| member["object"].as_str().unwrap())
            .collect();
        assert_eq!(members, ["a", "b"]);

        let (cleared, value) = clear(json!({"type":"world_part","from":"gone"}));
        assert_eq!(cleared, field("from"));
        assert_eq!(value.get("from"), None);

        let (cleared, value) = clear(json!({"type":"script","source_kind":"asset","binding":{
            "object_id":"door","source_id":"door","enabled":true,
            "properties":{
                "stops":{"type":"object_list","value":["a","gone"]},
                "one":{"type":"object_ref","value":"gone"},
                "speed":{"type":"number","value":2.0}}}}));
        assert_eq!(cleared, [field("one"), field("stops")].concat());
        let properties = &value["binding"]["properties"];
        assert_eq!(properties["stops"]["value"], json!(["a", null]));
        assert_eq!(properties["one"]["value"], json!(null));
        assert_eq!(properties["speed"]["value"], json!(2.0));

        // A component by its own ID, beside a target that stays.
        let (cleared, value) =
            clear(json!({"type":"camera_area","camera":"gone-part","target":"a"}));
        assert_eq!(cleared, field("camera"));
        assert_eq!(value["target"], "a");
    }

    #[test]
    fn a_field_that_must_name_an_object_takes_the_fallback() {
        let view = crate::component_scene::ThirdPersonFollowView::new("gone".into());
        let mut view = serde_json::to_value(view).unwrap();
        view["type"] = json!("third_person_follow");
        let (cleared, value) = clear(json!({"type":"camera","view":view}));
        assert_eq!(cleared.len(), 1);
        assert!(cleared[0].1);
        assert_eq!(value["view"]["target"], "root");
    }

    #[test]
    fn a_component_that_names_nothing_gone_is_left_alone() {
        let joint = json!({"type":"joint","connected_body":"a"});
        assert!(clear(joint).0.is_empty());
        let light = json!({"type":"light","color":[1.0,1.0,1.0],"intensity":1.0,
            "kind":{"type":"point","range":3.0}});
        assert!(clear(light).0.is_empty());
    }
}

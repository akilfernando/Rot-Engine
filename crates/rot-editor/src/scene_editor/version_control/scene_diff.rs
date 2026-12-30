//! The difference between two saved scenes or prefabs in words: which
//! object, which of its components, which field, before and after.
//!
//! It works on the JSON itself, so a scene of another format version, or one
//! the editor cannot open, still has words. Objects and components are
//! matched by their IDs.
use super::super::component_inspector::component_label;
use super::super::component_workspace::field_name;
use crate::strings::Text;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// The most changes listed.
const MAX_CHANGES: usize = 2000;
/// The most characters of a value shown.
const MAX_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Added,
    Removed,
    /// The field, its value before and its value now.
    Field(String, String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SceneChange {
    /// The object's name; empty for the scene's own settings.
    pub object: String,
    /// The component; empty for the object itself.
    pub component: String,
    pub what: What,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SceneDiff {
    pub changes: Vec<SceneChange>,
    /// Changes past the most that are listed.
    pub left_out: usize,
}

impl SceneDiff {
    fn push(&mut self, object: &str, component: &str, what: What) {
        if self.changes.len() >= MAX_CHANGES {
            self.left_out += 1;
            return;
        }
        self.changes.push(SceneChange {
            object: object.to_owned(),
            component: component.to_owned(),
            what,
        });
    }
}

type Fields = Map<String, Value>;

/// The scene inside a saved scene or prefab; `None` for any other file.
pub(super) fn scene(bytes: &[u8]) -> Option<Fields> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return None;
    }
    let Ok(Value::Object(mut file)) = serde_json::from_slice(bytes) else {
        return None;
    };
    let Some(Value::Object(scene)) = file.remove("scene") else {
        return None;
    };
    scene.get("objects")?.as_array()?;
    Some(scene)
}

fn text<'a>(fields: &'a Fields, name: &str) -> &'a str {
    fields.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// The entries of a list that have an ID, in order.
fn by_id<'a>(owner: &'a Fields, list: &str) -> Vec<(&'a str, &'a Fields)> {
    owner
        .get(list)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let item = item.as_object()?;
            Some((item.get("id")?.as_str()?, item))
        })
        .collect()
}

fn object_name<'a>(id: &'a str, object: &'a Fields) -> &'a str {
    match text(object, "name") {
        "" => id,
        name => name,
    }
}

fn component_name(component: &Fields) -> String {
    serde_json::from_value::<rot_scene::component_scene::ComponentInstance>(Value::Object(
        component.clone(),
    ))
    .map_or_else(
        // A component this version of the editor does not know.
        |_| field_name(text(component, "type")),
        |known| component_label(&known.kind).plain().to_owned(),
    )
}

struct Names<'a>(HashMap<&'a str, &'a str>);

impl Names<'_> {
    fn number(number: &serde_json::Number, exact: bool) -> String {
        let short = number.as_f64().map(|value| format!("{value:.3}"));
        match short.filter(|_| !exact) {
            Some(short) if short.contains('.') => {
                let short = short.trim_end_matches('0').trim_end_matches('.');
                if short == "-0" { "0" } else { short }.to_owned()
            }
            _ => number.to_string(),
        }
    }

    fn value(&self, value: Option<&Value>, exact: bool) -> String {
        match value {
            None | Some(Value::Null) => Text::PrefabFieldDefault.plain().to_owned(),
            Some(Value::Number(number)) => Self::number(number, exact),
            // The name says more than the ID of an object.
            Some(Value::String(text)) => {
                (*self.0.get(text.as_str()).unwrap_or(&text.as_str())).replace(['\n', '\r'], " ")
            }
            Some(Value::Bool(true)) => Text::VersionControlOn.plain().to_owned(),
            Some(Value::Bool(false)) => Text::VersionControlOff.plain().to_owned(),
            Some(Value::Array(items)) => {
                if items.iter().any(nested) {
                    return Text::VersionControlItems
                        .plain()
                        .replace("{count}", &items.len().to_string());
                }
                // Enough for what is shown: some lists are very long.
                let items: Vec<_> = items
                    .iter()
                    .take(MAX_CHARS)
                    .map(|item| self.value(Some(item), exact))
                    .collect();
                items.join(", ")
            }
            Some(Value::Object(fields)) => match text(fields, "type") {
                "" => Text::VersionControlSet.plain().to_owned(),
                kind => field_name(kind),
            },
        }
    }

    /// Two values that differ, in words that differ too.
    fn pair(&self, old: Option<&Value>, new: Option<&Value>) -> (String, String) {
        // Some lists are very long: enough of it from where it differs.
        let start = match (old, new) {
            (Some(Value::Array(old)), Some(Value::Array(new))) => {
                let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
                if same < MAX_CHARS {
                    0
                } else {
                    same - 2
                }
            }
            _ => 0,
        };
        let shown = |value: Option<&Value>, exact| match value {
            Some(Value::Array(items)) if start > 0 && !items.iter().any(nested) => {
                let rest =
                    Value::Array(items.iter().skip(start).take(MAX_CHARS).cloned().collect());
                format!("…{}", self.value(Some(&rest), exact))
            }
            value => self.value(value, exact),
        };
        let mut pair = (shown(old, false), shown(new, false));
        if pair.0 == pair.1 {
            pair = (shown(old, true), shown(new, true));
        }
        if pair.0 == pair.1 {
            // Two objects of one name, or a number and a text: as the file
            // has them.
            let raw = |value: Option<&Value>| {
                value.map_or_else(
                    || Text::PrefabFieldDefault.plain().to_owned(),
                    Value::to_string,
                )
            };
            pair = (raw(old), raw(new));
        }
        cut(&pair.0, &pair.1)
    }
}

fn nested(value: &Value) -> bool {
    value.is_object() || value.is_array()
}

/// The fields of two objects of the same type.
fn of_one_type<'a>(
    old: Option<&'a Value>,
    new: Option<&'a Value>,
) -> Option<(&'a Fields, &'a Fields)> {
    let (old, new) = (old?.as_object()?, new?.as_object()?);
    (text(old, "type") == text(new, "type")).then_some((old, new))
}

/// Both texts, cut to what is shown: from the start, or from shortly before
/// the first character that differs when that is further on.
fn cut(old: &str, new: &str) -> (String, String) {
    let from = |start: usize, text: &str| {
        let mut rest = text.chars().skip(start);
        let mut part: String = rest.by_ref().take(MAX_CHARS).collect();
        if start > 0 {
            part.insert(0, '…');
        }
        if rest.next().is_some() {
            part.push('…');
        }
        part
    };
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    let same = same.count();
    let start = if same < MAX_CHARS {
        0
    } else {
        same - MAX_CHARS / 3
    };
    (from(start, old), from(start, new))
}

struct Compare<'a> {
    diff: SceneDiff,
    names: Names<'a>,
}

impl Compare<'_> {
    /// The fields of two objects, and of the objects inside them.
    fn fields(
        &mut self,
        owner: (&str, &str),
        path: &str,
        old: &Fields,
        new: &Fields,
        skip: &[&str],
    ) {
        let mut seen = HashSet::new();
        for name in old.keys().chain(new.keys()) {
            if skip.contains(&name.as_str()) || !seen.insert(name) {
                continue;
            }
            let (before, after) = (old.get(name), new.get(name));
            if before == after {
                continue;
            }
            // Position, Rotation and Scale need no "Transform" before them.
            let place = match name.as_str() {
                "translation" => Text::PrefabFieldPosition.plain().to_owned(),
                name => field_name(name),
            };
            let place = if name == "transform" && of_one_type(before, after).is_some() {
                TRANSFORM.to_owned()
            } else if path.is_empty() || path == TRANSFORM {
                place
            } else {
                format!("{path} › {place}")
            };
            self.value(owner, place, before, after);
        }
    }

    /// Two values that differ: as one change, or as those of their parts.
    fn value(
        &mut self,
        owner: (&str, &str),
        place: String,
        before: Option<&Value>,
        after: Option<&Value>,
    ) {
        if let Some((old, new)) = of_one_type(before, after) {
            return self.fields(owner, &place, old, new, &[]);
        }
        match (before, after) {
            (Some(Value::Array(old)), Some(Value::Array(new)))
                if old.len() == new.len() && old.iter().chain(new).any(nested) =>
            {
                for (index, (old, new)) in old.iter().zip(new).enumerate() {
                    if old != new {
                        let place = format!("{place} {}", index + 1);
                        self.value(owner, place, Some(old), Some(new));
                    }
                }
            }
            _ => self.field(owner, place, before, after),
        }
    }

    fn field(
        &mut self,
        (object, component): (&str, &str),
        place: String,
        old: Option<&Value>,
        new: Option<&Value>,
    ) {
        let (old, new) = self.names.pair(old, new);
        self.diff
            .push(object, component, What::Field(place, old, new));
    }

    /// Whether the entries both lists have come in another order.
    fn moved(old: &[(&str, &Fields)], new: &[(&str, &Fields)]) -> bool {
        let ids = |list: &[(&str, &Fields)]| -> HashSet<String> {
            list.iter().map(|(id, _)| (*id).to_owned()).collect()
        };
        let (in_old, in_new) = (ids(old), ids(new));
        let kept_old = old.iter().filter(|(id, _)| in_new.contains(*id));
        let kept_new = new.iter().filter(|(id, _)| in_old.contains(*id));
        !kept_old.map(|(id, _)| id).eq(kept_new.map(|(id, _)| id))
    }

    fn order(&mut self, owner: (&str, &str), field: Text) {
        self.diff.push(
            owner.0,
            owner.1,
            What::Field(
                field.plain().to_owned(),
                String::new(),
                Text::VersionControlReordered.plain().to_owned(),
            ),
        );
    }

    fn object(&mut self, name: &str, old: &Fields, new: &Fields) {
        self.fields((name, ""), "", old, new, &["id", "components"]);
        let (before, after) = (by_id(old, "components"), by_id(new, "components"));
        let earlier: HashMap<_, _> = before.iter().copied().collect();
        let present: HashSet<_> = after.iter().map(|(id, _)| *id).collect();
        for (id, component) in &before {
            if !present.contains(id) {
                self.diff
                    .push(name, &component_name(component), What::Removed);
            }
        }
        for (id, component) in &after {
            match earlier.get(id) {
                None => self
                    .diff
                    .push(name, &component_name(component), What::Added),
                Some(old) if old == component => {}
                Some(old) if text(old, "type") == text(component, "type") => {
                    let label = component_name(component);
                    self.fields((name, &label), "", old, component, &["id", "type"]);
                }
                Some(old) => {
                    self.diff.push(name, &component_name(old), What::Removed);
                    self.diff
                        .push(name, &component_name(component), What::Added);
                }
            }
        }
        if Self::moved(&before, &after) {
            self.order((name, ""), Text::VersionControlComponentOrder);
        }
    }
}

const TRANSFORM: &str = "\u{0}transform";

/// The changes from `old` to `new`, in the order of the scene, its own
/// settings last. An added or removed object names itself, not its parts.
pub(super) fn compare(old: &Fields, new: &Fields) -> SceneDiff {
    let (before, after) = (by_id(old, "objects"), by_id(new, "objects"));
    let mut names: HashMap<&str, &str> = HashMap::new();
    for (id, object) in before.iter().chain(&after) {
        names.insert(id, object_name(id, object));
    }
    let mut compare = Compare {
        diff: SceneDiff::default(),
        names: Names(names),
    };
    let earlier: HashMap<_, _> = before.iter().copied().collect();
    let present: HashSet<_> = after.iter().map(|(id, _)| *id).collect();
    for (id, object) in &before {
        if !present.contains(id) {
            compare
                .diff
                .push(object_name(id, object), "", What::Removed);
        }
    }
    for (id, object) in &after {
        let name = object_name(id, object);
        match earlier.get(id) {
            None => compare.diff.push(name, "", What::Added),
            Some(old) if old == object => {}
            Some(old) => compare.object(name, old, object),
        }
    }
    if Compare::moved(&before, &after) {
        compare.order(("", ""), Text::VersionControlObjectOrder);
    }
    // Which files the linked prefabs came from follows from the objects.
    let skip = ["objects", "prefabs", "id"];
    compare.fields(("", ""), "", old, new, &skip);
    let links = |scene: &Fields| -> HashMap<String, Value> {
        let links = scene.get("prefabs").and_then(Value::as_object);
        links
            .into_iter()
            .flatten()
            .map(|(id, link)| (id.clone(), link.clone()))
            .collect()
    };
    let (old_links, new_links) = (links(old), links(new));
    let mut changed: Vec<_> = old_links
        .keys()
        .chain(new_links.keys())
        .filter(|id| old_links.get(*id) != new_links.get(*id))
        .collect();
    changed.sort();
    changed.dedup();
    for id in changed {
        // An object that came or went says enough.
        if earlier.contains_key(id.as_str()) && present.contains(id.as_str()) {
            let name = compare.names.0.get(id.as_str()).copied().unwrap_or(id);
            let name = name.to_owned();
            compare.diff.push(
                &name,
                "",
                What::Field(
                    Text::VersionControlPrefabLink.plain().to_owned(),
                    String::new(),
                    Text::VersionControlUpdated.plain().to_owned(),
                ),
            );
        }
    }
    compare.diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn words(old: &Value, new: &Value) -> Vec<String> {
        let read = |value: &Value| {
            let file = json!({ "format": "rot-scene", "scene": value });
            scene(file.to_string().as_bytes()).expect("a scene")
        };
        compare(&read(old), &read(new))
            .changes
            .into_iter()
            .map(|change| {
                let what = match change.what {
                    What::Added => "added".to_owned(),
                    What::Removed => "removed".to_owned(),
                    What::Field(field, old, new) => format!("{field}: {old} -> {new}"),
                };
                format!("{}|{}|{what}", change.object, change.component)
            })
            .collect()
    }

    fn door() -> Value {
        json!({
            "id": "door", "name": "Gate Door", "enabled": true, "parent": null,
            "transform": { "translation": [1.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0] },
            "components": [
                { "id": "door-collider", "enabled": true, "type": "collider",
                  "role": "blocker", "offset": [0.0, 0.0, 0.0],
                  "shape": { "type": "box", "half_extents": [0.5, 1.0, 0.1] } }
            ]
        })
    }

    #[test]
    fn a_change_names_the_object_the_component_and_the_field() {
        let old = json!({ "id": "main", "objects": [door()], "background": [0.1, 0.2, 0.3] });
        let mut new = old.clone();
        let changed = &mut new["objects"][0];
        changed["transform"]["translation"][1] = json!(2.5);
        changed["components"][0]["shape"]["half_extents"][0] = json!(0.75);
        changed["components"][0]["enabled"] = json!(false);
        new["background"][2] = json!(0.30001);
        assert_eq!(
            words(&old, &new),
            [
                "Gate Door||Position: 1, 2, 0 -> 1, 2.5, 0",
                "Gate Door|Collider|Enabled: on -> off",
                "Gate Door|Collider|Shape › Half Extents: 0.5, 1, 0.1 -> 0.75, 1, 0.1",
                // Too close for three digits: all of them.
                "||Background: 0.1, 0.2, 0.3 -> 0.1, 0.2, 0.30001",
            ]
        );
        assert!(words(&old, &old).is_empty());
    }

    #[test]
    fn objects_and_components_come_go_move_and_change_kind() {
        let lamp = json!({ "id": "lamp", "name": "Lamp", "parent": "door", "components": [] });
        let wall = json!({ "id": "wall", "name": "Wall", "components": [] });
        let old = json!({ "id": "main", "objects": [door(), lamp, wall] });
        let mut lamp = lamp;
        lamp["parent"] = json!("wall");
        let mut changed = door();
        changed["components"] = json!([{ "id": "s", "enabled": true, "type": "from_later" }]);
        let new = json!({ "id": "main", "objects": [wall, changed, lamp,
            { "id": "key", "name": "Key", "components": [] }] });
        assert_eq!(
            words(&old, &new),
            [
                "Gate Door|Collider|removed",
                // Not known to this version: its name in the file.
                "Gate Door|From Later|added",
                "Lamp||Parent: Gate Door -> Wall",
                "Key||added",
                "||Object Order:  -> reordered",
            ]
        );
        assert_eq!(
            words(&new, &json!({ "id": "main", "objects": [wall] })),
            ["Gate Door||removed", "Lamp||removed", "Key||removed"]
        );
    }

    #[test]
    fn only_scenes_and_prefabs_have_words() {
        for text in [
            "",
            "return {}",
            "[1]",
            "{\"id\": \"a\"}",
            "{\"scene\": 3}",
            "{\"scene\": {\"objects\": 1}}",
            "{\"scene\": {\"objects\": []}",
        ] {
            assert_eq!(scene(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn a_long_list_of_changes_ends_with_how_many_more() {
        let scene = |x: f64| {
            let objects: Vec<_> = (0..MAX_CHANGES + 7)
                .map(|n| {
                    json!({ "id": format!("o{n}"), "transform": { "translation": [x, 0.0, 0.0] },
                    "components": [] })
                })
                .collect();
            let Value::Object(scene) = json!({ "objects": objects }) else {
                unreachable!()
            };
            scene
        };
        let diff = compare(&scene(0.0), &scene(1.0));
        assert_eq!((diff.changes.len(), diff.left_out), (MAX_CHANGES, 7));
    }

    /// Every sample scene is read, and one changed value is one line.
    #[test]
    fn a_sample_scene_has_words() {
        let sample = include_bytes!("../../../../../examples/rot-platformer/level-1.scene.json");
        let old = scene(sample).unwrap();
        assert_eq!(compare(&old, &old), SceneDiff::default());
        let mut new = old.clone();
        new["objects"][1]["components"][0]["tint"][0] = json!(0.5);
        let diff = compare(&old, &new);
        assert_eq!(diff.changes.len(), 1, "{diff:?}");
        assert_eq!(diff.changes[0].object, "Fern Ledge");
    }

    /// Whatever differs, Before and After never look the same.
    #[test]
    fn long_and_nested_values_show_the_part_that_differs() {
        let long = |end: &str| format!("{}{end}", "word ".repeat(40));
        let list = |last: i32| (0..200).chain([last]).collect::<Vec<_>>();
        let pairs = [
            (json!(long("one")), json!(long("two"))),
            (json!(list(7)), json!(list(8))),
            (json!([[1, 2], [3, 4]]), json!([[1, 2], [3, 5]])),
            (json!([[[1], [2]]]), json!([[[1], [3]]])),
            (json!([[1], "a"]), json!([["1"], "a"])),
            (json!("one\ntwo"), json!("one two")),
            (json!("1"), json!(1)),
            // Two objects of one name.
            (json!("door"), json!("door-2")),
        ];
        let mut twin = door();
        twin["id"] = json!("door-2");
        for (before, after) in pairs {
            let scene_with = |value: &Value| {
                let scene = json!({ "objects": [door(), twin.clone()], "extra": value });
                let file = json!({ "scene": scene });
                scene_of(&file)
            };
            let diff = compare(&scene_with(&before), &scene_with(&after));
            assert_eq!(diff.changes.len(), 1, "{before}");
            let What::Field(_, old, new) = &diff.changes[0].what else {
                panic!("{:?}", diff.changes)
            };
            assert_ne!(old, new);
            assert!(old.chars().count() <= MAX_CHARS + 2, "{old}");
        }
    }

    fn scene_of(file: &Value) -> Fields {
        scene(file.to_string().as_bytes()).expect("a scene")
    }
}

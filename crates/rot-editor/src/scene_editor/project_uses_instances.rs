//! For a prefab search: name the prefab's instances in each scene and
//! prefab file the scan reads, and in the open scene. A file names an
//! instance directly by a prefab link to the searched prefab, or through a
//! link to another prefab that holds it (a stall that brings a lantern).
//! A nested relationship comes from a checked source and sidecar. Bound
//! work while expanding the graph, before allocating the output rows.
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// One instance of the searched prefab in a scene or prefab file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct InstanceUse {
    /// The instance root's object ID in that file.
    pub object: String,
    pub name: String,
    /// Names of its parents, outermost first, at most four.
    pub path: Vec<String>,
    /// More parents than `path` shows.
    pub path_truncated: bool,
    /// The project path of the prefab placed in the file that brings this
    /// instance with it, when the instance is inside another prefab.
    pub inside: Option<String>,
}

/// What a prefab search needs beyond the files: the project's prefab files
/// as the editor holds them (asset ID, project path, bytes), to tell which
/// prefabs contain the searched one, and the open scene.
#[derive(Default)]
pub(crate) struct Instances {
    pub prefabs: Vec<(String, String, std::sync::Arc<[u8]>)>,
    /// The open scene serialized as JSON.
    pub open_scene: Option<Value>,
}

/// The most instances listed across all files.
const MAX_INSTANCES: usize = super::MAX_ROWS;
/// The most parents named in an instance's path.
const MAX_PATH: usize = 4;

/// A prefab link in a scene or prefab document: its root object ID, its
/// prefab asset ID and its parts (prefab object ID to document object ID).
struct Link<'a> {
    root: &'a str,
    asset: &'a str,
    parts: &'a serde_json::Map<String, Value>,
}

/// The `scene` object of a file, or the value itself (a serialized scene).
fn document(value: &Value) -> &Value {
    value.get("scene").unwrap_or(value)
}

fn links(value: &Value) -> impl Iterator<Item = Link<'_>> {
    document(value)
        .get("prefabs")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(root, link)| {
            Some(Link {
                root,
                asset: link.get("asset")?.as_str()?,
                parts: link.get("parts")?.as_object()?,
            })
        })
}

fn part_object<'a>(link: &Link<'a>, source: &str) -> Option<&'a str> {
    link.parts.get(source)?.get("object")?.as_str()
}

/// Which prefabs hold the searched one, and where inside each.
pub(super) struct Nesting<'a> {
    target: &'a str,
    /// Prefab asset ID to its project path and parsed document.
    files: HashMap<&'a str, (&'a str, Option<Value>)>,
    /// Prefab asset ID to the object IDs, in that prefab's own document,
    /// of the searched prefab's instance roots inside it.
    // The same intermediate prefab can be reached with different depth
    // remaining. A shallow result must not validate a deeper chain.
    roots: HashMap<(String, usize), Arc<[String]>>,
    remaining: usize,
    incomplete: bool,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> Nesting<'a> {
    pub(super) fn new(
        instances: &'a Instances,
        target: &'a str,
        cancelled: &'a dyn Fn() -> bool,
    ) -> Self {
        Self {
            target,
            files: instances
                .prefabs
                .iter()
                .take_while(|_| !cancelled())
                .map(|(id, source, bytes)| {
                    (
                        id.as_str(),
                        (source.as_str(), serde_json::from_slice(bytes).ok()),
                    )
                })
                .collect(),
            roots: HashMap::new(),
            remaining: MAX_INSTANCES * 64,
            incomplete: false,
            cancelled,
        }
    }

    fn step(&mut self) -> bool {
        if self.remaining == 0 || (self.cancelled)() {
            self.incomplete = true;
            return false;
        }
        self.remaining -= 1;
        true
    }

    /// Work includes each link, each mapped root and the intermediate
    /// roots held by the cache. Reusing a cached list doesn't clone it.
    fn roots_in(&mut self, asset: &str, stack: &mut Vec<String>) -> Arc<[String]> {
        if stack.iter().any(|seen| seen == asset)
            || stack.len() >= rot_scene::component_scene::MAX_PREFAB_NESTING
        {
            self.incomplete = true;
            return Arc::default();
        }
        let key = (asset.to_owned(), stack.len());
        if let Some(roots) = self.roots.get(&key) {
            return Arc::clone(roots);
        }
        let Some(value) = self
            .files
            .get_mut(asset)
            .and_then(|(_, value)| value.take())
        else {
            self.incomplete = true;
            return Arc::default();
        };
        stack.push(asset.to_owned());
        let mut found = Vec::new();
        'links: for link in links(&value) {
            if !self.step() {
                break;
            }
            if link.asset == self.target {
                if found.len() == MAX_INSTANCES {
                    self.incomplete = true;
                    break;
                }
                found.push(link.root.to_owned());
                continue;
            }
            let inner = self.roots_in(link.asset, stack);
            for source in inner.iter() {
                if !self.step() || found.len() == MAX_INSTANCES {
                    self.incomplete = true;
                    break 'links;
                }
                if let Some(object) = part_object(&link, source) {
                    found.push(object.to_owned());
                }
            }
        }
        stack.pop();
        if let Some(entry) = self.files.get_mut(asset) {
            entry.1 = Some(value);
        }
        let found = Arc::from(found);
        self.roots.insert(key, Arc::clone(&found));
        found
    }

    /// The searched prefab's instances in one scene or prefab document.
    /// `listed` counts instances across documents; past the bound the rest
    /// are left out and `truncated` is set.
    pub(super) fn instances(
        &mut self,
        value: &Value,
        listed: &mut usize,
        truncated: &mut bool,
    ) -> Vec<InstanceUse> {
        let mut roots = Vec::new();
        let available = MAX_INSTANCES.saturating_sub(*listed);
        'links: for link in links(value) {
            if !self.step() {
                break;
            }
            if link.asset == self.target {
                if roots.len() == available {
                    self.incomplete = true;
                    break;
                }
                roots.push((link.root.to_owned(), None));
                continue;
            }
            let inner = self.roots_in(link.asset, &mut Vec::new());
            let inside = self.files.get(link.asset).map(|(source, _)| *source);
            for root in inner.iter() {
                if !self.step() || roots.len() == available {
                    self.incomplete = true;
                    break 'links;
                }
                if let Some(object) = part_object(&link, root) {
                    roots.push((object.to_owned(), inside.map(str::to_owned)));
                }
            }
        }
        *truncated |= self.incomplete;
        if roots.is_empty() {
            return Vec::new();
        }
        let objects: HashMap<&str, (&str, Option<&str>)> = document(value)
            .get("objects")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|object| {
                Some((
                    object.get("id")?.as_str()?,
                    (
                        object.get("name")?.as_str()?,
                        object.get("parent").and_then(Value::as_str),
                    ),
                ))
            })
            .collect();
        let mut found = Vec::new();
        for (object, inside) in roots {
            let Some(&(name, mut parent)) = objects.get(object.as_str()) else {
                *truncated = true;
                continue;
            };
            *listed += 1;
            let mut path = Vec::new();
            while let Some(id) = parent {
                let Some(&(name, next)) = objects.get(id) else {
                    break;
                };
                if path.len() == MAX_PATH {
                    break;
                }
                path.push(name.to_owned());
                parent = next;
            }
            path.reverse();
            found.push(InstanceUse {
                object,
                name: name.to_owned(),
                path_truncated: parent.is_some_and(|id| objects.contains_key(id)),
                path,
                inside,
            });
        }
        found.sort();
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn prefab(id: &str, value: Value) -> (String, String, std::sync::Arc<[u8]>) {
        let bytes = serde_json::to_vec(&value).unwrap();
        (id.into(), format!("Assets/{id}.prefab"), bytes.into())
    }

    fn link(asset: &str, parts: Value) -> Value {
        json!({"asset": asset, "parts": parts})
    }

    #[test]
    fn project_uses_limits_nested_links_even_after_a_shallower_search() {
        let limit = rot_scene::component_scene::MAX_PREFAB_NESTING;
        let mut files = Instances::default();
        for index in 0..=limit {
            let child = if index == 0 {
                "target".to_owned()
            } else {
                format!("p{}", index - 1)
            };
            files.prefabs.push(prefab(
                &format!("p{index}"),
                json!({"prefabs":{"x":link(&child,json!({"x":{"object":"x"}}))}}),
            ));
        }
        for warm in [true, false] {
            let mut nesting = Nesting::new(&files, "target", &|| false);
            let mut chain = Vec::new();
            let at_limit = format!("p{}", limit - 1);
            if warm {
                assert_eq!(&*nesting.roots_in(&at_limit, &mut chain), ["x"]);
                assert!(!nesting.incomplete);
            }
            assert!(nesting
                .roots_in(&format!("p{limit}"), &mut chain)
                .is_empty());
            assert!(nesting.incomplete);
            assert_eq!(&*nesting.roots_in(&at_limit, &mut chain), ["x"]);
        }
    }

    #[test]
    fn project_uses_bounds_intermediate_expansion_and_observes_cancellation() {
        let links = (0..12)
            .map(|index| (format!("i{index}"), link("target", json!({}))))
            .collect::<serde_json::Map<_, _>>();
        let instances = Instances {
            prefabs: vec![prefab("nested", json!({"scene":{"prefabs":links}}))],
            open_scene: None,
        };
        let scene = json!({"prefabs":{"x":link("nested",json!({}))}});
        let mut limited = Nesting::new(&instances, "target", &|| false);
        limited.remaining = 4;
        let (mut count, mut partial) = (0, false);
        assert!(limited
            .instances(&scene, &mut count, &mut partial)
            .is_empty());
        assert!(partial);
        assert_eq!(limited.remaining, 0);
        assert!(limited.roots[&("nested".to_owned(), 0)].len() <= 3);
        let mut stopped = Nesting::new(&instances, "target", &|| true);
        let mut partial = false;
        assert!(stopped
            .instances(&scene, &mut count, &mut partial)
            .is_empty());
        assert!(stopped.roots.is_empty() && partial);
    }

    #[test]
    fn cycles_garbage_and_the_bound_end_without_a_panic() {
        // Two prefabs that hold each other, one that is not JSON, and one
        // whose link has no parts.
        let instances = Instances {
            prefabs: vec![
                prefab(
                    "a",
                    json!({"scene": {"prefabs": {"x": link("b", json!({"r": {"object": "x"}}))}}}),
                ),
                prefab(
                    "b",
                    json!({"scene": {"prefabs": {"r": link("a", json!({"x": {"object": "r"}}))}}}),
                ),
                (
                    "c".into(),
                    "Assets/c.prefab".into(),
                    b"{not json".to_vec().into(),
                ),
                prefab(
                    "d",
                    json!({"scene": {"prefabs": {"q": {"asset": "target"}}}}),
                ),
            ],
            open_scene: None,
        };
        let mut nesting = Nesting::new(&instances, "target", &|| false);
        let scene = json!({"scene": {
            "objects": [{"id": "x", "name": "X"}, {"id": "q", "name": "Q"}],
            "prefabs": {
                "x": link("a", json!({})),
                "y": link("c", json!({})),
                "q": link("d", json!({})),
                "z": "not a link",
            },
        }});
        let (mut listed, mut truncated) = (0, false);
        assert!(nesting
            .instances(&scene, &mut listed, &mut truncated)
            .is_empty());
        assert!(
            truncated,
            "unresolved prefab links must mark the report partial"
        );
        let mut truncated = false;
        let mut nesting = Nesting::new(&instances, "target", &|| false);

        // Past the bound the rest are left out and the list says so. Every
        // object names itself or its neighbour as parent, so parent chains
        // loop and stop at the path bound.
        let count = MAX_INSTANCES + 5;
        let objects: Vec<_> = (0..count)
            .map(|index| {
                json!({"id": format!("o{index}"), "name": "Lantern",
                    "parent": format!("o{}", (index + 1) % 2)})
            })
            .collect();
        let prefabs: serde_json::Map<String, Value> = (0..count)
            .map(|index| (format!("o{index}"), link("target", json!({}))))
            .collect();
        let scene = json!({"objects": objects, "prefabs": prefabs});
        let found = nesting.instances(&scene, &mut listed, &mut truncated);
        assert_eq!(found.len(), MAX_INSTANCES);
        assert!(truncated);
        assert!(found.iter().all(|instance| instance.path.len() <= MAX_PATH));
    }
}

//! Where a creator is in a tutorial, for each project folder, in the
//! editor's own preferences. Never in the project, so it does not travel
//! with it or show up as a change to commit.
use super::{settings_fit, Workspace, MAX_SETTINGS_BYTES, MAX_WORKSPACE_BYTES};
use serde_json::{json, Map, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Projects whose place is remembered. The oldest one is forgotten first,
/// which starts the tutorial again there.
const MAX_PROJECTS: usize = 64;
/// Objects one tutorial keeps.
const MAX_FOUND: usize = 16;
/// Longest ID or name, as for an object's ID in a scene.
const MAX_ID: usize = 128;
/// Longer than any file system's names, in bytes.
const MAX_SCENE: usize = 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TutorialPlace {
    pub tutorial: String,
    /// The step to do next, or `None` at the end.
    pub step: Option<String>,
    /// The file name of the scene it was started in, whose objects `found`
    /// names. A place saved before this was kept has none.
    pub scene: Option<String>,
    /// IDs of the objects found so far, by the name the tutorial gives them.
    pub found: BTreeMap<String, String>,
}

/// None without a place, so older editors read a file that has none.
pub(super) fn json(places: &[(PathBuf, TutorialPlace)]) -> Option<Value> {
    (!places.is_empty()).then(|| {
        places
            .iter()
            .map(|(project, place)| {
                let mut entry = json!({"project": project, "tutorial": place.tutorial,
                    "step": place.step, "found": place.found});
                if let Some(scene) = &place.scene {
                    entry["scene"] = json!(scene);
                }
                entry
            })
            .collect()
    })
}

/// The file for these preferences. The places take what room the rest leaves:
/// the oldest are left out first, so they never keep the rest from being
/// saved. The open editor still knows them.
pub(super) fn fitted(mut preferences: Value) -> Result<Vec<u8>, String> {
    loop {
        let bytes = serde_json::to_vec_pretty(&preferences).map_err(|e| e.to_string())?;
        let fits = bytes.len() <= MAX_SETTINGS_BYTES
            || bytes.len() <= MAX_WORKSPACE_BYTES && {
                let mut settings = preferences.clone();
                if let Some(all) = settings.as_object_mut() {
                    all.remove("projects");
                }
                settings_fit(&settings)?
            };
        let places = preferences.get_mut("tutorials");
        let places = places.and_then(Value::as_array_mut).filter(|_| !fits);
        let Some(places) = places else {
            return Ok(bytes);
        };
        places.pop();
        if places.is_empty() {
            if let Some(all) = preferences.as_object_mut() {
                all.remove("tutorials");
            }
        }
    }
}

/// `[{"project": PATH, "tutorial": ID, "step": ID, "scene": FILE, "found":
/// {NAME: ID}}]`, each folder once. An entry may have no scene.
pub(super) fn parse(value: &Value) -> Result<Vec<(PathBuf, TutorialPlace)>, String> {
    let entries = value.as_array().filter(|all| all.len() <= MAX_PROJECTS);
    entries
        .and_then(|entries| {
            let mut places: Vec<(PathBuf, TutorialPlace)> = Vec::with_capacity(entries.len());
            for entry in entries {
                let (project, place) = entry.as_object().and_then(parse_one)?;
                if places.iter().any(|(old, _)| *old == project) {
                    return None;
                }
                places.push((project, place));
            }
            Some(places)
        })
        .ok_or_else(|| "Invalid tutorials preference.".into())
}

fn parse_one(entry: &Map<String, Value>) -> Option<(PathBuf, TutorialPlace)> {
    let id = |value: &Value| {
        let id = value.as_str()?;
        (!id.is_empty() && id.len() <= MAX_ID).then(|| id.to_owned())
    };
    let project = entry.get("project")?.as_str().map(Path::new)?;
    let scene = match entry.get("scene") {
        None => None,
        Some(scene) => Some(scene.as_str().filter(|scene| is_file_name(scene))?),
    };
    if !keepable(project) || entry.len() != 4 + usize::from(scene.is_some()) {
        return None;
    }
    let found = entry.get("found")?.as_object()?;
    if found.len() > MAX_FOUND || found.keys().any(|name| name.len() > MAX_ID) {
        return None;
    }
    let place = TutorialPlace {
        tutorial: id(entry.get("tutorial")?)?,
        step: match entry.get("step")? {
            Value::Null => None,
            step => Some(id(step)?),
        },
        scene: scene.map(str::to_owned),
        found: found
            .iter()
            .map(|(name, object)| Some((name.clone(), id(object)?)))
            .collect::<Option<_>>()?,
    };
    Some((project.to_path_buf(), place))
}

/// Whether this is a file in the project's folder and no way out of it.
fn is_file_name(name: &str) -> bool {
    name.len() <= MAX_SCENE && Path::new(name).file_name() == Some(name.as_ref())
}

/// Whether the preferences can name this folder.
fn keepable(project: &Path) -> bool {
    project.is_absolute() && project.to_str().is_some_and(|path| path.len() <= 4096)
}

impl Workspace {
    /// Where the creator is in a tutorial in the project in `root`.
    pub(crate) fn tutorial_place(&self, root: &Path) -> Option<&TutorialPlace> {
        let mut places = self.prefs.tutorials.iter();
        places
            .find(|(project, _)| project == root)
            .map(|(_, place)| place)
    }

    pub(crate) fn remember_tutorial(&mut self, root: &Path, place: TutorialPlace) {
        let scene = place.scene.as_deref();
        if !keepable(root) || !scene.is_none_or(is_file_name) {
            return;
        }
        if self.tutorial_place(root) == Some(&place) {
            return;
        }
        let places = &mut self.prefs.tutorials;
        places.retain(|(project, _)| project != root);
        places.insert(0, (root.to_path_buf(), place));
        places.truncate(MAX_PROJECTS);
        self.changed();
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::super::Preferences;
    use super::*;

    fn place(step: Option<&str>) -> TutorialPlace {
        TutorialPlace {
            tutorial: "walk".into(),
            step: step.map(Into::into),
            scene: Some("main.scene.json".into()),
            found: BTreeMap::from([("cube".into(), "object-2".into())]),
        }
    }

    #[test]
    fn two_projects_keep_their_own_place() {
        assert!(Preferences::default().json().get("tutorials").is_none());
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        workspace.remember_tutorial(&a, place(Some("walk")));
        workspace.remember_tutorial(&b, place(None));
        workspace.remember_tutorial(Path::new("relative"), place(None));
        let loaded = Workspace::at_for_test(file.clone());
        assert_eq!(loaded.tutorial_place(&a), Some(&place(Some("walk"))));
        assert_eq!(loaded.tutorial_place(&b), Some(&place(None)));
        assert_eq!(loaded.tutorial_place(&folder.path().join("c")), None);
        workspace.remember_tutorial(&a, place(Some("stop")));
        let loaded = Workspace::at_for_test(file);
        assert_eq!(loaded.tutorial_place(&a), Some(&place(Some("stop"))));
        assert_eq!(loaded.tutorial_place(&b), Some(&place(None)));
        assert_eq!(loaded.prefs.tutorials.len(), 2);
    }

    #[test]
    fn a_place_that_makes_no_sense_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        workspace.remember_tutorial(folder.path(), place(None));
        let saved: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let good = &saved["tutorials"][0];
        let with = |places: Value| {
            let mut value = saved.clone();
            value["tutorials"] = places;
            Preferences::parse(&serde_json::to_vec(&value).unwrap())
        };
        assert!(with(json!([good])).is_ok());
        // One from before the scene was kept says so: it is never made up.
        let mut old = good.clone();
        old.as_object_mut().unwrap().remove("scene");
        let old = with(json!([old])).unwrap();
        assert_eq!(old.tutorials[0].1.scene, None);
        assert!(old.json()["tutorials"][0].get("scene").is_none());
        assert!(with(json!([good, good])).is_err());
        assert!(with(json!("walk")).is_err());
        for (key, bad) in [
            ("project", json!("relative")),
            ("tutorial", json!("")),
            ("step", json!(3)),
            ("step", json!("x".repeat(129))),
            ("scene", json!(3)),
            ("scene", json!("")),
            ("scene", json!("../main.scene.json")),
            ("scene", json!("x".repeat(1025))),
            ("found", json!(["object-2"])),
            ("found", json!({"cube": 2})),
            ("extra", json!(1)),
        ] {
            let mut entry = good.clone();
            entry[key] = bad;
            assert!(with(json!([entry])).is_err(), "{entry}");
        }
    }

    #[test]
    fn past_the_limit_the_oldest_project_is_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        let project = |index: usize| folder.path().join(format!("project-{index}"));
        for index in 0..=MAX_PROJECTS {
            workspace.remember_tutorial(&project(index), place(None));
        }
        let loaded = Workspace::at_for_test(file);
        assert_eq!(loaded.tutorial_place(&project(0)), None);
        assert!(loaded.tutorial_place(&project(1)).is_some());
        assert!(loaded.tutorial_place(&project(MAX_PROJECTS)).is_some());
    }

    /// A folder whose path has about 4000 bytes.
    fn long(name: &str) -> PathBuf {
        let mut path = PathBuf::from("/").join(name);
        for _ in 0..20 {
            path.push("d".repeat(199));
        }
        path
    }

    #[test]
    fn long_paths_never_keep_another_preference_from_being_saved() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        for index in 0..40 {
            workspace.remember_tutorial(&long(&format!("project-{index}")), place(None));
        }
        assert_eq!(workspace.error, "");
        workspace.prefs.movement_speed = 7.5;
        workspace.changed();
        workspace.flush();
        assert_eq!(workspace.error, "");
        let mut loaded = Workspace::at_for_test(file.clone());
        assert_eq!(loaded.prefs.movement_speed, 7.5);
        let mut kept = loaded.prefs.tutorials.len();
        assert!((5..40).contains(&kept), "{kept}");
        for index in 0..40 {
            // The newest are the ones that stay.
            let place = loaded.tutorial_place(&long(&format!("project-{index}")));
            assert_eq!(place.is_some(), index >= 40 - kept, "{index} of {kept}");
        }

        // More of something else: the history gives way, all of it at last.
        for index in 0..10 {
            let scene = long(&format!("recent-{index}")).join("main.scene.json");
            loaded.prefs.recent.push(scene);
            loaded.changed();
            loaded.flush();
            assert_eq!(loaded.error, "", "{index}");
            let fewer = Workspace::at_for_test(file.clone()).prefs.tutorials;
            assert!(fewer.len() <= kept, "{index}");
            kept = fewer.len();
        }
        let none = Workspace::at_for_test(file.clone());
        assert_eq!(none.prefs.recent.len(), 10);
        assert!(none.prefs.tutorials.is_empty());
        let saved: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(saved.get("tutorials").is_none());
    }

    /// Only the project history may take the file past the settings' limit.
    #[test]
    fn a_long_project_history_keeps_its_room() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        workspace.remember_tutorial(&long("walk"), place(None));
        let scene = |index: usize| long(&format!("scene-{index}")).join("main.scene.json");
        workspace.prefs.projects = (0..30).map(scene).collect();
        workspace.changed();
        workspace.flush();
        assert_eq!(workspace.error, "");
        let loaded = Workspace::at_for_test(file);
        assert_eq!(loaded.prefs.projects.len(), 30);
        assert_eq!(loaded.tutorial_place(&long("walk")), Some(&place(None)));
    }
}

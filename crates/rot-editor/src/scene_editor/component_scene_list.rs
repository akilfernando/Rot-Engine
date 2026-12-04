//! A leased read of the same saved-scene inventory as Project Scenes.
use super::ComponentWorkspace;
use crate::bridge::RequestLease;
use crate::scene_editor::project_scenes::Job;
use crate::scene_editor::project_startup::SceneRow;
use eframe::egui;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PAGE_SIZE: usize = 24;
type ListError = (String, String);

pub(super) struct PendingSceneList {
    document_epoch: u64,
    token: String,
    request: RequestLease,
    page: PageRequest,
    job: Job<Listing>,
}

struct PageRequest {
    offset: usize,
    expected: Option<String>,
}

pub(super) struct Listing {
    pub(super) id: String,
    pub(super) rows: Vec<SceneRow>,
}

fn failed(code: &str, message: impl Into<String>) -> ListError {
    (code.into(), message.into())
}

impl PageRequest {
    fn parse(args: &Value) -> Result<Self, ListError> {
        let invalid = || {
            failed(
                "invalid_arguments",
                "Start with no arguments, or send offset and expected_listing together.",
            )
        };
        let fields = args.as_object().ok_or_else(invalid)?;
        if fields.is_empty() {
            return Ok(Self {
                offset: 0,
                expected: None,
            });
        }
        if fields.len() != 2 {
            return Err(invalid());
        }
        let offset = args["offset"]
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(invalid)?;
        let expected = args["expected_listing"]
            .as_str()
            .filter(|id| id.len() == 64 && id.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .ok_or_else(invalid)?;
        Ok(Self {
            offset,
            expected: Some(expected.into()),
        })
    }
}

impl Listing {
    pub(super) fn new(scope: &str, rows: Vec<SceneRow>) -> Self {
        // The continuation identifies the visible inventory, not scene file bytes.
        let mut hash = Sha256::new();
        hash.update((scope.len() as u64).to_le_bytes());
        hash.update(scope.as_bytes());
        for row in &rows {
            hash.update((row.filename.len() as u64).to_le_bytes());
            hash.update(row.filename.as_bytes());
            hash.update([
                u8::from(row.open),
                u8::from(row.startup),
                u8::from(row.start_destination),
                u8::from(row.build_position.is_some()),
            ]);
            hash.update((row.build_position.flatten().unwrap_or(0) as u64).to_le_bytes());
        }
        Self {
            id: format!("{:x}", hash.finalize()),
            rows,
        }
    }

    fn page(&self, request: &PageRequest) -> Result<Value, ListError> {
        if request
            .expected
            .as_ref()
            .is_some_and(|expected| !self.id.eq_ignore_ascii_case(expected))
        {
            return Err(failed(
                "listing_changed",
                "The project's scene list changed. Start again without an offset.",
            ));
        }
        if request.offset > self.rows.len() {
            return Err(failed(
                "invalid_arguments",
                "Use the next offset returned by the scene list.",
            ));
        }
        let end = (request.offset + PAGE_SIZE).min(self.rows.len());
        let scenes: Vec<_> = self.rows[request.offset..end]
            .iter()
            .map(|row| {
                let mut scene = json!({
                    "file":row.filename,
                    "open":row.open,
                    "startup":row.startup,
                    "start_destination":row.start_destination,
                });
                if let Some(build_position) = row.build_position {
                    scene["build_position"] = json!(build_position);
                }
                scene
            })
            .collect();
        Ok(json!({
            "listing": self.id,
            "scenes": scenes,
            "scene_count": self.rows.len(),
            "next_offset": (end < self.rows.len()).then_some(end),
        }))
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn clear_ai_scene_list(&mut self) {
        self.ai_scene_list = None;
    }

    pub(in crate::scene_editor) fn dispatch_ai_scene_list(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        request: RequestLease,
    ) {
        if request.is_expired() {
            return;
        }
        self.poll_ai_scene_list();
        let job = (|| {
            if self.ai_scene_list.is_some() {
                return Err(failed(
                    "scene_list_busy",
                    "A project scene list is already being prepared.",
                ));
            }
            if self.prefab_stage.is_some() {
                return Err(failed(
                    "prefab_stage_active",
                    "Return to the project scene to list saved scenes.",
                ));
            }
            let page = PageRequest::parse(args)?;
            let project = self
                .startup_project
                .clone()
                .map_err(|message| failed("project_unavailable", message))?;
            let active = self
                .path
                .file_name()
                .and_then(|path| path.to_str())
                .unwrap_or_default()
                .to_owned();
            let scope = token.to_owned();
            let job = Job::start(ctx, move |cancel| {
                project
                    .scene_rows(&active, cancel)
                    .map(|rows| Listing::new(&scope, rows))
            })
            .map_err(|message| failed("scene_list_failed", message))?;
            Ok((page, job))
        })();
        match job {
            Ok((page, job)) => {
                self.ai_scene_list = Some(PendingSceneList {
                    document_epoch: self.document_epoch,
                    token: token.into(),
                    request,
                    page,
                    job,
                });
            }
            Err(error) => {
                request.respond(self.ai_response(token, Err(error)));
            }
        }
    }

    pub(in crate::scene_editor) fn poll_ai_scene_list(&mut self) {
        let Some(pending) = self.ai_scene_list.take() else {
            return;
        };
        if pending.request.is_expired() {
            return;
        }
        if pending.document_epoch != self.document_epoch || self.prefab_stage.is_some() {
            pending.request.respond(self.ai_response(
                &pending.token,
                Err(failed(
                    "stale_session",
                    "The open document changed. Inspect it again.",
                )),
            ));
            return;
        }
        let Some(listing) = pending.job.poll() else {
            self.ai_scene_list = Some(pending);
            return;
        };
        let reply = listing
            .map_err(|message| failed("scene_list_failed", message))
            .and_then(|listing| listing.page(&pending.page));
        pending
            .request
            .respond(self.ai_response(&pending.token, reply));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::project_startup::ProjectDirectory;
    use std::fs;

    #[test]
    fn project_scene_list_pages_stable_metadata_and_rejects_a_changed_inventory() {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..=PAGE_SIZE {
            fs::write(
                directory.path().join(format!("Room {index:02}.scene.json")),
                b"{}",
            )
            .unwrap();
        }
        fs::write(directory.path().join("notes.json"), b"{}").unwrap();
        let project = ProjectDirectory::capture(directory.path()).unwrap();
        let inventory = |scope, open| {
            Listing::new(
                scope,
                project.scene_rows(open, &Default::default()).unwrap(),
            )
        };
        let listing = inventory("current", "Room 01.scene.json");
        let first = listing
            .page(&PageRequest::parse(&json!({})).unwrap())
            .unwrap();
        assert_eq!(first["scenes"].as_array().unwrap().len(), PAGE_SIZE);
        assert_eq!(first["scenes"][1]["open"], true);
        assert_eq!(first["scenes"][1].get("build_position"), Some(&Value::Null));
        assert_eq!(first["scene_count"], PAGE_SIZE + 1);
        let next = PageRequest::parse(&json!({
            "offset": first["next_offset"],
            "expected_listing": first["listing"],
        }))
        .unwrap();
        let last = listing.page(&next).unwrap();
        assert_eq!(last["scenes"].as_array().unwrap().len(), 1);
        assert_eq!(last["next_offset"], Value::Null);

        fs::write(directory.path().join("Room 01.scene.json"), b"new content").unwrap();
        assert_eq!(
            inventory("current", "Room 01.scene.json")
                .page(&next)
                .unwrap(),
            last
        );
        assert_eq!(
            inventory("next-document", "Room 01.scene.json")
                .page(&next)
                .unwrap_err()
                .0,
            "listing_changed"
        );
        assert_eq!(
            inventory("current", "Room 00.scene.json")
                .page(&next)
                .unwrap_err()
                .0,
            "listing_changed"
        );
        fs::write(directory.path().join("Another.scene.json"), b"{}").unwrap();
        assert_eq!(
            inventory("current", "Room 01.scene.json")
                .page(&next)
                .unwrap_err()
                .0,
            "listing_changed"
        );
    }

    #[test]
    fn project_scene_list_rejects_a_continuation_after_build_order_changes() {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join(".rot-project.json");
        let filename = |index| format!("Room {index:02}.scene.json");
        for index in 0..=PAGE_SIZE {
            fs::write(directory.path().join(filename(index)), b"{}").unwrap();
        }
        let project = ProjectDirectory::capture(directory.path()).unwrap();
        let inventory = || {
            Listing::new(
                "current",
                project
                    .scene_rows(&filename(0), &Default::default())
                    .unwrap(),
            )
        };
        let write_order = |indices: &[usize]| {
            let scene = |i| json!({"file": filename(i), "scene_id": format!("room-{i}")});
            fs::write(
                &settings,
                json!({
                    "startup_scene": scene(0),
                    "scenes_in_build": indices.iter().copied().map(scene).collect::<Vec<_>>(),
                })
                .to_string(),
            )
            .unwrap();
        };
        let start = PageRequest::parse(&json!({})).unwrap();
        let continuation = |first: &Value| {
            PageRequest::parse(&json!({
                "offset": first["next_offset"],
                "expected_listing": first["listing"],
            }))
            .unwrap()
        };
        write_order(&[0, PAGE_SIZE, 1]);
        let first = inventory().page(&start).unwrap();
        let next = continuation(&first);
        let last = inventory().page(&next).unwrap();
        assert_eq!(first["scenes"][0]["build_position"], 1);
        assert_eq!(first["scenes"][1]["build_position"], 3);
        assert_eq!(first["scenes"][2].get("build_position"), Some(&Value::Null));
        assert_eq!(last["scenes"][0]["file"], filename(PAGE_SIZE));
        assert_eq!(last["scenes"][0]["build_position"], 2);

        // The first room, its Startup marker and all sibling filenames stay
        // the same. Just the build positions move.
        write_order(&[0, 1, PAGE_SIZE]);
        assert_eq!(inventory().page(&next).unwrap_err().0, "listing_changed");
        let reordered = inventory().page(&start).unwrap();
        assert_eq!(reordered["scenes"][1]["build_position"], 2);
        let next = continuation(&reordered);
        assert_eq!(
            inventory().page(&next).unwrap()["scenes"][0]["build_position"],
            3
        );

        write_order(&[0, 1]);
        assert_eq!(inventory().page(&next).unwrap_err().0, "listing_changed");
        let next = continuation(&inventory().page(&start).unwrap());
        assert_eq!(
            inventory().page(&next).unwrap()["scenes"][0].get("build_position"),
            Some(&Value::Null)
        );

        fs::write(&settings, "invalid settings").unwrap();
        assert_eq!(inventory().page(&next).unwrap_err().0, "listing_changed");
        let next = continuation(&inventory().page(&start).unwrap());
        assert!(inventory().page(&next).unwrap()["scenes"][0]
            .get("build_position")
            .is_none());
    }

    #[test]
    fn project_scene_list_handles_legacy_and_invalid_build_settings() {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join(".rot-project.json");
        let opening = "Opening.scene.json";
        let other = "Other.scene.json";
        for name in [opening, other] {
            fs::write(directory.path().join(name), b"{}").unwrap();
        }
        let project = ProjectDirectory::capture(directory.path()).unwrap();
        let startup = json!({"file": opening, "scene_id": "opening"});
        let page = || {
            Listing::new(
                "current",
                project.scene_rows(opening, &Default::default()).unwrap(),
            )
            .page(&PageRequest::parse(&json!({})).unwrap())
            .unwrap()
        };
        fs::write(&settings, json!({"startup_scene": startup}).to_string()).unwrap();
        let legacy = page();
        assert_eq!(legacy["scenes"][0]["startup"], true);
        assert_eq!(legacy["scenes"][0]["build_position"], 1);
        assert_eq!(
            legacy["scenes"][1].get("build_position"),
            Some(&Value::Null)
        );

        for invalid in [
            json!({"file": "../Other.scene.json", "scene_id": "other"}),
            json!({"file": other, "scene_id": ""}),
            json!({"file": other, "scene_id": "opening"}),
            json!({"file": opening, "scene_id": "other"}),
        ] {
            fs::write(
                &settings,
                json!({"startup_scene": startup, "scenes_in_build": [startup, invalid]})
                    .to_string(),
            )
            .unwrap();
            let scenes = page()["scenes"].as_array().unwrap().clone();
            for (index, name) in [opening, other].into_iter().enumerate() {
                assert_eq!(scenes[index]["file"], name);
                assert_eq!(scenes[index]["startup"], index == 0);
                assert!(scenes[index].get("build_position").is_none());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn project_scene_list_is_cancelled_before_document_replacement() {
        use crate::bridge::tests::{approved, frame};
        use crate::scene_editor::{Host, OpenedScene, SceneEditor};
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};
        use std::time::{Duration, Instant};

        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let original = old.path().join("scene.json");
        let destination = new.path().join("destination.scene.json");
        for (file, id) in [(&original, "origin"), (&destination, "destination")] {
            ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                .unwrap()
                .save_new(file)
                .unwrap();
        }
        let ctx = egui::Context::default();
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(
                original.clone(),
                ComponentSession::open(&original).unwrap(),
            ),
            input: Default::default(),
            bridge: None,
        };
        host.connect_adapter(&ctx).unwrap();
        let (mut client, binding) = approved(host.bridge.as_ref().unwrap());
        crate::connection::send(
            &mut client,
            &frame(&binding, "project_scene_list", json!({})),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        assert_eq!(
            host.bridge
                .as_mut()
                .unwrap()
                .wait_for_request(deadline)
                .as_deref(),
            Some("project_scene_list")
        );
        host.service_bridge(&ctx);
        assert!(host
            .editor
            .component
            .as_ref()
            .unwrap()
            .ai_scene_list
            .is_some());
        host.editor
            .open_document(OpenedScene::open(&destination).unwrap());
        while host.component_replacement_pending() {
            assert!(
                Instant::now() < deadline,
                "a cancelled read held the old document"
            );
            host.logic_tick(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        let component = host.editor.component.as_ref().unwrap();
        assert_eq!(component.path, destination);
        assert!(component.ai_scene_list.is_none());
    }
}

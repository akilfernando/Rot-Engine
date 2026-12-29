//! Exercise the real folder publisher at the points where a competing app can act.
use super::*;
use crate::scene_editor::project_startup::ProjectDirectory;

const PLAYER_BYTES: &[u8] = b"fixture player";
const FOREIGN_BYTES: &[u8] = b"other application's data";

struct Fixture {
    project: PathBuf,
    player: PathBuf,
    ancestor: PathBuf,
    parent: PathBuf,
    destination: PathBuf,
    scratch: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("Project");
        fs::create_dir(&project).unwrap();
        keep_previous_saves(&project, "Project");
        save_scene(&project.join("scene.json"), "first");

        // Keep the project and player outside the output ancestry. Their pins
        // must not prevent the move attempts in place of the publisher's pins.
        let player = scratch.path().join(PLAYER);
        fs::write(&player, PLAYER_BYTES).unwrap();
        let ancestor = scratch.path().join("Exports");
        let parent = ancestor.join("Releases");
        fs::create_dir_all(&parent).unwrap();
        let destination = parent.join("Game Folder");
        Self {
            project,
            player,
            ancestor,
            parent,
            destination,
            scratch,
        }
    }

    fn request(&self) -> BuildRequest {
        let session = ComponentSession::open(self.project.join("scene.json")).unwrap();
        BuildRequest::capture(&session, None).unwrap()
    }

    fn two_scene_request(&self) -> BuildRequest {
        save_scene(&self.project.join("second.scene.json"), "second");
        let project = ProjectDirectory::capture(&self.project).unwrap();
        project
            .edit_build_scenes(vec![
                ("scene.json".into(), "first".into()),
                ("second.scene.json".into(), "second".into()),
            ])
            .unwrap();
        let startup = project_request::load_startup(project.observe().unwrap()).unwrap();
        let session = ComponentSession::open(self.project.join("scene.json")).unwrap();
        startup
            .capture_request(&session, None, project_request::CapturePurpose::Export)
            .unwrap()
    }

    fn stage(&self) -> PathBuf {
        let mut entries = fs::read_dir(&self.parent)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".rot-build-")
            });
        let stage = entries.next().expect("a staged build folder").path();
        assert!(entries.next().is_none());
        stage
    }

    fn publish_at(
        &self,
        request: BuildRequest,
        cancel: &AtomicBool,
        hook: BuildStage,
        action: impl FnOnce(&Path),
    ) -> Result<BuildArtifact, PublishError> {
        let mut action = Some(action);
        let result = request.publish_output(
            &self.destination,
            &self.player,
            cancel,
            OutputFormat::Folder,
            |stage| {
                if stage == hook {
                    action.take().expect("one callback at this stage")(&self.stage());
                }
            },
        );
        assert!(action.is_none(), "{hook:?} callback did not run");
        result
    }

    fn assert_no_output(&self) {
        assert!(entries(&self.parent).is_empty());
    }

    fn assert_only_foreign_stage_entry(&self, leaf: &str, failure: &BuildFailure) {
        let stage = self.stage();
        let foreign = stage.join(leaf);
        assert_eq!(entries(&self.parent), std::slice::from_ref(&stage));
        assert_eq!(entries(&stage), std::slice::from_ref(&foreign));
        assert_eq!(fs::read(foreign).unwrap(), FOREIGN_BYTES);

        let stage_name = stage.file_name().unwrap().to_string_lossy();
        let diagnostic = failure.diagnostic.to_ascii_lowercase();
        assert!(
            failure.diagnostic.contains(stage_name.as_ref())
                && ["left", "remain", "residue", "remove", "clean up"]
                    .iter()
                    .any(|&word| diagnostic.contains(word)),
            "the failure must report the surviving stage at {}: {failure:?}",
            stage.display()
        );
    }
}

fn save_scene(path: &Path, id: &str) {
    ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
        .unwrap()
        .save_new(path)
        .unwrap();
}

fn entries(path: &Path) -> Vec<PathBuf> {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

fn failure(result: Result<BuildArtifact, PublishError>, kind: BuildFailureKind) -> BuildFailure {
    match result {
        Err(PublishError::Failed(failure)) => {
            assert_eq!(failure.kind, kind, "{failure:?}");
            failure
        }
        Err(PublishError::Cancelled) => panic!("expected {kind:?}, got cancellation"),
        Ok(_) => panic!("expected {kind:?}, got a published folder"),
    }
}

#[test]
fn windows_folder_build_pins_stage_parent_and_ancestor() {
    for hook in [BuildStage::CookingScenes, BuildStage::Finishing] {
        let fixture = Fixture::new();
        let moved = fixture.scratch.path().join("Moved");
        fixture
            .publish_at(fixture.request(), &AtomicBool::new(false), hook, |stage| {
                for path in [stage, fixture.parent.as_path(), fixture.ancestor.as_path()] {
                    assert!(path.is_dir(), "missing movement fixture: {path:?}");
                    assert!(
                        fs::rename(path, &moved).is_err(),
                        "moving {path:?} during {hook:?} must be blocked"
                    );
                }
            })
            .unwrap();
        assert!(!moved.exists());
        assert_eq!(entries(&fixture.parent), [fixture.destination]);
    }
}

#[test]
fn windows_folder_build_preserves_late_destination_winners() {
    for directory in [false, true] {
        let fixture = Fixture::new();
        let winner = if directory {
            fixture.destination.join("winner")
        } else {
            fixture.destination.clone()
        };
        let result = fixture.publish_at(
            fixture.request(),
            &AtomicBool::new(false),
            BuildStage::Finishing,
            |_| {
                if directory {
                    fs::create_dir(&fixture.destination).unwrap();
                }
                fs::write(&winner, FOREIGN_BYTES).unwrap();
            },
        );
        failure(result, BuildFailureKind::DestinationOccupied);
        assert_eq!(fs::read(&winner).unwrap(), FOREIGN_BYTES);
        if directory {
            assert_eq!(entries(&fixture.destination), [winner]);
        }
        assert_eq!(entries(&fixture.parent), [fixture.destination]);
    }
}

#[test]
fn windows_folder_build_cancellation_cleans_owned_stage() {
    let fixture = Fixture::new();
    let cancel = AtomicBool::new(false);
    let result = fixture.publish_at(fixture.request(), &cancel, BuildStage::Finishing, |stage| {
        assert!(stage.join(DESCRIPTOR_NAME).is_file());
        assert!(stage.join(APPLICATION).is_file());
        cancel.store(true, Ordering::Relaxed);
    });
    assert!(matches!(result, Err(PublishError::Cancelled)));
    fixture.assert_no_output();
    assert_eq!(fs::read(&fixture.player).unwrap(), PLAYER_BYTES);
}

#[test]
fn windows_folder_build_never_overwrites_competing_hard_links() {
    for (hook, leaf) in [
        (BuildStage::CookingScenes, DESCRIPTOR_NAME),
        (BuildStage::CopyingPlayer, APPLICATION),
    ] {
        let fixture = Fixture::new();
        let outside = fixture.project.join("foreign.bin");
        fs::write(&outside, FOREIGN_BYTES).unwrap();
        let result =
            fixture.publish_at(fixture.request(), &AtomicBool::new(false), hook, |stage| {
                fs::hard_link(&outside, stage.join(leaf)).unwrap();
            });
        assert_eq!(fs::read(&outside).unwrap(), FOREIGN_BYTES);
        let failure = failure(result, BuildFailureKind::BuildFailed);
        fixture.assert_only_foreign_stage_entry(leaf, &failure);
    }
}

#[test]
fn windows_folder_build_rejects_extra_staged_file() {
    let fixture = Fixture::new();
    let leaf = "foreign.bin";
    let result = fixture.publish_at(
        fixture.request(),
        &AtomicBool::new(false),
        BuildStage::Finishing,
        |stage| fs::write(stage.join(leaf), FOREIGN_BYTES).unwrap(),
    );
    let failure = failure(result, BuildFailureKind::BuildFailed);
    fixture.assert_only_foreign_stage_entry(leaf, &failure);
}

#[test]
fn windows_folder_build_protects_nested_scene_from_a_late_move() {
    let fixture = Fixture::new();
    let child = Path::new("scenes").join("1");
    let moved = fixture.ancestor.join("Moved Scene");
    let mut moved_manifest = None;
    let result = fixture.publish_at(
        fixture.two_scene_request(),
        &AtomicBool::new(false),
        BuildStage::Finishing,
        |stage| {
            let source = stage.join(&child);
            let manifest = fs::read(source.join(DESCRIPTOR_NAME)).unwrap();
            if fs::rename(&source, &moved).is_ok() {
                moved_manifest = Some(manifest);
            }
        },
    );
    if let Some(manifest) = moved_manifest {
        failure(result, BuildFailureKind::BuildFailed);
        assert_eq!(fs::read(moved.join(DESCRIPTOR_NAME)).unwrap(), manifest);
        fixture.assert_no_output();
    } else {
        result.unwrap();
        assert_eq!(built_scene(&fixture.destination.join(child)).id, "second");
        assert_eq!(entries(&fixture.parent), [fixture.destination]);
    }
}

#[test]
fn windows_folder_build_protects_staged_player_from_a_late_edit() {
    let fixture = Fixture::new();
    let mut changed = false;
    let result = fixture.publish_at(
        fixture.request(),
        &AtomicBool::new(false),
        BuildStage::Finishing,
        |stage| {
            let player = stage.join(APPLICATION);
            assert_eq!(fs::read(&player).unwrap(), PLAYER_BYTES);
            changed = fs::write(&player, FOREIGN_BYTES).is_ok();
        },
    );
    if changed {
        failure(result, BuildFailureKind::BuildFailed);
        fixture.assert_no_output();
    } else {
        result.unwrap();
        assert_eq!(
            fs::read(fixture.destination.join(APPLICATION)).unwrap(),
            PLAYER_BYTES
        );
        assert_eq!(entries(&fixture.parent), [fixture.destination]);
    }
}

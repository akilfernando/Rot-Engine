//! Create > 3D Object > Terrain, and terrain strokes on the shared Undo.
use super::component_inspector::AddComponent;
use super::ComponentWorkspace;
use crate::scene_editor::project_assets::{TerrainEdit, TerrainStroke, NEW_TERRAIN_HEIGHT};
use crate::strings::Text;
use rot_scene::component_scene::{Component, Geometry, ObjectNode, ProjectFileEdit};
use rot_scene::{ColliderRole, ColliderShape, Transform};
use std::path::PathBuf;

impl ComponentWorkspace {
    /// Create > 3D Object > Terrain: write a flat `.terrain` file, then place
    /// an object showing it once its mesh has imported.
    pub(super) fn create_terrain(&mut self, parent: Option<String>) {
        let Some(catalog) = self.assets.as_ref().map(|store| store.state_identity()) else {
            self.error = Some(Text::AssetProjectUnavailable.plain().into());
            return;
        };
        let idle = self.asset_import.is_none();
        self.submit_terrain_edit(
            catalog,
            TerrainEdit::Create {
                image: None,
                settings: Default::default(),
            },
        );
        if idle && self.asset_import.is_some() {
            self.terrain_placement = Some(parent);
            self.error = None;
        } else {
            self.error = self.asset_import_error.clone();
        }
    }

    /// The new terrain's mesh has imported: one object named Terrain with a
    /// Mesh Renderer and a static Mesh collider, its ground at y = 0,
    /// selected, as one Undo step. Undo removes the object; the file stays.
    pub(super) fn place_created_terrain(&mut self, created: Option<(String, PathBuf)>) {
        let Some(parent) = self.terrain_placement.take() else {
            self.terrain_beside = None;
            return;
        };
        let beside = self.terrain_beside.take();
        let Some((asset, source)) = created else {
            self.error = self.asset_import_error.clone();
            return;
        };
        if self.prefab_stage.is_some() || self.runtime.in_play_mode() {
            self.error = Some(
                Text::TerrainCreatedNotPlaced
                    .plain()
                    .replace("{path}", &source.to_string_lossy()),
            );
            return;
        }
        if let Some((object, side)) = beside {
            self.place_neighbor(&object, side, asset, &source);
            return;
        }
        let parent = parent.filter(|id| {
            self.session
                .scene()
                .objects
                .iter()
                .any(|object| &object.id == id)
        });
        let result = self
            .fresh_object_ids(None, "terrain")
            .and_then(|(id, component_id)| {
                let mut renderer = AddComponent::MeshRenderer.instance(component_id);
                if let Component::MeshRenderer { geometry, .. } = &mut renderer.kind {
                    *geometry = Geometry::Imported { asset };
                }
                let mut collider = AddComponent::Collider.instance(format!("{id}-collider"));
                if let Component::Collider { shape, role, .. } = &mut collider.kind {
                    *role = ColliderRole::Blocker;
                    *shape = ColliderShape::Mesh { convex: false };
                }
                self.insert_object(ObjectNode {
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    id,
                    name: Text::Terrain.plain().into(),
                    enabled: true,
                    parent,
                    transform: Transform {
                        translation: [
                            0.0,
                            -rot_assets::Terrain::flat_level(NEW_TERRAIN_HEIGHT),
                            0.0,
                        ],
                        ..Transform::default()
                    },
                    components: vec![renderer, collider],
                })
            });
        self.error = result.err().map(|error| error.to_string());
    }

    /// The asset worker wrote a stroke: give it one step in the shared
    /// history, named for what it did, and credit the AI app that sent it.
    pub(super) fn record_terrain_stroke(&mut self, stroke: TerrainStroke) {
        let label = stroke.label;
        let revision = self.session.revision();
        let edit = ProjectFileEdit::Terrain {
            path: stroke.source.to_string_lossy().into_owned(),
            before: stroke.before,
            after: stroke.after,
        };
        match self
            .session
            .edit_project_file(revision, label.plain(), edit, || Ok(()))
        {
            Ok(_) => {
                if let Some(reply) = self
                    .terrain_reply
                    .as_mut()
                    .filter(|reply| reply.sculpted.is_some())
                {
                    let app = reply.app.take();
                    self.note_ai_edit(revision, label, app);
                }
            }
            Err(error) => self.console.push(
                crate::console::Level::Warning,
                "Assets",
                format!(
                    "{} was written, but the stroke is not on Undo: {error}",
                    stroke.source.display()
                ),
            ),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::ComponentWorkspace;
    use crate::scene_editor::project_assets::{ImportResult, TerrainEdit};
    use crate::workspace::{Action, Workspace};
    use rot_scene::component_scene::{
        Component, ComponentScene, ComponentSession, Geometry, HistoryOrigin,
    };
    use rot_scene::{ColliderRole, ColliderShape, Scene, Session};
    use serde_json::json;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// The middle sample of a 129 by 129 terrain.
    const MIDDLE: usize = 64 * 129 + 64;

    pub(in crate::scene_editor::component_workspace) fn editor(root: &Path) -> ComponentWorkspace {
        let path = root.join("scene.scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("terrain")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
        editor
    }

    pub(in crate::scene_editor::component_workspace) fn wait(
        editor: &mut ComponentWorkspace,
        ctx: &eframe::egui::Context,
        what: &str,
        done: &dyn Fn(&ComponentWorkspace) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(editor) {
            assert!(Instant::now() < deadline, "{what}");
            editor.asset_import_frame(ctx, false);
            editor.poll_assets(ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait until the asset worker has done all it was asked. Undo and Redo
    /// each ask it to look at the files, and its queue holds one request.
    pub(in crate::scene_editor::component_workspace) fn settle(
        editor: &mut ComponentWorkspace,
        ctx: &eframe::egui::Context,
    ) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut reply = None;
        loop {
            assert!(Instant::now() < deadline, "the asset worker never settled");
            editor.poll_assets(ctx);
            // A write to a file that is not there does nothing but answer.
            let catalog = editor.assets.as_ref().unwrap().state_identity();
            let nothing = TerrainEdit::Sculpt {
                source: "Assets/Nothing.terrain".into(),
                brushes: Vec::new(),
                picture: None,
            };
            match &reply {
                None => {
                    let worker = editor.asset_watcher.as_ref().unwrap();
                    reply = worker.edit_terrain(nothing, catalog).ok();
                }
                Some(answer) => {
                    if let Ok(result) = answer.try_recv() {
                        let result: ImportResult = result;
                        assert!(!result.errors.is_empty());
                        editor.poll_assets(ctx);
                        return;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Create > 3D Object > Terrain, waited out: the new object's mesh asset.
    pub(in crate::scene_editor::component_workspace) fn create(
        editor: &mut ComponentWorkspace,
        ctx: &eframe::egui::Context,
    ) -> String {
        wait(editor, ctx, "assets never loaded", &|editor| {
            !editor.assets_loading()
        });
        let count = editor.session.scene().objects.len();
        editor.command(Action::CreateTerrain);
        assert!(editor.asset_import.is_some(), "{:?}", editor.error);
        wait(editor, ctx, "the terrain was never placed", &|editor| {
            editor.asset_import.is_none()
        });
        assert_eq!(editor.error, None);
        let objects = &editor.session.scene().objects;
        assert_eq!(objects.len(), count + 1);
        objects
            .last()
            .unwrap()
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::MeshRenderer {
                    geometry: Geometry::Imported { asset },
                    ..
                } => Some(asset.clone()),
                _ => None,
            })
            .expect("the terrain shows its mesh")
    }

    /// The height of the middle of the terrain mesh the store holds.
    fn middle(editor: &ComponentWorkspace, asset: &str) -> f32 {
        editor.assets.as_ref().unwrap().mesh_snapshots()[asset].vertices[MIDDLE].position[1]
    }

    #[test]
    fn create_terrain_places_a_flat_terrain_with_a_collider_as_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut editor = editor(root);
        let ctx = eframe::egui::Context::default();
        let before = editor.session.scene().clone();
        let asset = create(&mut editor, &ctx);

        let store = editor.assets.as_ref().unwrap();
        assert_eq!(
            store.asset_info(&asset).unwrap().source,
            "Assets/Terrain.terrain"
        );
        let object = editor.session.scene().objects.last().unwrap().clone();
        assert_eq!(object.name, "Terrain");
        assert_eq!(editor.selection.iter().collect::<Vec<_>>(), [&object.id]);
        assert!((object.transform.translation[1] + 2.0).abs() < 1e-3);
        assert!((middle(&editor, &asset) - 2.0).abs() < 1e-3, "ground at 0");
        let kinds: Vec<_> = object.components.iter().map(|part| &part.kind).collect();
        assert_eq!(kinds.len(), 2, "a renderer and a collider, no body");
        assert!(matches!(
            kinds[1],
            Component::Collider {
                role: ColliderRole::Blocker,
                shape: ColliderShape::Mesh { convex: false },
                ..
            }
        ));
        assert_eq!(editor.session.history_position(), (1, 1));

        // Undo removes the object; the file stays, as created assets do.
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before);
        assert!(root.join("Assets/Terrain.terrain").exists());

        // The next one is Terrain 2.
        let second = create(&mut editor, &ctx);
        assert_eq!(
            editor
                .assets
                .as_ref()
                .unwrap()
                .asset_info(&second)
                .unwrap()
                .source,
            "Assets/Terrain 2.terrain"
        );
    }

    #[test]
    fn strokes_share_edit_undo_in_order_and_a_changed_file_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut editor = editor(root);
        let ctx = eframe::egui::Context::default();
        let asset = create(&mut editor, &ctx);
        let file = root.join("Assets/Terrain.terrain");
        let flat = std::fs::read(&file).unwrap();
        let objects = |editor: &ComponentWorkspace| editor.session.scene().objects.len();

        editor.command(Action::CreateCube);
        let catalog = editor.assets.as_ref().unwrap().state_identity();
        editor.submit_terrain_edit(
            catalog,
            TerrainEdit::Sculpt {
                source: "Assets/Terrain.terrain".into(),
                brushes: vec![rot_assets::TerrainBrush {
                    mode: rot_assets::TerrainBrushMode::Raise,
                    center: [0.0, 0.0],
                    radius: 8.0,
                    strength: 2.0,
                    height: 0.0,
                }],
                picture: None,
            },
        );
        wait(&mut editor, &ctx, "the stroke never landed", &|editor| {
            editor.asset_import.is_none()
        });
        let raised = std::fs::read(&file).unwrap();
        assert_ne!(raised, flat);
        wait(
            &mut editor,
            &ctx,
            "the raised mesh never arrived",
            &|editor| (middle(editor, &asset) - 4.0).abs() < 1e-3,
        );
        assert_eq!(editor.session.history_label(true), Some("Sculpt Terrain"));
        editor.command(Action::CreateSphere);
        assert_eq!(editor.session.history_position(), (4, 4));

        // Undo: the sphere, then the stroke (file and mesh), then the cube.
        editor.command(Action::Undo);
        assert_eq!(objects(&editor), 2);
        assert_eq!(std::fs::read(&file).unwrap(), raised);
        editor.command(Action::Undo);
        assert_eq!(std::fs::read(&file).unwrap(), flat);
        assert_eq!(objects(&editor), 2);
        wait(
            &mut editor,
            &ctx,
            "Undo never reimported the mesh",
            &|editor| (middle(editor, &asset) - 2.0).abs() < 1e-3,
        );
        editor.command(Action::Undo);
        assert_eq!(objects(&editor), 1);

        // Redo: the cube, the stroke, the sphere.
        editor.command(Action::Redo);
        assert_eq!(objects(&editor), 2);
        editor.command(Action::Redo);
        assert_eq!(std::fs::read(&file).unwrap(), raised);
        wait(
            &mut editor,
            &ctx,
            "Redo never reimported the mesh",
            &|editor| (middle(editor, &asset) - 4.0).abs() < 1e-3,
        );
        editor.command(Action::Redo);
        assert_eq!(objects(&editor), 3);

        // The file changed on disk after the stroke: Undo refuses and stays.
        editor.command(Action::Undo);
        let mut other = rot_assets::Terrain::parse(&raised).unwrap();
        other.heights[0] = 0;
        std::fs::write(&file, other.to_bytes().unwrap()).unwrap();
        let (position, revision) = (editor.session.history_position(), editor.session.revision());
        let message = match editor.history_step(revision, true) {
            Err(super::super::HistoryStepError::Scene(error)) => error.to_string(),
            _ => panic!("Undo should refuse"),
        };
        assert!(message.contains("changed on disk"), "{message}");
        assert_eq!(editor.session.history_position(), position);
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(
            std::fs::read(&file).unwrap(),
            other.to_bytes().unwrap(),
            "the file is left as it was"
        );
    }

    #[test]
    fn a_hole_stroke_is_one_undo_step_and_undo_gives_the_first_file_and_mesh_back() {
        use rot_assets::{TerrainBrush, TerrainBrushMode};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut editor = editor(root);
        let ctx = eframe::egui::Context::default();
        let asset = create(&mut editor, &ctx);
        let file = root.join("Assets/Terrain.terrain");
        let flat = std::fs::read(&file).unwrap();
        let mesh = |editor: &ComponentWorkspace| {
            editor.assets.as_ref().unwrap().mesh_snapshots()[&asset].clone()
        };
        let whole = mesh(&editor);
        let steps = editor.session.history_position().0;
        let stroke = |editor: &mut ComponentWorkspace, fill| {
            let catalog = editor.assets.as_ref().unwrap().state_identity();
            let stamp = |x| TerrainBrush {
                mode: TerrainBrushMode::Hole { fill },
                center: [x, 0.0],
                radius: 2.0,
                strength: 1.0,
                height: 0.0,
            };
            editor.submit_terrain_edit(
                catalog,
                TerrainEdit::Sculpt {
                    source: "Assets/Terrain.terrain".into(),
                    brushes: vec![stamp(0.0), stamp(1.0), stamp(2.0)],
                    picture: None,
                },
            );
            wait(editor, &ctx, "the stroke never landed", &|editor| {
                editor.asset_import.is_none()
            });
        };
        stroke(&mut editor, false);
        let holed = std::fs::read(&file).unwrap();
        assert!(rot_assets::Terrain::parse(&holed).unwrap().holes.is_some());
        wait(&mut editor, &ctx, "the hole never drew", &|editor| {
            mesh(editor).indices.len() < whole.indices.len()
        });
        assert_eq!(editor.session.history_position().0, steps + 1);

        editor.command(Action::Undo);
        assert_eq!(std::fs::read(&file).unwrap(), flat);
        wait(&mut editor, &ctx, "Undo never filled the mesh", &|editor| {
            mesh(editor) == whole
        });
        editor.command(Action::Redo);
        assert_eq!(std::fs::read(&file).unwrap(), holed);
        wait(&mut editor, &ctx, "Redo never cut the mesh", &|editor| {
            mesh(editor).indices.len() < whole.indices.len()
        });
        // Filling with the brush gives back the same bytes as Undo.
        stroke(&mut editor, true);
        assert_eq!(std::fs::read(&file).unwrap(), flat);
        assert_eq!(editor.session.history_position().0, steps + 2);
    }

    #[test]
    fn an_mcp_stroke_is_an_ai_step_that_scene_undo_takes_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut editor = editor(root);
        let ctx = eframe::egui::Context::default();
        let asset = create(&mut editor, &ctx);
        let file = root.join("Assets/Terrain.terrain");
        let flat = std::fs::read(&file).unwrap();
        let limit = || Instant::now() + Duration::from_secs(20);

        // terrain_create without an image writes the next flat terrain and
        // places nothing.
        let revision = editor.session.revision();
        let args = json!({
            "expected_session_token":"test-token",
            "expected_revision":revision.to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
        });
        let (lease, mut reply, _authority) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
        editor.dispatch_terrain_job("test-token", &args, lease, "terrain_create");
        let deadline = limit();
        let made = loop {
            if let Some(answer) = reply() {
                break answer;
            }
            assert!(Instant::now() < deadline, "terrain_create never answered");
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(made["ok"], true, "{made}");
        assert_eq!(made["result"]["source"], "Assets/Terrain 2.terrain");
        assert_eq!(editor.session.revision(), revision, "no object is placed");
        assert_eq!(
            rot_assets::Terrain::parse(
                &std::fs::read(root.join("Assets/Terrain 2.terrain")).unwrap()
            )
            .unwrap()
            .heights[0],
            rot_assets::Terrain::FLAT_SAMPLE
        );

        let args = json!({
            "expected_session_token":"test-token",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
            "asset_id":asset, "mode":"paint", "layer":1, "strength":1,
            "stamps":[[0, 0], [4, 0]], "radius":4,
        });
        let (lease, mut reply, _authority) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
        editor.dispatch_terrain_job("test-token", &args, lease, "terrain_sculpt");
        let deadline = limit();
        let answer = loop {
            if let Some(answer) = reply() {
                break answer;
            }
            assert!(Instant::now() < deadline, "terrain_sculpt never answered");
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(
            answer["result"]["revision"],
            editor.session.revision().to_string()
        );
        let painted = std::fs::read(&file).unwrap();
        assert_ne!(painted, flat);
        let (cursor, _) = editor.session.history_position();
        let step = editor.session.history_action(cursor - 1).unwrap();
        assert_eq!(
            (step.label, step.origin),
            (Some("Paint Terrain"), HistoryOrigin::Ai)
        );

        let history = |editor: &mut ComponentWorkspace, op: &str| {
            let revision = editor.session.revision().to_string();
            editor.ai_command(
                "test-token",
                op,
                &json!({"expected_session_token":"test-token", "expected_revision":revision}),
            )
        };
        let undone = history(&mut editor, "scene_undo");
        assert_eq!(undone["ok"], true, "{undone}");
        assert_eq!(std::fs::read(&file).unwrap(), flat);
        wait(
            &mut editor,
            &ctx,
            "the paint never left the mesh",
            &|editor| {
                editor.assets.as_ref().unwrap().mesh_snapshots()[&asset]
                    .colors
                    .is_none()
            },
        );
        let redone = history(&mut editor, "scene_redo");
        assert_eq!(redone["ok"], true, "{redone}");
        assert_eq!(std::fs::read(&file).unwrap(), painted);
    }
}

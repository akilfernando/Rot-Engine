//! Create a saved v23 sibling while the active document owns its drafts.
use super::{ComponentWorkspace, OpenedScene};
use crate::{editor_theme, strings::Text, ui_kit as kit};
use eframe::egui;
use rot_scene::component_scene::ComponentScene;
use rot_scene::{Scene, Session};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct NewScene {
    name: String,
    save_as: bool,
    requested: bool,
    focused: bool,
    error: Option<String>,
}

pub(in crate::scene_editor) fn filename(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    let name = name.strip_suffix(".scene.json").unwrap_or(name);
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if name.is_empty()
        || name.len() > 120
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                || "<>:\"/\\|?*".contains(ch)
        })
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|port| {
                matches!(
                    port,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
    {
        return Err("Choose a scene name up to 120 UTF-8 bytes without path characters.");
    }
    Ok(format!("{name}.scene.json"))
}

pub(in crate::scene_editor) fn new_scene_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("scene-{:x}-{time:x}-{sequence:x}", std::process::id())
}

/// The input that opened the dialog can still be present in this frame.
fn guard_requested_input(ctx: &egui::Context, opening: bool) {
    ctx.input_mut(|input| {
        let mut blocked_space = false;
        input.events.retain(|event| {
            let follows_blocked_space = std::mem::take(&mut blocked_space);
            match event {
                egui::Event::Key {
                    key: egui::Key::Space,
                    pressed: true,
                    repeat,
                    ..
                } => {
                    blocked_space = opening || *repeat;
                    !blocked_space
                }
                egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    repeat,
                    ..
                } => !opening && !repeat,
                egui::Event::Key {
                    key, pressed: true, ..
                } if opening => *key == egui::Key::Escape,
                // The desktop integration sends printable text after its key event.
                egui::Event::Text(text) => !(opening || follows_blocked_space && text == " "),
                egui::Event::Cut | egui::Event::Paste(_) | egui::Event::Ime(_) => !opening,
                _ => true,
            }
        });
    });
}

impl ComponentWorkspace {
    pub(super) fn begin_new_scene(&mut self) {
        self.begin_scene_sibling(NewScene::default());
    }

    pub(super) fn begin_save_scene_as(&mut self) {
        self.begin_scene_sibling(NewScene {
            save_as: true,
            ..NewScene::default()
        });
    }

    #[cfg(target_os = "linux")]
    pub(super) fn begin_requested_new_scene(&mut self, name: String) -> bool {
        self.begin_scene_sibling(NewScene {
            name,
            requested: true,
            ..NewScene::default()
        })
    }

    pub(super) fn can_begin_scene_sibling(&self) -> bool {
        #[cfg(unix)]
        if self.pending_save.is_some() {
            return false;
        }
        !self.ai_transition_pending() && !self.surface_edit_pending()
    }

    fn begin_scene_sibling(&mut self, draft: NewScene) -> bool {
        if !self.can_begin_scene_sibling() {
            return false;
        }
        self.new_scene = Some(draft);
        self.error = None;
        true
    }

    pub(super) fn show_new_scene(&mut self, ctx: &egui::Context) -> Option<OpenedScene> {
        let mut draft = self.new_scene.take()?;
        let opening_requested = draft.requested && !draft.focused;
        if draft.requested {
            guard_requested_input(ctx, opening_requested);
        }
        let dirty = !draft.save_as && self.session.is_dirty();
        let response = egui::Modal::new(egui::Id::unique("component_new_scene"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(440.0));
                kit::dialog_heading(
                    ui,
                    if draft.save_as {
                        Text::SaveSceneAs
                    } else {
                        Text::LabelNew
                    }
                    .plain(),
                );
                let label = ui.label(Text::NewSceneName.plain());
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(160),
                    )
                    .labelled_by(label.id);
                if !draft.focused {
                    edit.request_focus();
                    draft.focused = true;
                }
                if edit.changed() {
                    draft.error = None;
                }
                let path = filename(&draft.name);
                if let Ok(path) = &path {
                    ui.label(format!("{}  {path}", Text::NewSceneFilename.plain()));
                }
                if draft.save_as {
                    ui.weak(Text::SceneVariantCurrentEdits.plain());
                } else {
                    if !self.host_session().scene().actions.is_empty() {
                        ui.weak(Text::NewSceneKeepsActions.plain());
                    }
                    if dirty {
                        ui.weak(Text::NewSceneUnsaved.plain());
                    }
                }
                if let Some(error) = draft.error.as_ref() {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                let name_error = path
                    .as_ref()
                    .err()
                    .filter(|_| !draft.name.trim().is_empty() && draft.error.is_none());
                if let Some(error) = name_error {
                    ui.colored_label(editor_theme::colors(ui).error, *error);
                }
                let ready = path.is_ok() && !opening_requested;
                let enter = (edit.has_focus() || edit.lost_focus())
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                let primary = if draft.save_as {
                    Text::SaveSceneAs
                } else if dirty {
                    Text::NewSceneSaveCreate
                } else {
                    Text::NewSceneCreate
                }
                .plain();
                let discard = Text::NewSceneDiscardCreate.plain();
                let cancel = Text::ComponentCancel.plain();
                let actions = [discard, cancel, primary];
                let (cancel, create) =
                    kit::dialog_footer(ui, &actions[usize::from(!dirty)..], |ui| {
                        let discard = dirty
                            && ui
                                .add_enabled_ui(ready, |ui| kit::button(ui, discard))
                                .inner
                                .clicked();
                        let cancel = kit::button(ui, cancel).clicked();
                        let submit = ui
                            .add_enabled_ui(ready, |ui| kit::primary_button(ui, primary))
                            .inner
                            .clicked();
                        let create = if submit || ready && enter {
                            Some(dirty)
                        } else if discard {
                            Some(false)
                        } else {
                            None
                        };
                        (cancel, create)
                    });
                (
                    cancel,
                    create.and_then(|save| path.ok().map(|path| (path, save))),
                )
            });
        if response.inner.0
            || response.is_top_modal
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return None;
        }
        if let Some((filename, save)) = response.inner.1 {
            let result = if draft.save_as {
                self.save_variant(&filename)
            } else {
                self.create_sibling(&filename, save)
            };
            match result {
                Ok(document) => return Some(document),
                Err(error) => draft.error = Some(error),
            }
        }
        self.new_scene = Some(draft);
        None
    }

    fn save_variant(&mut self, filename: &str) -> Result<OpenedScene, String> {
        let project = self.startup_project.as_ref().map_err(Clone::clone)?;
        let mut scene = self.session.scene().clone();
        scene.id = new_scene_id();
        let (path, session) = project.prepare_scene(filename, &scene)?.publish()?;
        Ok(self.open_published_sibling(path, session))
    }

    fn create_sibling(&mut self, filename: &str, save: bool) -> Result<OpenedScene, String> {
        let project = self.startup_project.as_ref().map_err(Clone::clone)?;
        // Like Unity's New Scene: a sun, a camera, a sky and a finished-looking display.
        let mut empty = Session::new(Scene::authored_empty(new_scene_id()))
            .map_err(|error| error.to_string())?;
        let revision = super::project_picker::enable_sun_shadow(&mut empty)
            .map_err(|error| error.to_string())?;
        super::project_picker::add_game_camera(&mut empty, revision)
            .map_err(|error| error.to_string())?;
        let mut scene = ComponentScene::from_legacy(&empty).map_err(|error| error.to_string())?;
        scene.apply_new_scene_look();
        // Input actions are per scene: a new room keeps this one's controls.
        scene
            .actions
            .clone_from(&self.host_session().scene().actions);
        let prepared = project.prepare_scene(filename, &scene)?;
        if save {
            project.verify()?;
            self.save_before_new_scene()?;
        }
        let (path, session) = match prepared.publish() {
            Ok(result) => result,
            Err(error) if save => {
                self.refresh();
                return Err(format!("The current scene was saved. {error}"));
            }
            Err(error) => return Err(error),
        };
        Ok(self.open_published_sibling(path, session))
    }

    fn open_published_sibling(
        &mut self,
        path: std::path::PathBuf,
        session: rot_scene::component_scene::ComponentSession,
    ) -> OpenedScene {
        #[cfg(any(unix, windows))]
        {
            self.revoke_ai_connection = true;
        }
        OpenedScene::Components(path, Box::new(session))
    }

    fn save_before_new_scene(&mut self) -> Result<(), String> {
        #[cfg(unix)]
        let sequence = self.next_save_sequence().map_err(|(_, message)| message)?;
        let saved = self
            .session
            .save_recorded(&self.path)
            .map_err(|error| error.to_string())?;
        #[cfg(unix)]
        self.record_save(sequence, saved);
        #[cfg(not(unix))]
        let _ = saved;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::component_scene::ComponentSession;
    use std::{fs, path::Path};

    fn workspace(root: &Path) -> ComponentWorkspace {
        let path = root.join("scene.json");
        let original =
            ComponentScene::from_legacy(&Session::new(Scene::empty("original")).unwrap()).unwrap();
        original.save_new(&path).unwrap();
        ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap())
    }

    #[cfg(target_os = "linux")]
    fn requested_frame(
        ctx: &egui::Context,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
    ) -> Option<OpenedScene> {
        let mut opened = None;
        ctx.run_ui(
            egui::RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| opened = editor.show_new_scene(ui.ctx()),
        )
        .textures_delta
        .clear();
        opened
    }

    #[cfg(target_os = "linux")]
    fn key_event(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            pressed,
            repeat: false,
            physical_key: None,
            modifiers,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn requested_new_scene_prefills_and_cancel_preserves_the_dirty_source() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let source = fs::read(&editor.path).unwrap();
        editor.command(Action::CreateCube);
        assert!(editor.session.is_dirty());

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        assert!(editor.begin_requested_new_scene("Landing".into()));
        assert!(!editor.begin_requested_new_scene("Override".into()));
        assert_eq!(editor.new_scene.as_ref().unwrap().name, "Landing");
        assert!(requested_frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Text("carried text".into()),
                egui::Event::Paste("carried paste".into()),
            ],
        )
        .is_none());
        assert_eq!(editor.new_scene.as_ref().unwrap().name, "Landing");
        assert!(requested_frame(
            &ctx,
            &mut editor,
            vec![key_event(egui::Key::Escape, true, egui::Modifiers::NONE)],
        )
        .is_none());
        assert!(editor.new_scene.is_none());
        assert!(editor.session.is_dirty());
        assert!(!folder.path().join("Landing.scene.json").exists());
        assert_eq!(fs::read(&editor.path).unwrap(), source);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn requested_new_scene_requires_fresh_input_and_creates_the_edited_name() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let source = fs::read(&editor.path).unwrap();
        editor.command(Action::CreateCube);
        assert!(editor.session.is_dirty());

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        assert!(editor.begin_requested_new_scene("Landing".into()));
        let activation = |pressed| {
            vec![
                key_event(egui::Key::Enter, pressed, egui::Modifiers::NONE),
                key_event(egui::Key::Space, pressed, egui::Modifiers::NONE),
            ]
        };
        for _ in 0..2 {
            let mut events = activation(true);
            // The second pair is normalized by egui to repeated presses.
            events.push(egui::Event::Text(" ".into()));
            assert!(requested_frame(&ctx, &mut editor, events).is_none());
            assert_eq!(editor.new_scene.as_ref().unwrap().name, "Landing");
            assert!(!folder.path().join("Landing.scene.json").exists());
            assert_eq!(fs::read(&editor.path).unwrap(), source);
            assert!(editor.session.is_dirty());
        }
        assert!(requested_frame(&ctx, &mut editor, activation(false)).is_none());

        let name = "Landing – Upper Deck";
        assert!(requested_frame(
            &ctx,
            &mut editor,
            vec![
                key_event(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text(name.into()),
            ],
        )
        .is_none());
        assert_eq!(editor.new_scene.as_ref().unwrap().name, name);
        let Some(OpenedScene::Components(path, session)) = requested_frame(
            &ctx,
            &mut editor,
            vec![key_event(egui::Key::Enter, true, egui::Modifiers::NONE)],
        ) else {
            panic!("fresh Enter should Save and Create");
        };
        assert_eq!(path, folder.path().join("Landing – Upper Deck.scene.json"));
        assert!(!folder.path().join("Landing.scene.json").exists());
        assert!(!session.is_dirty());
        assert!(editor.new_scene.is_none());
        assert_eq!(
            ComponentSession::open(&editor.path)
                .unwrap()
                .scene()
                .objects
                .len(),
            1
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn requested_new_scene_waits_for_the_pending_save() {
        use crate::bridge::preparing_test_lease;
        use crate::scene_editor::persistence_commands::SaveGrant;
        use serde_json::json;
        use std::time::{Duration, Instant};

        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let source = fs::read(&editor.path).unwrap();
        let grant = SaveGrant::new(folder.path()).unwrap();
        let token = "session";
        let inspected = editor.inspect_persistence(token, &json!({}), Some(&grant));
        let state = &inspected["result"];
        assert_eq!(inspected["ok"], true, "{inspected}");
        let deadline = Instant::now() + Duration::from_secs(3);
        let (lease, mut reply) = preparing_test_lease(deadline);
        assert!(editor.can_begin_scene_sibling());
        editor.dispatch_save(
            &egui::Context::default(),
            token,
            json!({
                "expected_session_token": state["session_token"],
                "expected_revision": state["revision"],
                "expected_persistence_token": state["persistence_token"],
            }),
            Some(&grant),
            lease,
        );

        assert!(editor.pending_save.is_some());
        assert!(!editor.can_begin_scene_sibling());
        assert!(!editor.begin_requested_new_scene("Landing".into()));
        assert!(editor.new_scene.is_none());
        while editor.pending_save.is_some() {
            assert!(
                Instant::now() < deadline,
                "test save did not finish preparation"
            );
            editor.poll_save(Some(&grant), true);
            std::thread::yield_now();
        }
        assert_eq!(reply().unwrap()["error"]["code"], "ai_paused");
        assert!(editor.can_begin_scene_sibling());
        assert_eq!(fs::read(&editor.path).unwrap(), source);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn requested_new_scene_occupied_target_preserves_both_files() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let source = fs::read(&editor.path).unwrap();
        editor.command(Action::CreateCube);
        let target = folder.path().join("Landing.scene.json");
        fs::write(&target, b"existing scene").unwrap();

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        assert!(editor.begin_requested_new_scene("Landing".into()));
        assert!(requested_frame(&ctx, &mut editor, vec![]).is_none());
        assert!(requested_frame(
            &ctx,
            &mut editor,
            vec![key_event(egui::Key::Enter, true, egui::Modifiers::NONE)],
        )
        .is_none());
        assert!(editor
            .new_scene
            .as_ref()
            .unwrap()
            .error
            .as_deref()
            .unwrap()
            .contains("already exists"));
        assert_eq!(fs::read(&target).unwrap(), b"existing scene");
        assert_eq!(fs::read(&editor.path).unwrap(), source);
        assert!(editor.session.is_dirty());
    }

    #[test]
    fn new_scene_name_preview_and_keyboard_create_an_empty_saved_scene() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        for bad in [
            "",
            "..",
            ".secret",
            "a/b",
            "a\\b",
            "aux.scene.json",
            "COM9.level",
            "a:scene",
            "a.",
            "a\u{202e}",
        ] {
            assert!(filename(bad).is_err(), "{bad}");
        }
        let full = format!("{}.scene.json", "a".repeat(120));
        assert_eq!(filename(&full).unwrap(), full);

        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let mut opened = None;
        let mut frame = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(document) = editor.show_new_scene(ui.ctx()) {
                        opened = Some(document);
                    }
                },
            )
            .textures_delta
            .clear();
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        editor.command(Action::New);
        frame(&mut editor, vec![]);
        frame(&mut editor, vec![key(egui::Key::Escape)]);
        assert!(editor.new_scene.is_none());
        assert!(!folder.path().join("Title Card.scene.json").exists());

        editor.command(Action::New);
        frame(&mut editor, vec![]);
        frame(
            &mut editor,
            vec![egui::Event::Text(" Title Card – 夜 ".into())],
        );
        assert_eq!(
            filename(&editor.new_scene.as_ref().unwrap().name).unwrap(),
            "Title Card – 夜.scene.json"
        );
        frame(&mut editor, vec![key(egui::Key::Enter)]);
        let Some(OpenedScene::Components(path, mut session)) = opened else {
            panic!("Enter creates a component sibling");
        };
        assert_eq!(
            path,
            folder
                .path()
                .canonicalize()
                .unwrap()
                .join("Title Card – 夜.scene.json")
        );
        let created = session.scene().clone();
        use rot_scene::component_scene::Component;
        let kinds = |wanted: fn(&Component) -> bool| {
            created
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .filter(|component| wanted(&component.kind))
                .count()
        };
        assert_eq!(created.objects.len(), 2, "a sun and a camera");
        assert_eq!(
            kinds(|kind| matches!(
                kind,
                Component::Light {
                    kind: rot_scene::LightKind::Directional {
                        shadow: rot_scene::SunShadow { enabled: true, .. }
                    },
                    ..
                }
            )),
            1,
            "one sun that casts shadows"
        );
        assert_eq!(kinds(|kind| matches!(kind, Component::Camera { .. })), 1);
        assert!(created.designated_camera().is_some());
        assert_eq!(
            created.display,
            rot_scene::DisplayProfile::SurfaceHdr {
                exposure_stops: 0.0
            }
        );
        assert_eq!(created.sky, Some(rot_scene::Sky::daylight()));
        assert_eq!(
            created.post_process,
            Some(rot_scene::PostProcess::default())
        );
        assert!(created.validate().is_ok());
        assert_ne!(session.scene().id, editor.session.scene().id);
        assert_eq!(session.revision(), 0);
        assert_eq!(
            session.scene(),
            ComponentSession::open(&path).unwrap().scene()
        );
        assert!(!session.is_dirty());
        assert!(matches!(
            session.undo(0),
            Err(rot_scene::SceneError::NoUndo)
        ));
    }

    /// A second room keeps the controls of the first (P5B-118).
    #[test]
    fn new_scene_keeps_the_current_scenes_input_actions() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Room 1.scene.json");
        let mut original =
            ComponentScene::from_legacy(&Session::new(Scene::empty("room-1")).unwrap()).unwrap();
        original.actions = serde_json::from_value(serde_json::json!({
            "move_x": {"label": "Move X", "kind": {"type": "axis1d",
                "negative": ["a", "arrow_left"], "positive": ["d", "arrow_right"], "gamepad": "left_x"}},
            "jump": {"label": "Jump", "kind": {"type": "button",
                "keys": ["space"], "gamepad_buttons": ["south"]}},
        }))
        .unwrap();
        original.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let file = fs::read(&path).unwrap();
        let Ok(OpenedScene::Components(created, session)) =
            editor.create_sibling("Room 2.scene.json", false)
        else {
            panic!("New Scene creates a sibling");
        };
        assert_eq!(session.scene().actions, original.actions);
        assert_eq!(
            ComponentSession::open(&created).unwrap().scene().actions,
            original.actions
        );
        assert_eq!(fs::read(&path).unwrap(), file, "Room 1 is untouched");

        let mut empty = workspace(folder.path());
        assert!(empty.session.scene().actions.is_empty());
        let Ok(OpenedScene::Components(_, session)) =
            empty.create_sibling("Room 3.scene.json", false)
        else {
            panic!("New Scene creates a sibling");
        };
        assert!(session.scene().actions.is_empty());
    }

    #[test]
    fn new_scene_save_conflict_preserves_scene_and_discard_waits_for_publication() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let old_path = editor.path.clone();
        let original = fs::read(&old_path).unwrap();
        editor.command(Action::CreateCube);
        let id = editor.session.scene().objects[0].id.clone();
        editor.select(Some(id.clone()));
        editor.draft.as_mut().unwrap().name = "Changed name".into();
        assert!(editor.apply());
        let before = editor.session.scene().clone();
        let revision = editor.session.revision();
        let side = folder.path().join("Title.scene.json");
        fs::write(&old_path, b"external current scene edit").unwrap();
        assert!(editor.create_sibling("Title.scene.json", true).is_err());
        assert!(!side.exists());
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.scene(), &before);
        assert!(editor.selection.contains(&id));
        assert_eq!(editor.draft.as_ref().unwrap().name, "Changed name");
        assert!(editor.session.is_dirty());

        fs::write(&side, b"other creator's scene").unwrap();
        assert!(editor.create_sibling("Title.scene.json", false).is_err());
        assert_eq!(fs::read(&side).unwrap(), b"other creator's scene");
        assert_eq!(editor.session.scene(), &before);
        assert!(editor.session.is_dirty());
        assert!(matches!(
            editor.create_sibling("Discard Target.scene.json", false),
            Ok(OpenedScene::Components(_, _))
        ));
        assert_eq!(fs::read(&old_path).unwrap(), b"external current scene edit");

        fs::write(&old_path, original).unwrap();
        assert!(matches!(
            editor.create_sibling("Save Target.scene.json", true),
            Ok(OpenedScene::Components(_, _))
        ));
        let saved = ComponentSession::open(old_path).unwrap();
        assert_eq!(saved.scene().objects[0].name, "Changed name");
    }

    #[test]
    fn save_as_keeps_current_edits_in_a_clean_independent_sibling() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let original_bytes = fs::read(&editor.path).unwrap();
        editor.command(Action::CreateCube);
        let id = editor.session.scene().objects[0].id.clone();
        editor.select(Some(id.clone()));
        editor.draft.as_mut().unwrap().name = "Changed name".into();
        assert!(editor.apply());

        let mut expected = editor.session.scene().clone();
        let revision = editor.session.revision();
        let filename = "Scene Copy – 夜.scene.json";
        let Ok(OpenedScene::Components(path, mut saved)) = editor.save_variant(filename) else {
            panic!("Save As should open the saved sibling");
        };
        assert_eq!(path, folder.path().canonicalize().unwrap().join(filename));
        assert_ne!(saved.scene().id, expected.id);
        expected.id.clone_from(&saved.scene().id);
        expected.objects[0].name = "Changed name".into();
        assert_eq!(saved.scene(), &expected);
        // Save Scene As copies the look; only a new scene gets the new one.
        assert_eq!(saved.scene().display, rot_scene::DisplayProfile::LegacySdr);
        assert!(saved.scene().sky.is_none() && saved.scene().post_process.is_none());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &expected);
        assert_eq!(saved.revision(), 0);
        assert!(!saved.is_dirty());
        assert!(matches!(saved.undo(0), Err(rot_scene::SceneError::NoUndo)));
        assert_eq!(fs::read(&editor.path).unwrap(), original_bytes);
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.selection.contains(&id));
        assert!(editor.session.is_dirty());
    }

    #[test]
    fn save_as_refusal_keeps_the_scene_and_original_history() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor = workspace(folder.path());
        let original_bytes = fs::read(&editor.path).unwrap();
        editor.command(Action::CreateCube);
        let id = editor.session.scene().objects[0].id.clone();
        editor.select(Some(id.clone()));
        editor.draft.as_mut().unwrap().name = "Changed name".into();
        assert!(editor.apply());
        let revision = editor.session.revision();
        let before = editor.session.scene().clone();
        let occupied = folder.path().join("Occupied.scene.json");
        fs::write(&occupied, b"competing scene").unwrap();
        assert!(editor.save_variant("Occupied.scene.json").is_err());
        assert_eq!(fs::read(occupied).unwrap(), b"competing scene");

        assert!(editor.save_variant("nested/Invalid.scene.json").is_err());
        assert!(!folder.path().join("Invalid.scene.json").exists());
        assert_eq!(editor.session.scene(), &before);
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.selection.contains(&id));
        assert_eq!(editor.session.scene().objects[0].name, "Changed name");
        assert_eq!(fs::read(&editor.path).unwrap(), original_bytes);
        #[cfg(unix)]
        assert!(!editor.revoke_ai_connection);
        editor.session.undo(revision).unwrap();
        assert_eq!(editor.session.scene().objects[0].name, "Cube");
    }

    #[cfg(unix)]
    #[test]
    fn new_scene_staging_cannot_overwrite_a_racing_file_or_retarget_a_project() {
        use super::super::super::project_startup::ProjectDirectory;
        use std::os::unix::fs::symlink;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("Project");
        fs::create_dir(&root).unwrap();
        let editor = workspace(&root);
        let scene = editor.session.scene();
        let project = ProjectDirectory::capture(&root).unwrap();
        let target = root.join("Title.scene.json");
        let staged = project.prepare_scene("Title.scene.json", scene).unwrap();
        assert!(!target.exists());
        fs::write(&target, b"winning publication").unwrap();
        assert!(staged.publish().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"winning publication");

        let link = root.join("Alias.scene.json");
        symlink(&target, &link).unwrap();
        assert!(project.prepare_scene("Alias.scene.json", scene).is_err());
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

        let staged = project.prepare_scene("Late.scene.json", scene).unwrap();
        let moved = folder.path().join("Moved Project");
        fs::rename(&root, &moved).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(staged.publish().is_err());
        assert!(!root.join("Late.scene.json").exists());
        assert!(!moved.join("Late.scene.json").exists());
    }
}

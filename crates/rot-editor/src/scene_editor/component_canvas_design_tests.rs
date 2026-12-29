use super::*;

const SCREEN: Vec2 = egui::vec2(960.0, 600.0);

struct Game {
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
    _project: tempfile::TempDir,
}

impl Game {
    fn new() -> Self {
        Self::with_scene(|_| {})
    }

    /// The Edit Canvas sample after `edit` changes its scene.
    fn with_scene(edit: impl FnOnce(&mut rot_scene::component_scene::ComponentScene)) -> Self {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let tmp = repo.join("target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let project = tempfile::tempdir_in(tmp).unwrap();
        let path = project.path().join("arrange-hud.scene.json");
        let bytes =
            include_bytes!("../../../../examples/content/canvas-design/arrange-hud.scene.json");
        let mut scene = rot_scene::component_scene::ComponentScene::read_json(&bytes[..]).unwrap();
        edit(&mut scene);
        let mut edited = Vec::new();
        scene.write_json(&mut edited).unwrap();
        std::fs::write(&path, edited).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.workspace.prefs.game_size = GameViewSize::aspect(GameAspect::Ratio4x3);
        editor.game_view.canvas_design.active = true;
        let mut game = Self {
            editor,
            ctx: Default::default(),
            time: 0.0,
            _project: project,
        };
        game.frame(vec![]);
        game.frame(vec![]);
        game
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.frame_with(events, |editor, ui| {
            editor.game_viewport(ui, false);
        });
    }

    fn frame_with(
        &mut self,
        events: Vec<egui::Event>,
        mut render: impl FnMut(&mut ComponentWorkspace, &mut egui::Ui),
    ) {
        self.time += 0.05;
        self.ctx
            .run_ui(
                egui::RawInput {
                    focused: true,
                    time: Some(self.time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
                    events,
                    ..Default::default()
                },
                |ui| render(&mut self.editor, ui),
            )
            .textures_delta
            .clear();
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.frame(key_events(key, modifiers));
    }

    fn history_key(&mut self, modifiers: egui::Modifiers) {
        assert!(self.editor.game_view.canvas_has_focus(&self.ctx));
        self.frame_with(key_events(egui::Key::Z, modifiers), |editor, ui| {
            editor.show_workspace(ui, false);
        });
    }

    fn object(&self, id: &str) -> usize {
        self.editor
            .session
            .scene()
            .objects
            .iter()
            .position(|object| object.id == id)
            .unwrap()
    }

    fn row(&self, id: &str) -> &CanvasRowGeometry {
        self.editor
            .game_view
            .canvas_design
            .geometry
            .row(self.object(id))
            .unwrap()
    }

    fn rect(&self, id: &str) -> UiRect {
        rect_component(&self.editor.session.scene().objects[self.object(id)])
            .unwrap()
            .1
            .clone()
    }

    fn history(&self) -> (usize, usize) {
        self.editor.session.history_position()
    }
}

fn key_events(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
    ]
}

fn close(value: f32, expected: f32) {
    assert!((value - expected).abs() < 0.01, "{value} != {expected}");
}

#[test]
fn game_canvas_moves_parent_and_resizes_stretched_edge_in_one_edit_each() {
    let mut game = Game::new();
    let original = game.rect("status-card");
    let card = game.row("status-card").rect;
    let child = game.row("status-label").rect;
    let scale = game.row("status-card").scale;
    assert!((scale - 1.0).abs() > 0.1);
    let start = egui::pos2(card.right() - 20.0, card.center().y);
    let delta = egui::vec2(20.0, -12.0) * scale;
    game.button(start, true);
    assert_eq!(
        game.editor.canvas_selection(),
        Some(game.object("status-card"))
    );
    game.frame(vec![egui::Event::PointerMoved(start + delta)]);
    close(game.row("status-card").rect.left(), card.left() + delta.x);
    close(game.row("status-label").rect.top(), child.top() + delta.y);
    assert_eq!(game.rect("status-card"), original);
    assert_eq!(game.history(), (0, 0));
    game.button(start + delta, false);
    let moved = game.rect("status-card");
    for (i, amount) in [20.0, 12.0].into_iter().enumerate() {
        close(moved.offset_min[i], original.offset_min[i] + amount);
        close(moved.offset_max[i], original.offset_max[i] + amount);
    }
    assert_eq!(moved.anchor_min, original.anchor_min);
    assert_eq!(moved.anchor_max, original.anchor_max);
    assert_eq!(game.history(), (1, 1));
    game.editor.command(Action::Undo);
    assert_eq!(game.rect("status-card"), original);
    game.editor.command(Action::Redo);
    assert_eq!(game.rect("status-card"), moved);

    game.key(egui::Key::ArrowLeft, egui::Modifiers::NONE);
    close(
        game.rect("status-card").offset_min[0],
        moved.offset_min[0] - 1.0,
    );
    game.key(egui::Key::ArrowUp, egui::Modifiers::SHIFT);
    close(
        game.rect("status-card").offset_min[1],
        moved.offset_min[1] + 10.0,
    );
    assert_eq!(game.history(), (3, 3));

    game.editor.workspace.prefs.game_size = GameViewSize::aspect(GameAspect::Ratio16x9);
    game.editor.select(Some("action-bar".into()));
    game.frame(vec![]);
    let bar = game.row("action-bar").rect;
    let scale = game.row("action-bar").scale;
    let start = bar.right_center();
    let end = start - egui::vec2(32.0 * scale, 0.0);
    let original = game.rect("action-bar");
    game.button(start, true);
    game.frame(vec![egui::Event::PointerMoved(end)]);
    close(game.row("action-bar").rect.right(), end.x);
    assert_eq!(game.rect("action-bar"), original);
    game.button(end, false);
    let resized = game.rect("action-bar");
    close(resized.offset_max[0], original.offset_max[0] - 32.0);
    assert_eq!(resized.offset_min, original.offset_min);
    assert_eq!(resized.offset_max[1], original.offset_max[1]);
    assert_eq!(resized.anchor_min, original.anchor_min);
    assert_eq!(resized.anchor_max, original.anchor_max);
    assert_eq!(game.history(), (4, 4));
}

#[test]
fn game_canvas_cancels_escape_aspect_focus_and_stale_drags_and_respects_clips() {
    let mut game = Game::new();
    let card = game.row("status-card").rect;
    let start = egui::pos2(card.right() - 20.0, card.center().y);
    let end = start + egui::vec2(28.0, 12.0);
    let original = game.rect("status-card");

    game.button(start, true);
    game.frame(vec![egui::Event::PointerMoved(end)]);
    game.key(egui::Key::Escape, egui::Modifiers::NONE);
    game.button(end, false);
    assert_eq!(game.rect("status-card"), original);
    assert!(game.editor.game_view.canvas_design.active);
    assert_eq!(game.history(), (0, 0));

    game.button(start, true);
    game.frame(vec![egui::Event::WindowFocused(false)]);
    game.button(end, false);
    assert_eq!(game.history(), (0, 0));

    game.button(start, true);
    game.editor.workspace.prefs.game_size = GameViewSize::aspect(GameAspect::Ratio16x9);
    game.button(end, false);
    assert_eq!(game.rect("status-card"), original);
    assert_eq!(game.history(), (0, 0));

    game.editor.workspace.prefs.game_size = GameViewSize::aspect(GameAspect::Ratio4x3);
    game.frame(vec![]);
    game.button(start, true);
    let mut camera = game.editor.session.scene().objects[0].clone();
    camera.name = "New Camera".into();
    game.editor.session.put_object(0, camera).unwrap();
    game.editor.refresh();
    game.button(end, false);
    assert_eq!(game.rect("status-card"), original);
    assert_eq!(game.history(), (1, 1));

    let letterbox = egui::pos2(game.row("status-card").clip.left() - 5.0, start.y);
    game.button(letterbox, true);
    game.button(letterbox, false);
    assert_eq!(
        game.editor.canvas_selection(),
        Some(game.object("status-card"))
    );

    let chip = game.row("driven-chip");
    let chip_point = chip.rect.intersect(chip.clip).center();
    let group = Some(game.object("action-group"));
    assert_eq!(chip.layout_parent, group);
    assert_eq!(
        game.editor.canvas_layout_parent(game.object("driven-chip")),
        group
    );
    game.button(chip_point, true);
    assert_eq!(
        game.editor.canvas_selection(),
        Some(game.object("driven-chip"))
    );
    game.button(chip_point + egui::vec2(36.0, 16.0), false);
    game.key(egui::Key::ArrowUp, egui::Modifiers::SHIFT);
    assert_eq!(game.history(), (1, 1));

    game.editor.select(Some("action-group".into()));
    assert!(!game.row("action-group").pickable);
    assert!(game.row("action-group").rect.is_positive());
    // The painted chip remains pickable above the selected empty group.
    game.button(chip_point, true);
    game.button(chip_point, false);
    assert_eq!(
        game.editor.canvas_selection(),
        Some(game.object("driven-chip"))
    );
    assert_eq!(game.history(), (1, 1));
}

#[test]
fn game_canvas_moves_selected_empty_rect_and_protects_inherited_locks() {
    let mut game = Game::new();
    let group = game.row("action-group").rect;
    let chip = game.row("driven-chip").rect;
    let blank = egui::pos2((group.right() + chip.right()) * 0.5, group.center().y);
    game.editor.select(Some("action-group".into()));
    let original = game.rect("action-group");
    let scale = game.row("action-group").scale;
    let end = blank + egui::vec2(12.0 * scale, 0.0);
    game.button(blank, true);
    game.frame(vec![egui::Event::PointerMoved(end)]);
    close(
        game.row("action-group").rect.left(),
        group.left() + 12.0 * scale,
    );
    close(
        game.row("driven-chip").rect.left(),
        chip.left() + 12.0 * scale,
    );
    game.button(end, false);
    let moved = game.rect("action-group");
    close(moved.offset_min[0], original.offset_min[0] + 12.0);
    assert_eq!(game.history(), (1, 1));

    game.editor
        .set_view_flag(Flag::Locked, true, vec!["mission-canvas".into()]);
    game.button(end, true);
    game.button(end + egui::vec2(20.0, -10.0), false);
    game.key(egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert_eq!(game.rect("action-group"), moved);
    assert_eq!(game.history(), (1, 1));

    game.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!game.editor.game_view.canvas_design.active);
}

#[test]
fn canvas_corner_clamps_in_resolved_space_and_screen_top_changes_max_y() {
    let rect = UiRect::anchored([0.0, 1.0], [1.0, 1.0], [10.0, -50.0], [-10.0, -20.0]);
    let size = egui::vec2(180.0, 30.0);
    let shrunk = edited(&rect, size, Handle::RESIZE[1], [-999.0, -999.0]);
    assert_eq!(shrunk.anchor_max, rect.anchor_max);
    assert_eq!(shrunk.offset_min, rect.offset_min);
    assert_eq!(shrunk.offset_max, [-189.0, -49.0]);
    let expanded = edited(&rect, size, Handle::RESIZE[0], [-5.0, 7.0]);
    assert_eq!(expanded.offset_min, [5.0, -50.0]);
    assert_eq!(expanded.offset_max, [-10.0, -13.0]);
}

#[test]
fn game_canvas_focus_keeps_shared_undo_and_redo_shortcuts() {
    let mut game = Game::new();
    let card = game.row("status-card").rect;
    let start = egui::pos2(card.right() - 20.0, card.center().y);
    let original = game.rect("status-card");
    game.button(start, true);
    game.button(start + egui::vec2(22.0, 8.0), false);
    let moved = game.rect("status-card");
    assert_ne!(moved, original);
    assert_eq!(game.history(), (1, 1));

    game.history_key(egui::Modifiers::CTRL);
    assert_eq!(game.history(), (0, 1));
    assert_eq!(game.rect("status-card"), original);

    game.editor.game_view.canvas_design.focus_on_open = true;
    game.frame(vec![]);
    game.history_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
    assert_eq!(game.history(), (1, 1));
    assert_eq!(game.rect("status-card"), moved);
}

/// P5B-157: a canvas under a plain, moved parent. Edit Canvas picks and
/// moves its rows and sees its Layout Groups, a new control goes under the
/// selected canvas, and a new canvas still goes at the top level.
#[test]
fn a_canvas_under_a_plain_parent_is_edited_and_takes_new_controls() {
    let mut game = Game::with_scene(|scene| {
        let mut holder = scene.objects[0].clone();
        holder.id = "hud-holder".into();
        holder.name = "HUD Holder".into();
        holder.components.clear();
        holder.transform.translation = [12.0, -4.0, 3.0];
        holder.transform.scale = [2.0; 3];
        scene.objects.insert(1, holder);
        scene.objects[2].parent = Some("hud-holder".into());
        scene.validate().unwrap();
    });
    assert_eq!(
        game.editor.canvas_layout_parent(game.object("driven-chip")),
        Some(game.object("action-group"))
    );
    assert_eq!(
        game.row("driven-chip").layout_parent,
        Some(game.object("action-group"))
    );
    let original = game.rect("status-card");
    let card = game.row("status-card").rect;
    let scale = game.row("status-card").scale;
    let start = egui::pos2(card.right() - 20.0, card.center().y);
    let delta = egui::vec2(20.0, -12.0) * scale;
    game.button(start, true);
    assert_eq!(
        game.editor.canvas_selection(),
        Some(game.object("status-card"))
    );
    game.frame(vec![egui::Event::PointerMoved(start + delta)]);
    game.button(start + delta, false);
    let moved = game.rect("status-card");
    close(moved.offset_min[0], original.offset_min[0] + 20.0);
    close(moved.offset_min[1], original.offset_min[1] + 12.0);
    assert_eq!(game.history(), (1, 1));

    let count = game.editor.session.scene().objects.len();
    game.editor.select(Some("mission-canvas".into()));
    game.editor.command(Action::CreateUiText);
    let objects = &game.editor.session.scene().objects;
    assert_eq!(objects.len(), count + 1, "no second canvas is made");
    assert_eq!(objects[count].parent.as_deref(), Some("mission-canvas"));

    game.editor.select(Some("status-label".into()));
    game.editor.command(Action::CreateCanvas);
    let objects = &game.editor.session.scene().objects;
    assert_eq!(objects.len(), count + 2);
    assert_eq!(objects[count + 1].parent, None, "a new canvas is top-level");

    // Switching the holder off hides the canvas from Edit Canvas.
    let mut holder = game.editor.session.scene().objects[game.object("hud-holder")].clone();
    holder.enabled = false;
    game.editor
        .session
        .put_object(game.editor.session.revision(), holder)
        .unwrap();
    game.editor.select(None);
    game.frame(vec![]);
    game.frame(vec![]);
    assert_eq!(
        game.editor.canvas_layout_parent(game.object("driven-chip")),
        None
    );
    assert!(game
        .editor
        .game_view
        .canvas_design
        .geometry
        .row(game.object("status-card"))
        .is_none());
}

/// A canvas in the world is made on the selected object, takes new controls,
/// and is shown and arranged by itself, at its own shape, while it or what is
/// on it is selected.
#[test]
fn a_canvas_in_the_world_is_made_on_an_object_and_edited_flat() {
    let mut game = Game::with_scene(|scene| {
        let mut door = scene.objects[0].clone();
        door.id = "door".into();
        door.name = "Door".into();
        door.parent = None;
        door.components.clear();
        scene.objects.push(door);
        scene.validate().unwrap();
    });
    game.editor.select(Some("door".into()));
    game.editor.command(Action::CreateWorldCanvas);
    let made = |game: &Game| game.editor.session.scene().objects.last().unwrap().clone();
    let panel = made(&game);
    assert_eq!(panel.parent.as_deref(), Some("door"));
    let Component::UiCanvas(canvas) = &panel.components[0].kind else {
        panic!("{panel:?}")
    };
    assert!(canvas.world.is_some());
    game.editor.command(Action::CreateUiImage);
    let image = made(&game);
    assert_eq!(image.parent.as_deref(), Some(panel.id.as_str()));
    game.frame(vec![]);
    game.frame(vec![]);

    let shown = game.editor.game_view.picture.unwrap();
    let row = game.row(&image.id);
    // 1.6 by 0.9 metres in a 4 by 3 picture: its width is the limit.
    let height = shown.width() * 0.9 / 1.6;
    assert!(
        (row.scale - height / 360.0).abs() < 0.01,
        "{} {height}",
        row.scale
    );
    close(row.rect.center().x, shown.center().x);
    let hud = game.object("status-card");
    let geometry = &game.editor.game_view.canvas_design.geometry;
    assert!(geometry.row(hud).is_none(), "the screen's canvas is away");

    let (start, scale) = (row.rect.center(), row.scale);
    let original = game.rect(&image.id);
    game.button(start, true);
    let there = start + egui::vec2(30.0, 0.0) * scale;
    game.frame(vec![egui::Event::PointerMoved(there)]);
    game.button(there, false);
    close(
        game.rect(&image.id).offset_min[0],
        original.offset_min[0] + 30.0,
    );

    game.editor.select(Some("status-card".into()));
    game.frame(vec![]);
    game.frame(vec![]);
    assert!(game.row("status-card").rect.is_positive());
}

/// Edit Canvas shows a followed element where it is authored and says what
/// it follows; out of Edit Canvas the Game view has it over the object.
#[test]
fn a_followed_element_stays_at_its_authored_place_with_a_note() {
    fn has_note(shape: &egui::Shape, note: &str) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_note(shape, note)),
            egui::Shape::Text(text) => text.galley.job.text == note,
            _ => false,
        }
    }
    let mut owner = String::new();
    let mut plain = Game::new();
    let mut game = Game::with_scene(|scene| {
        let target = scene.objects[0].clone();
        let canvas = scene
            .objects
            .iter()
            .find(|object| {
                let mut parts = object.components.iter();
                parts.any(|part| matches!(part.kind, Component::UiCanvas(_)))
            })
            .unwrap()
            .id
            .clone();
        let mut cart = target;
        cart.id = "followed-cart".into();
        cart.name = "Cart".into();
        cart.parent = None;
        cart.components.clear();
        scene.objects.push(cart);
        let object = scene
            .objects
            .iter_mut()
            .find(|object| object.parent.as_ref() == Some(&canvas))
            .unwrap();
        owner = object.id.clone();
        for part in &mut object.components {
            if let Component::UiRect(rect) = &mut part.kind {
                rect.follow = Some(rot_scene::game_ui::follow::UiFollow::new("followed-cart"));
            }
        }
    });
    let authored = plain.row(&owner).rect;
    assert_eq!(game.row(&owner).rect, authored);
    let note = Text::UiFollowNote.plain().replace("{name}", "Cart");
    let shows = |game: &mut Game| {
        let mut output = game.ctx.clone().run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
                ..Default::default()
            },
            |ui| {
                game.editor.game_viewport(ui, false);
            },
        );
        output.textures_delta.clear();
        let mut shapes = output.shapes.iter();
        shapes.any(|clipped| has_note(&clipped.shape, &note))
    };
    assert!(shows(&mut game));
    assert!(!shows(&mut plain));
}

#[path = "component_canvas_safe_area_tests.rs"]
mod safe_area;

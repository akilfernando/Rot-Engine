use super::*;
use rot_assets::rig2d::RigBrushMode;

/// A cross 60 by 60: a body with two arms, on see-through ground.
fn cross() -> Picture {
    picture(60, 60, |x, y| {
        (20..40).contains(&x) || (20..36).contains(&y)
    })
}

fn picture(width: u32, height: u32, solid: impl Fn(u32, u32) -> bool) -> Picture {
    let rgba = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| [200, 100, 50, if solid(x, y) { 255 } else { 0 }])
        .collect();
    Picture {
        sheet: [width, height],
        rect: [0, 0, width, height],
        rgba: Arc::new(rgba),
    }
}

fn drag(draft: &mut Draft, from: [f32; 2], to: [f32; 2]) {
    draft.press(from, 3.0, false);
    pull(draft, from, to);
}

/// Shift-drag: a new bone wherever it starts.
fn draw(draft: &mut Draft, from: [f32; 2], to: [f32; 2]) {
    draft.press(from, 3.0, true);
    pull(draft, from, to);
}

fn pull(draft: &mut Draft, from: [f32; 2], to: [f32; 2]) {
    draft
        .drag([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0], 3.0)
        .unwrap();
    draft.drag(to, 3.0).unwrap();
    draft.release();
}

/// A body bone and an arm of two bones, drawn with the pointer.
fn drawn() -> Draft {
    let mut draft = Draft::open(cross(), None).unwrap();
    drag(&mut draft, [30.0, 55.0], [30.0, 28.0]);
    draw(&mut draft, [31.0, 28.5], [45.0, 28.0]);
    draw(&mut draft, [45.0, 28.0], [58.0, 28.0]);
    draft
}

fn names(draft: &Draft) -> Vec<(&str, Option<&str>)> {
    (draft.rig().bones.iter())
        .map(|bone| (bone.name.as_str(), bone.parent.as_deref()))
        .collect()
}

#[test]
fn dragging_places_bones_moves_them_and_each_drag_is_one_undo_step() {
    let mut draft = Draft::open(cross(), None).unwrap();
    assert!(draft.changed(), "a new rig is not saved yet");
    assert!(draft.rig().bones.is_empty());
    drag(&mut draft, [30.0, 55.0], [30.0, 28.0]);
    assert_eq!(draft.selected, Some(0));
    assert!(draft
        .rig()
        .weights
        .iter()
        .all(|shares| shares == &[(0, 1.0)]));
    // Pressing on a tip moves it, so an arm starts beside the tip and snaps.
    draft.selected = None;
    assert_eq!(draft.at([30.0, 28.0], 3.0), Grab::Tip(0));
    draft.press([34.0, 28.0], 3.0, false);
    draft.drag([45.0, 28.0], 3.0).unwrap();
    draft.release();
    let rig = draft.rig();
    assert_eq!(rig.bones[1].from, [30.0, 28.0]);
    assert_eq!(
        names(&draft),
        [("Bone 1", None), ("Bone 2", Some("Bone 1"))]
    );
    assert!(draft.worked_out());
    let mut fresh = rig.clone();
    fresh.set_weights();
    assert_eq!(fresh.weights, rig.weights, "weights follow the new bone");

    // The shared joint moves both; a whole bone takes those on it along.
    drag(&mut draft, [30.0, 28.0], [28.0, 30.0]);
    let bones = &draft.rig().bones;
    assert_eq!((bones[0].to, bones[1].from), ([28.0, 30.0], [28.0, 30.0]));
    draft.selected = None;
    drag(&mut draft, [29.0, 42.5], [32.0, 42.5]);
    let bones = &draft.rig().bones;
    assert_eq!((bones[0].from, bones[1].from), ([33.0, 55.0], [31.0, 30.0]));
    assert_eq!(bones[1].to, [48.0, 28.0]);
    // Nothing leaves the picture.
    drag(&mut draft, [48.0, 28.0], [90.0, -40.0]);
    assert_eq!(draft.rig().bones[1].to, [60.0, 0.0]);
    draft.rig().validate().unwrap();

    for _ in 0..5 {
        assert!(draft.can_undo());
        draft.undo();
    }
    assert!(!draft.can_undo() && draft.rig().bones.is_empty());
    for _ in 0..5 {
        draft.redo();
    }
    assert!(!draft.can_redo());
    assert_eq!(draft.rig().bones[1].to, [60.0, 0.0]);
    // A press that moves nothing is not a step.
    draft.press([5.0, 5.0], 3.0, false);
    draft.release();
    draft.undo();
    assert_eq!(draft.rig().bones[1].to, [48.0, 28.0]);
}

#[test]
fn rename_parent_order_and_delete_are_steps_that_undo_takes_back() {
    let mut draft = drawn();
    assert_eq!(draft.rig().bones.len(), 3);
    let start = draft.rig().clone();
    assert!(draft.rename(1, " Arm "));
    assert!(!draft.rename(2, "Arm"), "names are unique");
    assert!(!draft.rename(2, "  "));
    assert_eq!(draft.rig().bones[2].parent.as_deref(), Some("Arm"));
    // A bone cannot be on itself or on a bone below it.
    assert_eq!(draft.parents_for(0), Vec::<usize>::new());
    draft.set_parent(0, Some(2));
    assert_eq!(draft.rig().bones[0].parent, None);
    draft.set_parent(2, Some(0));
    draft.set_order(2, 4);
    draft.remove(1);
    let rig = draft.rig();
    rig.validate().unwrap();
    assert_eq!(
        names(&draft),
        [("Bone 1", None), ("Bone 3", Some("Bone 1"))]
    );
    assert_eq!((draft.was(), rig.bones[1].order), (&[None, None][..], 4));
    for _ in 0..4 {
        draft.undo();
    }
    assert_eq!(draft.rig(), &start);
    // Opened again, each bone knows which one it was.
    let mut draft = Draft::open(cross(), Some(start)).unwrap();
    assert!(!draft.changed() && draft.worked_out());
    draft.remove(1);
    assert_eq!(draft.was(), [Some(0), Some(2)]);
    assert!(draft.changed());
    draft.undo();
    assert!(!draft.changed());
}

#[test]
fn a_brush_stroke_is_one_step_and_painted_weights_stay_until_worked_out_again() {
    let mut draft = drawn();
    let before = draft.rig().weights.clone();
    let brush = RigBrush {
        bone: 0,
        mode: RigBrushMode::Add,
        center: [56.0, 28.0],
        radius: 10.0,
        strength: 0.5,
    };
    for _ in 0..3 {
        draft.paint(&brush);
    }
    draft.release();
    assert!(!draft.worked_out());
    let painted = draft.rig().weights.clone();
    assert_ne!(painted, before);
    draft.rig().validate().unwrap();
    // Moving a bone keeps them.
    drag(&mut draft, [58.0, 28.0], [58.0, 30.0]);
    assert_eq!(draft.rig().weights, painted);
    draft.undo();
    draft.undo();
    assert_eq!(draft.rig().weights, before);
    draft.redo();
    draft.work_out_weights();
    assert!(draft.worked_out());
    assert_eq!(draft.rig().weights, before);
}

#[test]
fn the_test_pose_turns_bones_with_those_on_them_and_saves_nothing() {
    let mut draft = drawn();
    let rig = draft.rig().clone();
    // The upper arm to point down; the forearm goes along.
    draft.press_pose([38.0, 28.0], 3.0);
    assert_eq!(draft.selected, Some(1));
    draft.drag_pose([30.0, 60.0]);
    let bones = draft.posed_bones();
    let near = |a: [f32; 2], b: [f32; 2]| assert!(apart(a, b) < 1e-3, "{a:?} {b:?}");
    near(bones[1].0, [30.0, 28.0]);
    near(bones[1].1, [30.0, 43.0]);
    near(bones[2].1, [30.0, 56.0]);
    // The hand's points went with it, the body's stayed.
    let posed = draft.posed_points();
    for (index, point) in rig.points.iter().enumerate() {
        if rig.weights[index] == [(2, 1.0)] {
            near(
                posed[index],
                [30.0 + 28.0 - point[1], 28.0 + point[0] - 30.0],
            );
        }
        if rig.weights[index] == [(0, 1.0)] {
            assert_eq!(posed[index], *point);
        }
    }
    assert_eq!(draft.rig(), &rig);
    draft.turns.fill(0.0);
    assert_eq!(draft.posed_points(), rig.points);
}

#[test]
fn a_changed_picture_keeps_the_bones_and_makes_a_new_mesh_on_request() {
    let mut draft = drawn();
    let settings = draft.rig().settings;
    let old = draft.rig().clone();
    // The same drawing at twice the size.
    draft.picture = picture(120, 120, |x, y| {
        (40..80).contains(&x) || (40..72).contains(&y)
    });
    assert!(draft.picture_changed());
    assert_eq!(draft.rig(), &old);
    draft.make_mesh(settings).unwrap();
    assert!(!draft.picture_changed());
    assert_eq!(draft.rig().picture, [120, 120]);
    assert_eq!(draft.rig().bones[2].to, [116.0, 56.0]);
    draft.rig().validate().unwrap();
    // One that cannot have a mesh changes nothing and says why.
    let good = draft.rig().clone();
    draft.picture = picture(120, 120, |_, _| false);
    let error = draft.make_mesh(settings).unwrap_err();
    assert_eq!(error, "Every pixel of the frame is see-through.");
    assert_eq!(draft.rig(), &good);
    draft.undo();
    assert_eq!(draft.rig(), &old);
    assert!(Draft::open(picture(4, 4, |_, _| false), None).is_err());
}

#[test]
fn a_frame_is_cut_from_its_sheet() {
    let mip = |width: u32, height: u32| rot_assets::TextureMip {
        width,
        height,
        bytes: (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 0, 255]))
            .collect(),
    };
    let texture = |width, height| Texture {
        width,
        height,
        mips: vec![mip(width, height)],
        format: TextureFormat::Rgba8Srgb,
        role: rot_assets::TextureRole::BaseColor,
        sampling: Default::default(),
    };
    let grid = SpriteRenderer {
        columns: 3,
        rows: 2,
        frame: 4,
        ..SpriteRenderer::default()
    };
    let picture = Picture::of(&grid, &texture(10, 8)).unwrap();
    assert_eq!((picture.sheet, picture.rect), ([10, 8], [3, 4, 3, 4]));
    assert_eq!(picture.rgba[..4], [3, 4, 0, 255]);
    assert_eq!(picture.rgba.len(), 3 * 4 * 4);
    // Cut frames are measured in the sheet the import made smaller.
    let cut = SpriteRenderer {
        sheet_size: [40, 32],
        frames: vec![rot_scene::sprite::SheetFrame::new([20, 8, 8, 12])],
        ..SpriteRenderer::default()
    };
    let picture = Picture::of(&cut, &texture(10, 8)).unwrap();
    assert_eq!((picture.sheet, picture.size()), ([40, 32], [8, 12]));
    assert_eq!(picture.rgba[..4], [5, 2, 0, 255]);
    let packed = Texture {
        format: TextureFormat::Bc3Srgb,
        ..texture(8, 8)
    };
    assert!(Picture::of(&cut, &packed).is_err());
}

//! What a prefab refresh leaves unsaved, told apart from the creator's edits.
use super::*;
use crate::{Scene, Session};

fn source(y: f32) -> (PrefabSource, String) {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[1].parent = Some("left".into());
    scene.objects[1].transform.translation[1] = y;
    let source = PrefabSource::from_selection(&scene, "left").unwrap();
    let hash = source.content_hash().unwrap();
    (source, hash)
}

/// A saved scene with one copy of the prefab, opened again.
fn opened() -> (tempfile::TempDir, PathBuf, ComponentSession) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("yard.scene.json");
    let (prefab, hash) = source(1.0);
    let empty = ComponentScene::from_legacy(&Session::new(Scene::empty("yard")).unwrap()).unwrap();
    let mut session = ComponentSession::new(empty).unwrap();
    let pose = Transform::default();
    session
        .place_prefab(0, "lamp".into(), hash, &prefab, "copy", pose, None)
        .unwrap();
    session
        .set_unique_material(1, "paint", OpaqueMaterial::default(), "copy", &{
            session.scene().objects[0].components[0].id.clone()
        })
        .unwrap();
    session.save(&path).unwrap();
    let session = ComponentSession::open(&path).unwrap();
    (folder, path, session)
}

fn refresh(session: &mut ComponentSession, y: f32) {
    let (prefab, hash) = source(y);
    session
        .refresh_prefab(session.revision(), "lamp", &hash, &prefab)
        .unwrap();
}

fn rename(session: &mut ComponentSession, name: &str) {
    let mut object = session.scene().objects[0].clone();
    object.name = name.into();
    session.put_object(session.revision(), object).unwrap();
}

#[test]
fn only_a_changed_copy_leaves_an_unedited_scene_to_be_saved() {
    let (_folder, _path, mut session) = opened();
    refresh(&mut session, 1.0);
    assert!(!session.is_dirty(), "an unchanged prefab");

    // A prefab with another root does not fit the copy.
    let mut other = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    other.objects.truncate(1);
    other.objects[0].id = "elsewhere".into();
    let other = PrefabSource::from_selection(&other, "elsewhere").unwrap();
    let hash = other.content_hash().unwrap();
    assert!(session
        .refresh_prefab(session.revision(), "lamp", &hash, &other)
        .is_err());
    assert!(!session.is_dirty() && !session.only_refreshed(), "refused");

    for y in [2.0, 3.0] {
        let pin = session.pin_opened().expect("still without edits");
        refresh(&mut session, y);
        session.keep_opened(pin);
        assert!(session.is_dirty() && session.only_refreshed());
        assert!(session.saved_pin().is_none());
        assert!(session.file_pin().is_some());
        assert_eq!(session.history_position(), (0, 0));
    }
}

#[test]
fn an_edit_after_a_refresh_is_the_creators_until_it_is_undone() {
    let (_folder, _path, mut session) = opened();
    refresh(&mut session, 2.0);
    rename(&mut session, "Mine");
    assert!(session.is_dirty() && !session.only_refreshed());
    assert!(session.pin_opened().is_none() && session.file_pin().is_none());
    refresh(&mut session, 3.0);
    assert!(!session.only_refreshed(), "a refresh over an edit");

    let (_folder, _path, mut session) = opened();
    refresh(&mut session, 2.0);
    rename(&mut session, "Mine");
    session.undo(session.revision()).unwrap();
    assert!(session.only_refreshed());
}

#[test]
fn save_clears_the_mark_and_a_failed_save_keeps_it() {
    let (_folder, path, mut session) = opened();
    refresh(&mut session, 2.0);
    let mine = std::fs::read(&path).unwrap();
    std::fs::write(&path, [mine.as_slice(), b"\n"].concat()).unwrap();
    assert!(matches!(session.save(&path), Err(SceneError::Conflict)));
    assert!(session.only_refreshed());

    std::fs::write(&path, mine).unwrap();
    session.save(&path).unwrap();
    assert!(!session.is_dirty() && !session.only_refreshed());
    let reopened = ComponentSession::open(&path).unwrap();
    assert_eq!(reopened.scene(), session.scene());

    // Undo of an edit that was saved is not a refresh.
    rename(&mut session, "Saved");
    session.save(&path).unwrap();
    session.undo(session.revision()).unwrap();
    assert!(session.is_dirty() && !session.only_refreshed());
}

#[test]
fn materials_alone_leave_an_opened_scene_clean() {
    let (_folder, _path, mut session) = opened();
    let red = OpaqueMaterial {
        tint: [1.0, 0.0, 0.0],
        ..OpaqueMaterial::default()
    };
    let pin = session.pin_opened().unwrap();
    session
        .refresh_material(session.revision(), "paint", red)
        .unwrap();
    session.keep_opened(pin);
    assert!(!session.is_dirty());

    // After a prefab they join what is to be saved.
    refresh(&mut session, 2.0);
    let pin = session.pin_opened().unwrap();
    session
        .refresh_material(session.revision(), "paint", OpaqueMaterial::default())
        .unwrap();
    session.keep_opened(pin);
    assert!(session.only_refreshed());
    assert_eq!(session.history_position(), (0, 0));
}

#[test]
fn a_prefab_put_back_leaves_nothing_to_save() {
    let (_folder, _path, mut session) = opened();
    let first = session.shared_scene();
    for y in [2.0, 3.0, 1.0] {
        let pin = session.pin_opened().unwrap();
        refresh(&mut session, y);
        session.keep_opened(pin);
        assert_eq!(session.is_dirty(), y != 1.0);
    }
    assert_eq!(session.scene(), &*first);
    assert!(session.saved_pin().is_some());

    // Over an edit it stays the creator's to save.
    rename(&mut session, "Mine");
    refresh(&mut session, 2.0);
    refresh(&mut session, 1.0);
    assert!(session.is_dirty() && !session.only_refreshed());
}

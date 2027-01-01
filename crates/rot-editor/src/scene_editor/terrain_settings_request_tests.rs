//! `terrain_settings` from the call to the file, the scene and Undo.
use super::super::component_terrain::tests::{create, editor, settle};
use super::*;
use crate::workspace::Action;
use rot_assets::Terrain;
use rot_scene::component_scene::HistoryOrigin;
use serde_json::json;
use std::time::{Duration, Instant};

fn asked(more: Value) -> Result<SettingsRequest, Failure> {
    let mut args = json!({
        "expected_session_token":"t", "expected_revision":"0",
        "expected_asset_revision":"0", "object_id":"ground",
    });
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    request(&args).map(|(object, asked)| {
        assert_eq!(object, "ground");
        asked
    })
}

#[test]
fn terrain_settings_requests_ask_for_one_thing_within_bounds() {
    let all = json!({"size":[512,256.5],"height":80,"columns":513,"rows":257});
    let change = SettingsRequest::Change {
        size: Some([512.0, 256.5]),
        height: Some(80.0),
        columns: Some(513),
        rows: Some(257),
    };
    assert_eq!(asked(all), Ok(change));
    let one = SettingsRequest::Change {
        size: None,
        height: None,
        columns: None,
        rows: Some(2),
    };
    assert_eq!(asked(json!({"rows":2})), Ok(one));
    let meet = asked(json!({"match_edges":true}));
    assert_eq!(meet, Ok(SettingsRequest::Match(None)));
    for (name, side) in [
        ("-X", TerrainSide::West),
        ("+X", TerrainSide::East),
        ("-Z", TerrainSide::North),
        ("+Z", TerrainSide::South),
    ] {
        let wanted = Ok(SettingsRequest::Neighbor(side));
        assert_eq!(asked(json!({"add_neighbor":name})), wanted);
        let wanted = Ok(SettingsRequest::Match(Some(side)));
        assert_eq!(asked(json!({"match_edges":name})), wanted);
    }
    for args in [
        json!({}),
        json!({"match_edges":false}),
        json!({"match_edges":"east"}),
        json!({"match_edges":true,"rows":9}),
        json!({"add_neighbor":"+X","match_edges":true}),
        json!({"add_neighbor":"east"}),
        json!({"add_neighbor":null}),
        json!({"size":[512]}),
        json!({"size":[512,0]}),
        json!({"height":10001}),
        json!({"columns":1}),
        json!({"columns":514}),
        json!({"rows":2.5}),
        json!({"rows":null}),
        json!({"samples":9}),
        json!({"object_id":"","rows":9}),
    ] {
        let refused = asked(args.clone()).expect_err(&args.to_string());
        assert_eq!(refused.0, "invalid_arguments", "{args}: {refused:?}");
    }
}

#[test]
fn terrain_settings_calls_do_what_the_window_does_as_ai_steps() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = eframe::egui::Context::default();
    let mut editor = editor(dir.path());
    create(&mut editor, &ctx);
    let ground = editor.selection.iter().next().unwrap().clone();
    let limit = || Instant::now() + Duration::from_secs(60);
    let call = |editor: &mut ComponentWorkspace, object: &str, more: Value| {
        settle(editor, &ctx);
        let mut args = json!({
            "expected_session_token":"test-token",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
            "object_id":object,
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        let (lease, mut reply, _authority) =
            crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
        editor.dispatch_terrain_job("test-token", &args, lease, "terrain_settings");
        let deadline = limit();
        loop {
            if let Some(answer) = reply() {
                break answer;
            }
            assert!(Instant::now() < deadline, "terrain_settings never answered");
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let file = |name: &str| std::fs::read(dir.path().join("Assets").join(name)).unwrap();
    let check_step = |editor: &ComponentWorkspace, label: &str| {
        let (cursor, _) = editor.session.history_position();
        let step = editor.session.history_action(cursor - 1).unwrap();
        assert_eq!((step.label, step.origin), (Some(label), HistoryOrigin::Ai));
    };

    // What is left out stays: only the length and the samples change.
    let flat = file("Terrain.terrain");
    let more = json!({"size":[64,128],"columns":257,"rows":257});
    let done = call(&mut editor, &ground, more);
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["result"]["source"], "Assets/Terrain.terrain");
    let made = Terrain::parse(&file("Terrain.terrain")).unwrap();
    assert_eq!((made.size, made.height), ([64.0, 128.0], 8.0));
    assert_eq!((made.columns, made.rows), (257, 257));
    assert_eq!(done["result"]["changed"], true, "{done}");
    check_step(&editor, "Change Terrain");

    let count = editor.session.scene().objects.len();
    let done = call(&mut editor, &ground, json!({"add_neighbor":"+Z"}));
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["result"]["source"], "Assets/Terrain 2.terrain");
    let revision = editor.session.revision().to_string();
    assert_eq!(done["result"]["revision"], revision);
    let second = done["result"]["object_id"].as_str().unwrap().to_owned();
    let objects = &editor.session.scene().objects;
    assert_eq!(objects.len(), count + 1);
    let placed = objects.iter().find(|one| one.id == second).unwrap();
    assert_eq!(placed.transform.translation[2], 128.0);
    check_step(&editor, "Add Neighbor");

    // The edges meet already and the settings are those it has: that is no
    // failure, and nothing is written.
    let steps = editor.session.history_position();
    let kept = file("Terrain.terrain");
    for more in [
        json!({"match_edges":true}),
        json!({"match_edges":"+Z"}),
        json!({"height":8}),
    ] {
        let done = call(&mut editor, &ground, more.clone());
        assert_eq!(done["ok"], true, "{more}: {done}");
        assert_eq!(done["result"]["changed"], false, "{more}: {done}");
        assert_eq!(done["result"]["source"], "Assets/Terrain.terrain");
        assert_eq!(editor.asset_import_error, None);
        assert!(file("Terrain.terrain") == kept);
        assert_eq!(editor.session.history_position(), steps);
    }

    // The side is taken now, the ground is higher than that and the samples
    // would change its shape: each is refused and nothing is written.
    for (more, code) in [
        (json!({"add_neighbor":"+Z"}), "terrain_refused"),
        (json!({"rows":129}), "asset_error"),
        (json!({"columns":258,"rows":258}), "asset_error"),
        (json!({"match_edges":"-X"}), "terrain_refused"),
        (json!({"height":0.01}), "asset_error"),
    ] {
        let refused = call(&mut editor, &ground, more.clone());
        assert_eq!(refused["error"]["code"], code, "{more}: {refused}");
    }
    let missing = call(&mut editor, "nothing", json!({"match_edges":true}));
    assert_eq!(missing["error"]["code"], "object_not_found", "{missing}");
    assert_eq!(editor.session.history_position(), steps);
    assert!(file("Terrain.terrain") == kept);
    assert!(editor.terrain_placement.is_none() && editor.terrain_beside.is_none());

    // Raise the second one through its file, then match it.
    let before = file("Terrain 2.terrain");
    let mut raised = Terrain::parse(&before).unwrap();
    raised
        .heights
        .iter_mut()
        .for_each(|height| *height += 9_000);
    rot_assets::publish_project_terrain(
        dir.path(),
        "Assets/Terrain 2.terrain",
        &before,
        &raised.to_bytes().unwrap(),
    )
    .unwrap();
    let done = call(&mut editor, &second, json!({"match_edges":"-Z"}));
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["result"]["changed"], true, "{done}");
    check_step(&editor, "Match Edges");
    // Asked again, it has nothing to do.
    let (steps, met) = (editor.session.history_position(), file("Terrain 2.terrain"));
    let done = call(&mut editor, &second, json!({"match_edges":"-Z"}));
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["result"]["changed"], false, "{done}");
    assert_eq!(editor.session.history_position(), steps);
    assert!(file("Terrain 2.terrain") == met);
    let joined = Terrain::parse(&file("Terrain 2.terrain")).unwrap();
    assert_eq!(joined.heights[..257], made.heights[256 * 257..]);

    for _ in 0..3 {
        settle(&mut editor, &ctx);
        editor.command(Action::Undo);
        assert_eq!(editor.error, None);
    }
    assert_eq!(file("Terrain.terrain"), flat);
    assert_eq!(editor.session.scene().objects.len(), count);
}

use super::*;
use crate::component_scene::ObjectNode;
use crate::timeline::Timeline;

fn key(time: f32, value: TimelineValue, ease: TimelineEase) -> TimelinePropertyKey {
    TimelinePropertyKey {
        time,
        value,
        ease,
        curve: None,
    }
}

fn track(field: &str, keys: Vec<TimelinePropertyKey>) -> TimelinePropertyTrack {
    TimelinePropertyTrack {
        target: "lamp".into(),
        component: "lamp-light".into(),
        field: field.into(),
        keys,
    }
}

fn number(field: KeyableField, track: &TimelinePropertyTrack, time: f32) -> f32 {
    match track.sample(time, field) {
        Some(TimelineValue::Number(value)) => value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn each_value_kind_samples_by_its_ease_and_toggles_and_whole_numbers_step() {
    use TimelineValue::*;
    let intensity = keyable("light", "intensity").unwrap();
    assert_eq!(intensity.kind, FieldKind::Number);
    assert_eq!(intensity.range, Some((0.0, 16.0)));
    let dims = track(
        "intensity",
        vec![
            key(1.0, Number(0.0), TimelineEase::Linear),
            key(3.0, Number(4.0), TimelineEase::Smooth),
            key(5.0, Number(8.0), TimelineEase::Step),
            key(6.0, Number(0.0), TimelineEase::Linear),
        ],
    );
    let at = |time| number(intensity, &dims, time);
    assert_eq!((at(0.0), at(1.0)), (0.0, 0.0), "before the first key");
    assert_eq!((at(1.5), at(2.0), at(3.0)), (1.0, 2.0, 4.0), "linear");
    assert_eq!((at(3.5), at(4.0)), (4.0 + 4.0 * 5.0 / 32.0, 6.0), "smooth");
    assert_eq!((at(5.0), at(5.99), at(6.0)), (8.0, 8.0, 0.0), "step holds");
    assert_eq!(at(99.0), 0.0, "after the last key");
    // Seeking back and forth gives the same values.
    let forward: Vec<_> = (0..70).map(|tick| at(tick as f32 * 0.1)).collect();
    let backward: Vec<_> = (0..70).rev().map(|tick| at(tick as f32 * 0.1)).collect();
    assert!(forward.iter().eq(backward.iter().rev()));

    // A whole number steps even with a linear ease.
    let frame = keyable("sprite_renderer", "frame").unwrap();
    assert_eq!(frame.kind, FieldKind::Whole);
    let frames = track(
        "frame",
        vec![
            key(0.0, Number(1.0), TimelineEase::Linear),
            key(2.0, Number(7.0), TimelineEase::Linear),
        ],
    );
    assert_eq!(number(frame, &frames, 1.9), 1.0);
    assert_eq!(number(frame, &frames, 2.0), 7.0);

    // A toggle steps.
    let looping = keyable("audio_source", "looping").unwrap();
    assert_eq!(looping.kind, FieldKind::Toggle);
    let toggles = track(
        "looping",
        vec![
            key(0.0, Toggle(false), TimelineEase::Smooth),
            key(1.0, Toggle(true), TimelineEase::Linear),
        ],
    );
    assert_eq!(toggles.sample(0.99, looping), Some(Toggle(false)));
    assert_eq!(toggles.sample(1.0, looping), Some(Toggle(true)));

    // Colours move per channel in the space they are stored in.
    let color = keyable("light", "color").unwrap();
    assert_eq!(color.kind, FieldKind::Rgb);
    let tint = track(
        "color",
        vec![
            key(0.0, Rgb([1.0, 0.0, 0.5]), TimelineEase::Linear),
            key(2.0, Rgb([0.0, 1.0, 0.5]), TimelineEase::Linear),
        ],
    );
    assert_eq!(tint.sample(0.5, color), Some(Rgb([0.75, 0.25, 0.5])));
    let fade = keyable("ui_text", "color").unwrap();
    assert_eq!(fade.kind, FieldKind::Rgba);
    let title = track(
        "color",
        vec![
            key(0.0, Rgba([1.0, 1.0, 1.0, 0.0]), TimelineEase::Smooth),
            key(1.0, Rgba([1.0, 1.0, 1.0, 1.0]), TimelineEase::Linear),
        ],
    );
    assert_eq!(title.sample(0.5, fade), Some(Rgba([1.0, 1.0, 1.0, 0.5])));
    assert_eq!(
        title.sample(0.25, fade),
        Some(Rgba([1.0, 1.0, 1.0, 5.0 / 32.0]))
    );
    // A key of the wrong kind gives nothing.
    assert_eq!(tint.sample(0.5, fade), None);
    assert_eq!(track("color", Vec::new()).sample(0.5, color), None);
}

#[test]
fn keyed_values_are_held_to_the_field_range_as_the_inspector_holds_them() {
    use TimelineValue::*;
    let intensity = keyable("light", "intensity").unwrap();
    let bright = track(
        "intensity",
        vec![
            key(0.0, Number(-3.0), TimelineEase::Linear),
            key(1.0, Number(40.0), TimelineEase::Linear),
        ],
    );
    assert_eq!(bright.sample(0.0, intensity), Some(Number(0.0)));
    assert_eq!(bright.sample(1.0, intensity), Some(Number(16.0)));
    assert_eq!(bright.sample(0.5, intensity), Some(Number(16.0)));
    let fov = keyable("camera", "view.vertical_fov_degrees").unwrap();
    assert_eq!(fov.range, Some((10.0, 120.0)));
    assert_eq!(fov.clamp(Number(5.0)), Number(10.0));
    assert_eq!(
        keyable("audio_source", "pitch").unwrap().range,
        Some((0.1, 3.0))
    );
    let color = keyable("mesh_renderer", "tint").unwrap();
    assert_eq!(
        color.clamp(Rgba([2.0, -1.0, 0.5, 1.5])),
        Rgba([1.0, 0.0, 0.5, 1.0])
    );
    // Every field a game sets while it runs, but text, can be keyed, held
    // to the table's range: none for a toggle, a sprite cell (the sheet's),
    // a camera's priority or a slider's value (the slider's own).
    for entry in keyable_fields() {
        let (kind, field) = (entry.component, entry.field);
        let found = keyable(kind, field).unwrap_or_else(|why| panic!("{kind}.{field}: {why}"));
        assert_eq!(
            found.range.is_some(),
            !matches!(found.kind, FieldKind::Toggle)
                && !matches!(field, "frame" | "priority" | "value"),
            "{kind}.{field}"
        );
    }
}

#[test]
fn fields_that_are_not_numbers_toggles_or_colours_or_that_play_cannot_change_are_refused() {
    assert_eq!(
        keyable("light", "kind"),
        Err(NotKeyable::Kind("object".into()))
    );
    assert_eq!(
        keyable("ui_text", "text"),
        Err(NotKeyable::Kind("string".into()))
    );
    assert_eq!(
        keyable("rigid_body", "lock_rotation"),
        Err(NotKeyable::Kind("boolean[3]".into()))
    );
    assert_eq!(keyable("rigid_body", "mass"), Err(NotKeyable::NotPlayed));
    assert_eq!(keyable("light", "brightness"), Err(NotKeyable::Unknown));
    assert_eq!(keyable("light", "id"), Err(NotKeyable::Kind("ID".into())));
    let text = keyable("ui_text", "text").unwrap_err().to_string();
    assert_eq!(
        text,
        "it holds string; only numbers, whole numbers, toggles and colours can be keyed"
    );
    let light = fields("light");
    let names: Vec<_> = light.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "affects_layers",
            "color",
            "cookie",
            "intensity",
            "kind",
            "kind.outer_degrees",
            "kind.range",
            "kind.shape.height",
            "kind.shape.radius",
            "kind.shape.width",
            "kind.two_sided",
            "light_shafts",
            "enabled"
        ]
    );
    // Affects Layers is a mask, which only a script sets. The kind itself
    // is an object; its range and spot angle are numbers.
    let refused: Vec<_> = light
        .iter()
        .filter(|(_, keyable)| keyable.is_err())
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        refused,
        ["affects_layers", "cookie", "kind", "kind.two_sided"]
    );
    assert!(fields("camera")
        .iter()
        .any(|(name, keyable)| name == "view.clip.far" && keyable.is_ok()));
    assert!(fields("ui_rect")
        .iter()
        .any(|(name, keyable)| name == "size.y" && keyable.is_ok()));
    let text = fields("ui_text");
    assert!(text
        .iter()
        .any(|(name, result)| name == "text" && result.is_err()));
    let camera = fields("camera");
    assert!(camera
        .iter()
        .any(|(name, result)| name == "view.vertical_fov_degrees" && result.is_ok()));
    assert!(fields("nothing").is_empty());
}

/// A lamp with a light and a perspective camera, and an empty box.
fn scene() -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("props")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    let object = |id: &str, components: serde_json::Value| {
        serde_json::from_value::<ObjectNode>(serde_json::json!({
            "id": id, "name": id, "enabled": true, "parent": null,
            "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
            "components": components,
        }))
        .unwrap()
    };
    scene.objects = vec![
        object(
            "lamp",
            serde_json::json!([
                {"id":"lamp-light","enabled":true,"type":"light","color":[1,0.5,0.25],
                 "intensity":2.0,"kind":{"type":"point","range":8}},
                {"id":"lamp-camera","enabled":true,"type":"camera",
                 "view":{"type":"transform_perspective","vertical_fov_degrees":50}}]),
        ),
        object("box", serde_json::json!([])),
    ];
    scene
}

fn broken_track() -> TimelinePropertyTrack {
    TimelinePropertyTrack {
        target: "ghost".into(),
        component: "ghost-light".into(),
        field: "intensity".into(),
        keys: vec![key(0.0, TimelineValue::Number(1.0), TimelineEase::Linear)],
    }
}

#[test]
fn a_track_naming_what_the_scene_lacks_is_broken_and_says_why() {
    use TimelineValue::*;
    let scene = scene();
    let index_of = |id: &str| scene.objects.iter().position(|object| object.id == id);
    let fine = track(
        "intensity",
        vec![key(0.0, Number(1.0), TimelineEase::Linear)],
    );
    let found = fine.resolve(&scene, index_of).unwrap();
    assert_eq!(
        (found.owner, found.component, found.component_type),
        (0, 0, "light")
    );
    let broken = |edit: &dyn Fn(&mut TimelinePropertyTrack)| {
        let mut track = fine.clone();
        edit(&mut track);
        track.resolve(&scene, index_of).unwrap_err()
    };
    assert_eq!(
        broken(&|t| t.target = "ghost".into()),
        PropertyProblem::ObjectMissing
    );
    assert_eq!(
        broken(&|t| t.target = "box".into()),
        PropertyProblem::ComponentMissing
    );
    assert_eq!(
        broken(&|t| t.field = "range".into()),
        PropertyProblem::Field(NotKeyable::Unknown)
    );
    assert_eq!(
        broken(&|t| t.keys[0].value = Toggle(true)),
        PropertyProblem::WrongValue
    );
    // A camera's field of view is there only on a perspective view.
    let mut ortho = scene.clone();
    ortho.objects[0].components[1] = serde_json::from_value(serde_json::json!(
        {"id":"lamp-camera","enabled":true,"type":"camera",
         "view":{"type":"transform_orthographic","vertical_size":5,
                 "clip":{"near":0.1,"far":100}}}))
    .unwrap();
    let fov = TimelinePropertyTrack {
        component: "lamp-camera".into(),
        field: "view.vertical_fov_degrees".into(),
        ..fine.clone()
    };
    assert!(fov.resolve(&scene, index_of).is_ok());
    let ortho_index = |id: &str| ortho.objects.iter().position(|object| object.id == id);
    assert_eq!(
        fov.resolve(&ortho, ortho_index).unwrap_err(),
        PropertyProblem::FieldAbsent
    );
    assert_eq!(
        PropertyProblem::FieldAbsent.to_string(),
        "the component does not hold this field now"
    );
    // A broken track still validates, so the scene opens.
    let timeline = Timeline {
        property_tracks: vec![broken_track()],
        ..Timeline::default()
    };
    timeline.validate("t", &|_: &str| false).unwrap();
}

#[test]
fn reading_and_writing_a_field_goes_through_the_catalog_names() {
    use TimelineValue::*;
    let mut scene = scene();
    let light = &mut scene.objects[0].components[0];
    assert_eq!(read_field(light, "intensity"), Some(Number(2.0)));
    assert_eq!(read_field(light, "color"), Some(Rgb([1.0, 0.5, 0.25])));
    write_field(light, "intensity", &Number(40.0)).unwrap();
    assert_eq!(read_field(light, "intensity"), Some(Number(16.0)), "held");
    assert!(write_field(light, "intensity", &Toggle(true)).is_err());
    assert!(write_field(light, "kind", &Number(1.0)).is_err());
    let camera = &mut scene.objects[0].components[1];
    write_field(camera, "view.vertical_fov_degrees", &Number(30.0)).unwrap();
    assert_eq!(
        read_field(camera, "view.vertical_fov_degrees"),
        Some(Number(30.0))
    );
    scene.validate().unwrap();
    // A field the file leaves out reads as the catalog's default.
    let image: ComponentInstance = serde_json::from_value(serde_json::json!(
        {"id":"bar","enabled":true,"type":"ui_image"}))
    .unwrap();
    assert_eq!(read_field(&image, "fill"), Some(Number(1.0)));
    assert_eq!(read_field(&image, "color"), Some(Rgba([1.0; 4])));
}

#[test]
fn property_tracks_round_trip_are_left_out_when_empty_and_are_validated() {
    use TimelineValue::*;
    let empty = serde_json::to_value(Timeline::default()).unwrap();
    assert!(
        empty.get("property_tracks").is_none(),
        "not written when empty"
    );
    let old: Timeline = serde_json::from_str(r#"{"duration":2.0}"#).unwrap();
    assert!(old.property_tracks.is_empty());
    let timeline = Timeline {
        property_tracks: vec![
            track(
                "intensity",
                vec![
                    key(0.0, Number(2.0), TimelineEase::Smooth),
                    key(5.0, Number(0.0), TimelineEase::Linear),
                ],
            ),
            track(
                "color",
                vec![key(1.0, Rgb([1.0, 0.0, 0.0]), TimelineEase::Step)],
            ),
        ],
        ..Timeline::default()
    };
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(
        text.contains(
            r#""property_tracks":[{"target":"lamp","component":"lamp-light","field":"intensity","keys":[{"time":0.0,"value":2.0,"ease":"smooth"},{"time":5.0,"value":0.0}]}"#
        ),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Timeline>(&text).unwrap(), timeline);
    timeline.validate("t", &|_: &str| true).unwrap();
    assert!(serde_json::from_str::<TimelinePropertyTrack>(
        r#"{"target":"a","component":"b","field":"c","keys":[],"x":1}"#
    )
    .is_err());
    let broken = |edit: &dyn Fn(&mut Timeline)| {
        let mut copy = timeline.clone();
        edit(&mut copy);
        copy.validate("t", &|_: &str| true).unwrap_err().to_string()
    };
    assert!(broken(&|t| t.property_tracks[0].keys.clear()).contains("keys"));
    assert!(broken(&|t| t.property_tracks[0].keys[1].time = 6.0).contains("key times"));
    assert!(broken(&|t| t.property_tracks[0].keys[1].time = 0.0).contains("key times"));
    assert!(broken(&|t| t.property_tracks[0].keys[0].value = Number(f32::NAN)).contains("finite"));
    assert!(broken(&|t| t.property_tracks[0].keys[1].value = Toggle(true)).contains("same kind"));
    assert!(broken(&|t| t.property_tracks[1].field = "intensity".into())
        .contains("two property tracks"));
    assert!(broken(&|t| t.property_tracks[0].field = "Intensity".into()).contains("field"));
    assert!(broken(&|t| t.property_tracks[0].field = "view.".into()).contains("field"));
    assert!(broken(&|t| {
        t.property_tracks = (0..=crate::timeline::MAX_TIMELINE_TRACKS)
            .map(|n| {
                track(
                    &format!("f{n}"),
                    vec![key(0.0, Number(1.0), TimelineEase::Linear)],
                )
            })
            .collect();
    })
    .contains("property tracks"));
}

#[test]
fn old_timeline_scenes_load_and_save_byte_for_byte() {
    // Written by the editor, with property tracks: saving it again gives
    // the same bytes.
    let source = include_bytes!("../../../examples/content/timeline/lift-and-door.scene.json");
    let scene = ComponentScene::read_json(source.as_slice()).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    assert_eq!(saved.trim_ascii_end(), source.trim_ascii_end());
    // The sample as it was before property tracks (the same scene without
    // them and without the title they fade; these bytes equal the sample
    // file before P5B-137). It saves byte for byte and gains no field.
    let mut old_scene = scene.clone();
    old_scene
        .objects
        .retain(|object| !matches!(object.id.as_str(), "title" | "title-canvas"));
    let mut removed = 0;
    for part in old_scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Timeline(timeline) = &mut part.kind {
            removed += std::mem::take(&mut timeline.property_tracks).len();
        }
    }
    assert_eq!(
        removed, 3,
        "the sun, the title text and (P5B-233) the title panel"
    );
    let mut old = Vec::new();
    old_scene.write_json(&mut old).unwrap();
    assert!(!String::from_utf8(old.clone())
        .unwrap()
        .contains("property_tracks"));
    let mut saved = Vec::new();
    ComponentScene::read_json(old.as_slice())
        .unwrap()
        .write_json(&mut saved)
        .unwrap();
    assert_eq!(saved, old);
    // Written by hand: the Timelines read back the same and gain nothing.
    for source in [
        include_bytes!("../../../examples/content/signal-run/signal-run.scene.json").as_slice(),
        include_bytes!("../../../examples/content/chase-camera/cart-course.scene.json").as_slice(),
        include_bytes!("../../../examples/content/guard-patrol/guard-patrol.scene.json").as_slice(),
    ] {
        let scene = ComponentScene::read_json(source).unwrap();
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        let text = String::from_utf8(saved.clone()).unwrap();
        assert!(text.contains("\"timeline\"") && !text.contains("property_tracks"));
        let timelines = |bytes: &[u8]| {
            let wire: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            let mut found = Vec::new();
            for object in wire["scene"]["objects"].as_array().unwrap() {
                for component in object["components"].as_array().unwrap() {
                    if component["type"] == "timeline" {
                        found.push(
                            serde_json::from_value::<ComponentInstance>(component.clone()).unwrap(),
                        );
                    }
                }
            }
            found
        };
        assert_eq!(timelines(&saved), timelines(source));
        let mut again = Vec::new();
        ComponentScene::read_json(saved.as_slice())
            .unwrap()
            .write_json(&mut again)
            .unwrap();
        assert_eq!(again, saved);
    }
}

#[test]
fn deleting_the_component_or_its_object_drops_the_track() {
    let mut timeline = Timeline {
        property_tracks: vec![track(
            "intensity",
            vec![key(0.0, TimelineValue::Number(1.0), TimelineEase::Linear)],
        )],
        ..Timeline::default()
    };
    assert!(timeline.names_any(|_| false, |id| id == "lamp-light"));
    assert!(timeline.names_any(|id| id == "lamp", |_| false));
    assert!(!timeline.drop_references(|_| false, |id| id == "other"));
    assert!(timeline.drop_references(|_| false, |id| id == "lamp-light"));
    assert!(timeline.property_tracks.is_empty());
}

#[test]
fn every_component_kind_has_its_catalog_name() {
    let catalog = catalog().as_object().unwrap();
    for name in crate::component_catalog::COMPONENT_TYPES {
        assert!(catalog.contains_key(*name), "{name}");
    }
    let light: ComponentInstance = serde_json::from_value(serde_json::json!(
        {"id":"l","enabled":true,"type":"light","color":[1,1,1],"intensity":1,
         "kind":{"type":"directional"}}))
    .unwrap();
    assert_eq!(component_type(&light.kind), "light");
}

#[test]
fn the_game_view_preview_draws_keyed_values_and_leaves_the_scene_alone() {
    use crate::timeline_preview::TimelinePreview;
    let source = include_bytes!("../../../examples/content/timeline/lift-and-door.scene.json");
    let mut scene = ComponentScene::read_json(&source[..]).unwrap();
    // The sample turns the lamp on for a second; here it stays on.
    let lamp = scene.objects.iter_mut().find(|o| o.id == "lamp").unwrap();
    lamp.enabled = true;
    let timeline = scene
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
        .find_map(|part| match &mut part.kind {
            Component::Timeline(timeline) => Some(timeline),
            _ => None,
        })
        .unwrap();
    timeline.activations.clear();
    timeline.property_tracks.push(track(
        "intensity",
        vec![
            key(0.0, TimelineValue::Number(3.0), TimelineEase::Linear),
            key(6.0, TimelineValue::Number(0.0), TimelineEase::Linear),
        ],
    ));
    let timeline = timeline.clone();
    let before = scene.clone();
    let mut preview = TimelinePreview::new(&scene, &timeline, 1.0 / 60.0).unwrap();
    let light = |preview: &mut TimelinePreview, at: f64| {
        let sample = preview.sample(at).unwrap();
        let lighting = sample.frame.hierarchy().unwrap().lighting();
        lighting.light("lamp-light").unwrap().intensity
    };
    assert_eq!(light(&mut preview, 0.0), 3.0);
    assert!((light(&mut preview, 3.0) - 1.5).abs() < 1e-5);
    assert_eq!(light(&mut preview, 6.0), 0.0);
    // The same time draws the same value again.
    assert!((light(&mut preview, 3.0) - 1.5).abs() < 1e-5);
    assert_eq!(scene, before);
}

/// Every field a game can read and set while it runs names a catalog field
/// of the matching kind, holds a number to the catalog's range, and comes in
/// the catalog's order. Every field the Timeline keys is one of them, since a
/// track writes where the script setter writes.
#[test]
fn runtime_fields_match_the_component_catalog() {
    use rot_assets::runtime_fields::{ValueKind, RUNTIME_FIELDS};
    let mut last: Option<(&str, usize)> = None;
    for row in RUNTIME_FIELDS {
        let at = format!("{}.{}", row.component, row.field);
        // A Rect Transform's position and size numbers have no catalog
        // entry: its file stores anchors and offsets. They come last.
        if row.component == "ui_rect"
            && rot_assets::runtime_fields::RECT_PLACEMENT.contains(&row.field)
        {
            assert_eq!(row.kind, ValueKind::Number, "{at}");
            last = Some((row.component, usize::MAX));
            continue;
        }
        let entry = catalog_entry(row.component, row.field)
            .unwrap_or_else(|| panic!("{at} is in the catalog"));
        let kind = entry["kind"].as_str().unwrap();
        let fits = match row.kind {
            ValueKind::Number => kind == "number",
            ValueKind::Whole => kind == "integer",
            ValueKind::Toggle => kind == "boolean",
            ValueKind::Text => kind == "string",
            ValueKind::Color => matches!(kind, "RGB" | "RGBA"),
        };
        assert!(fits, "{at}: {:?} for catalog kind {kind}", row.kind);
        let range = entry["range"].as_str().and_then(numeric_range);
        let held = row.range.map(|(low, high)| (low as f32, high as f32));
        match row.kind {
            ValueKind::Number | ValueKind::Whole | ValueKind::Color => {
                assert_eq!(held, range, "{at}: range")
            }
            _ => assert_eq!(row.range, None, "{at}: no range"),
        }
        // The catalog's order within a component.
        let keys: Vec<&String> = catalog()[row.component]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        let top = row.field.split('.').next().unwrap();
        let position = keys.iter().position(|key| key.as_str() == top).unwrap();
        if let Some((component, before)) = last.filter(|(component, _)| *component == row.component)
        {
            // Fields nested in one catalog field, such as a camera view's,
            // share its place.
            assert!(
                before <= position,
                "{at} comes after {component}'s earlier fields"
            );
        }
        last = Some((row.component, position));
    }
    // The components come together.
    let mut seen: Vec<&str> = Vec::new();
    for row in RUNTIME_FIELDS {
        if seen.last() != Some(&row.component) {
            assert!(!seen.contains(&row.component), "{} is split", row.component);
            seen.push(row.component);
        }
    }
    for row in keyable_fields() {
        let (component, field) = (row.component, row.field);
        let keyed = keyable(component, field).unwrap();
        assert_eq!(
            keyed.range,
            row.range.map(|(low, high)| (low as f32, high as f32))
        );
    }
}

/// A number in the catalog that a running game never changes, such as a
/// body's mass, is refused, and the reason says Play cannot change it.
#[test]
fn a_field_play_cannot_change_is_refused_with_the_reason() {
    let mut scene = scene();
    scene.objects[1] = serde_json::from_value(serde_json::json!({
        "id": "box", "name": "box", "enabled": true, "parent": null,
        "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
        "components": [{"id":"box-body","enabled":true,"type":"rigid_body"}],
    }))
    .unwrap();
    let index_of = |id: &str| scene.objects.iter().position(|object| object.id == id);
    let mass = TimelinePropertyTrack {
        target: "box".into(),
        component: "box-body".into(),
        field: "mass".into(),
        keys: vec![key(0.0, TimelineValue::Number(2.0), TimelineEase::Linear)],
    };
    let problem = mass.resolve(&scene, index_of).unwrap_err();
    assert_eq!(problem, PropertyProblem::Field(NotKeyable::NotPlayed));
    assert_eq!(
        problem.to_string(),
        "the field cannot be keyed: it cannot change during Play"
    );
    // The new light and camera fields are keyable on the lamp.
    for (component, field) in [
        ("lamp-light", "kind.range"),
        ("lamp-camera", "view.clip.far"),
        ("lamp-camera", "view.clip.near"),
    ] {
        let track = TimelinePropertyTrack {
            target: "lamp".into(),
            component: component.into(),
            field: field.into(),
            keys: vec![key(0.0, TimelineValue::Number(4.0), TimelineEase::Linear)],
        };
        assert!(track.resolve(&scene, index_of).is_ok(), "{field}");
    }
}

/// Every sample scene with a Timeline, and the sample Timeline file, saves
/// to the bytes it was read from: keying more fields adds nothing to them.
#[test]
fn sample_scenes_with_timelines_and_timeline_files_save_the_same_bytes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content");
    let mut checked = Vec::new();
    for dir in std::fs::read_dir(&root).unwrap() {
        let dir = dir.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            if !path.to_string_lossy().ends_with(".scene.json") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            if !source.contains("\"type\": \"timeline\"") {
                continue;
            }
            let scene = ComponentScene::read_json(source.as_bytes()).unwrap();
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            let saved = String::from_utf8(saved).unwrap();
            // A hand-written sample is only reformatted: its second save
            // matches its first. One the editor wrote saves as it was read.
            let mut again = Vec::new();
            ComponentScene::read_json(saved.as_bytes())
                .unwrap()
                .write_json(&mut again)
                .unwrap();
            assert_eq!(
                String::from_utf8(again).unwrap(),
                saved,
                "{}",
                path.display()
            );
            if saved.trim_end() == source.trim_end() {
                checked.push(path);
            }
        }
    }
    // The Timeline sample is one the editor wrote, with property tracks.
    assert!(
        checked
            .iter()
            .any(|path| path.ends_with("timeline/lift-and-door.scene.json")),
        "{checked:?}"
    );
    eprintln!(
        "{} sample scenes with a Timeline save byte for byte",
        checked.len()
    );
    let file = root.join("timeline-files/Assets/Gate.timeline.json");
    let source = std::fs::read_to_string(file).unwrap();
    let saved = crate::timeline_sequence::TimelineSequence::read_json(source.as_bytes())
        .unwrap()
        .to_json();
    assert_eq!(saved.trim_end(), source.trim_end());
}

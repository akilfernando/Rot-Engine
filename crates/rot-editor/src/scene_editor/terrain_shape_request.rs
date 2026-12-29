//! What `terrain_sculpt` asks for beyond the plain brushes: noise, a stamp
//! and erosion, under the brush or over the whole terrain, and paint by slope
//! and height.
use super::asset_writes::sculpt_request;
use super::terrain_pictures::Shipped;
use crate::scene_editor::project_assets::{StampPicture, TerrainEdit};
use rot_assets::{
    Terrain, TerrainBrush, TerrainBrushMode, TerrainJoin, TerrainPaintRules, TerrainShape,
};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::Arc;

type Failure = (String, String);

fn invalid(message: impl Into<String>) -> Failure {
    ("invalid_arguments".into(), message.into())
}

/// A request that has been read and checked, waiting for the asset's file.
#[derive(Debug)]
pub(super) enum SculptRequest {
    Stroke(Vec<TerrainBrush>, Option<StampPicture>),
    Whole(Option<TerrainShape>, Option<TerrainPaintRules>),
}

impl SculptRequest {
    pub(super) fn edit(self, source: PathBuf) -> TerrainEdit {
        match self {
            Self::Stroke(brushes, picture) => TerrainEdit::Sculpt {
                source,
                brushes,
                picture,
            },
            Self::Whole(shape, paint) => TerrainEdit::Shape {
                source,
                shape,
                paint,
            },
        }
    }
}

/// The settings object under a key, with none but these names in it.
fn settings<'a>(
    args: &'a Map<String, Value>,
    key: &str,
    names: &[&str],
) -> Result<Option<&'a Map<String, Value>>, Failure> {
    let Some(value) = args.get(key) else {
        return Ok(None);
    };
    let map = value
        .as_object()
        .ok_or_else(|| invalid(format!("{key} must be an object")))?;
    match map.keys().find(|name| !names.contains(&name.as_str())) {
        Some(name) => Err(invalid(format!("{key} has no setting {name}"))),
        None => Ok(Some(map)),
    }
}

/// Take a value in when it is there. One of another kind is refused.
fn take<T>(
    map: &Map<String, Value>,
    key: &str,
    target: &mut T,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<(), Failure> {
    if let Some(value) = map.get(key) {
        *target = read(value).ok_or_else(|| invalid(format!("{key} has a value it cannot be")))?;
    }
    Ok(())
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

fn whole<T: TryFrom<u64>>(value: &Value) -> Option<T> {
    T::try_from(value.as_u64()?).ok()
}

/// A brush mode with the settings that go with it. Settings for another mode
/// are refused.
pub(super) fn shape_mode(
    mode: TerrainBrushMode,
    args: &Map<String, Value>,
) -> Result<TerrainBrushMode, Failure> {
    let own = match mode {
        TerrainBrushMode::Noise(_) => "noise",
        TerrainBrushMode::Stamp(_) => "stamp",
        TerrainBrushMode::Erode(_) => "erosion",
        _ => "",
    };
    for key in ["noise", "stamp", "erosion"] {
        if key != own && args.contains_key(key) {
            return Err(invalid(format!("{key} does not go with this mode")));
        }
    }
    Ok(match mode {
        TerrainBrushMode::Noise(mut noise) => {
            let names = ["seed", "size", "detail", "roughness", "ridges", "terraces"];
            if let Some(map) = settings(args, "noise", &names)? {
                take(map, "seed", &mut noise.seed, whole)?;
                take(map, "size", &mut noise.size, number)?;
                take(map, "detail", &mut noise.detail, whole)?;
                take(map, "roughness", &mut noise.roughness, number)?;
                take(map, "ridges", &mut noise.ridges, Value::as_bool)?;
                take(map, "terraces", &mut noise.terraces, whole)?;
            }
            TerrainBrushMode::Noise(noise)
        }
        TerrainBrushMode::Stamp(mut stamp) => {
            let names = ["image", "turn", "join", "falloff"];
            let map = settings(args, "stamp", &names)?
                .ok_or_else(|| invalid("mode stamp needs stamp with an image"))?;
            take(map, "turn", &mut stamp.turn, number)?;
            take(map, "falloff", &mut stamp.falloff, number)?;
            take(map, "join", &mut stamp.join, |value| {
                TerrainJoin::from_name(value.as_str()?)
            })?;
            TerrainBrushMode::Stamp(stamp)
        }
        TerrainBrushMode::Erode(mut erosion) => {
            let names = ["seed", "water", "slides", "rest_angle"];
            if let Some(map) = settings(args, "erosion", &names)? {
                take(map, "seed", &mut erosion.seed, whole)?;
                take(map, "water", &mut erosion.water, Value::as_bool)?;
                take(map, "slides", &mut erosion.slides, Value::as_bool)?;
                take(map, "rest_angle", &mut erosion.rest, number)?;
            }
            TerrainBrushMode::Erode(erosion)
        }
        mode => mode,
    })
}

fn picture(args: &Map<String, Value>) -> Result<Option<StampPicture>, Failure> {
    let Some(stamp) = args.get("stamp") else {
        return Ok(None);
    };
    let image = stamp["image"]
        .as_str()
        .ok_or_else(|| invalid("stamp needs an image"))?;
    if let Some(shipped) = Shipped::ALL.into_iter().find(|one| one.name() == image) {
        let picture = shipped.picture().map_err(invalid)?;
        return Ok(Some(StampPicture::Ready(Arc::new(picture))));
    }
    if !image.starts_with("Assets/") || image.len() > 256 {
        return Err(invalid(
            "image must be mountain, crater, ridge or an image under Assets/",
        ));
    }
    Ok(Some(StampPicture::Image(image.into())))
}

fn paint_rules(args: &Map<String, Value>) -> Result<Option<TerrainPaintRules>, Failure> {
    let names = ["ground", "steep", "steep_from", "high", "high_from"];
    let Some(map) = settings(args, "paint_rules", &names)? else {
        return Ok(None);
    };
    if let Some(name) = names.iter().find(|name| !map.contains_key(**name)) {
        return Err(invalid(format!("paint_rules needs {name}")));
    }
    let mut rules = TerrainPaintRules {
        ground: 0,
        steep: 0,
        steep_from: 0.0,
        high: 0,
        high_from: 0.0,
    };
    take(map, "ground", &mut rules.ground, whole)?;
    take(map, "steep", &mut rules.steep, whole)?;
    take(map, "steep_from", &mut rules.steep_from, number)?;
    take(map, "high", &mut rules.high, whole)?;
    take(map, "high_from", &mut rules.high_from, number)?;
    Ok(Some(rules))
}

/// Read a `terrain_sculpt` request: its asset and what to do. Without a
/// place and a radius it is for the whole terrain.
pub(super) fn request(args: &Value) -> Result<(String, SculptRequest), Failure> {
    let map = args
        .as_object()
        .ok_or_else(|| invalid("Expected object arguments"))?;
    if ["center", "stamps", "radius"]
        .iter()
        .any(|key| map.contains_key(*key))
    {
        let (asset, brushes) = sculpt_request(args)?;
        return Ok((asset, SculptRequest::Stroke(brushes, picture(map)?)));
    }
    let known = [
        "expected_session_token",
        "expected_revision",
        "expected_asset_revision",
        "asset_id",
        "mode",
        "strength",
        "noise",
        "erosion",
        "passes",
        "paint_rules",
    ];
    if map.keys().any(|key| !known.contains(&key.as_str())) {
        return Err(invalid("Unknown argument for the whole terrain"));
    }
    let asset = map
        .get("asset_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or_else(|| invalid("asset_id must name a terrain mesh asset"))?;
    let mode = map
        .get("mode")
        .and_then(Value::as_str)
        .and_then(TerrainBrushMode::from_name)
        .ok_or_else(|| invalid("mode must be noise, erode or paint without a center"))?;
    let strength = map.get("strength").and_then(number);
    let needed = || strength.ok_or_else(|| invalid("strength must be a number"));
    let passes = map.get("passes");
    let paint = paint_rules(map)?;
    let shape = match shape_mode(mode, map)? {
        TerrainBrushMode::Noise(noise) if passes.is_none() => Some(TerrainShape::Noise {
            noise,
            height: needed()?,
        }),
        TerrainBrushMode::Erode(erosion) => Some(TerrainShape::Erosion {
            erosion,
            strength: needed()?,
            passes: match passes {
                None => 10,
                Some(passes) => whole(passes).ok_or_else(|| invalid("passes must be 1 to 50"))?,
            },
        }),
        TerrainBrushMode::Paint { .. }
            if paint.is_some() && passes.is_none() && !map.contains_key("strength") =>
        {
            None
        }
        _ => {
            return Err(invalid(
                "the whole terrain takes noise, erode, or paint with paint_rules alone",
            ))
        }
    };
    // Bounds are the shapes' own. They are checked here on a small terrain,
    // so that a bad call is refused before it waits for the asset worker.
    if let Some(shape) = &shape {
        shape
            .validate()
            .map_err(|error| invalid(error.to_string()))?;
    }
    if let Some(paint) = &paint {
        Terrain::flat([1.0; 2], 1.0, 2, 2)
            .and_then(|terrain| terrain.shaped(None, Some(paint), &mut |_| true))
            .map_err(|error| invalid(error.to_string()))?;
    }
    Ok((asset.into(), SculptRequest::Whole(shape, paint)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_assets::{TerrainErosion, TerrainNoise, TerrainStamp};
    use serde_json::json;

    fn asked(more: Value) -> Result<SculptRequest, Failure> {
        let mut args = json!({
            "expected_session_token":"t", "expected_revision":"0",
            "expected_asset_revision":"0", "asset_id":"hills",
        });
        for (key, value) in more.as_object().unwrap() {
            args[key] = value.clone();
        }
        request(&args).map(|(asset, asked)| {
            assert_eq!(asset, "hills");
            asked
        })
    }

    #[test]
    fn terrain_shape_requests_carry_every_setting() {
        let brush = asked(json!({
            "mode":"noise","strength":4,"center":[1,2],"radius":8,
            "noise":{"seed":3,"size":12,"detail":4,"roughness":0.5,"ridges":true,"terraces":6},
        }));
        let Ok(SculptRequest::Stroke(brushes, None)) = brush else {
            panic!("{brush:?}")
        };
        let noise = TerrainNoise {
            seed: 3,
            size: 12.0,
            detail: 4,
            roughness: 0.5,
            ridges: true,
            terraces: 6,
        };
        assert_eq!(brushes[0].mode, TerrainBrushMode::Noise(noise));

        let stamp = asked(json!({
            "mode":"stamp","strength":4,"stamps":[[0,0],[9,0]],"radius":8,
            "stamp":{"image":"crater","turn":-45,"join":"highest","falloff":0},
        }));
        let Ok(SculptRequest::Stroke(brushes, Some(StampPicture::Ready(_)))) = stamp else {
            panic!("{stamp:?}")
        };
        assert_eq!(brushes.len(), 2);
        let pressed = TerrainStamp {
            turn: -45.0,
            join: TerrainJoin::Highest,
            falloff: 0.0,
        };
        assert_eq!(brushes[1].mode, TerrainBrushMode::Stamp(pressed));

        let worn = asked(json!({
            "mode":"erode","strength":0.5,"passes":50,
            "erosion":{"seed":2,"water":false,"slides":true,"rest_angle":30},
            "paint_rules":{"ground":0,"steep":2,"steep_from":35,"high":3,"high_from":6},
        }));
        let Ok(SculptRequest::Whole(Some(shape), Some(paint))) = worn else {
            panic!("{worn:?}")
        };
        let erosion = TerrainErosion {
            seed: 2,
            water: false,
            slides: true,
            rest: 30.0,
        };
        assert_eq!(
            shape,
            TerrainShape::Erosion {
                erosion,
                strength: 0.5,
                passes: 50
            }
        );
        assert_eq!((paint.steep, paint.high_from), (2, 6.0));
        let paint = asked(json!({"mode":"paint",
            "paint_rules":{"ground":0,"steep":2,"steep_from":35,"high":3,"high_from":6}}));
        assert!(matches!(paint, Ok(SculptRequest::Whole(None, Some(_)))));
        let image = asked(json!({
            "mode":"stamp","strength":4,"center":[0,0],"radius":8,
            "stamp":{"image":"Assets/Cliff.png"},
        }));
        assert!(
            matches!(&image, Ok(SculptRequest::Stroke(_, Some(StampPicture::Image(path))))
                if path == "Assets/Cliff.png")
        );
    }

    #[test]
    fn terrain_shape_requests_outside_their_bounds_are_refused() {
        let rules = json!({"ground":0,"steep":2,"steep_from":35,"high":3,"high_from":6});
        for args in [
            json!({"mode":"noise"}),
            json!({"mode":"noise","strength":0}),
            json!({"mode":"noise","strength":4,"radius":8}),
            json!({"mode":"noise","strength":4,"passes":2}),
            json!({"mode":"noise","strength":4,"noise":{"detail":9}}),
            json!({"mode":"noise","strength":4,"noise":{"detail":300}}),
            json!({"mode":"noise","strength":4,"noise":{"terraces":1}}),
            json!({"mode":"noise","strength":4,"noise":{"size":0}}),
            json!({"mode":"noise","strength":4,"noise":{"octaves":3}}),
            json!({"mode":"noise","strength":4,"noise":7}),
            json!({"mode":"noise","strength":4,"erosion":{}}),
            json!({"mode":"noise","strength":4,"center":[0,0],"radius":8,"paint_rules":rules}),
            json!({"mode":"erode","strength":1.5}),
            json!({"mode":"erode","strength":0.5,"passes":0}),
            json!({"mode":"erode","strength":0.5,"passes":51}),
            json!({"mode":"erode","strength":0.5,"passes":5_000_000_000_u64}),
            json!({"mode":"erode","strength":0.5,"passes":2,"center":[0,0],"radius":8}),
            json!({"mode":"erode","strength":0.5,"erosion":{"water":false,"slides":false}}),
            json!({"mode":"erode","strength":0.5,"erosion":{"rest_angle":90}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8}),
            json!({"mode":"stamp","strength":4}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"canyon"}}),
            json!({"mode":"stamp","strength":4,"center":[0,0],"radius":8,"stamp":{"image":"crater","join":"mix"}}),
            json!({"mode":"paint","paint_rules":rules,"strength":0.5}),
            json!({"mode":"paint"}),
            json!({"mode":"paint","paint_rules":{"ground":0}}),
            json!({"mode":"paint","paint_rules":
                {"ground":4,"steep":2,"steep_from":35,"high":3,"high_from":6}}),
            json!({"mode":"raise","strength":2}),
        ] {
            let refused = asked(args.clone()).expect_err(&args.to_string());
            assert_eq!(refused.0, "invalid_arguments", "{args}: {refused:?}");
        }
    }

    #[test]
    fn terrain_shape_calls_write_the_file_as_one_undo_step_each() {
        use super::super::component_terrain::tests::{create, editor};
        use super::super::ComponentWorkspace;
        use crate::workspace::Action;
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let ctx = eframe::egui::Context::default();
        let mut editor = editor(dir.path());
        let asset = create(&mut editor, &ctx);
        let file = || std::fs::read(dir.path().join("Assets/Terrain.terrain")).unwrap();
        let limit = || Instant::now() + Duration::from_secs(60);
        let call = |editor: &mut ComponentWorkspace, more: Value| {
            let mut args = json!({
                "expected_session_token":"test-token",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":editor.assets.as_ref().unwrap().revision().to_string(),
                "asset_id":asset,
            });
            for (key, value) in more.as_object().unwrap() {
                args[key] = value.clone();
            }
            let (lease, mut reply, _authority) =
                crate::bridge::owned_test_lease_from_app(limit(), Some("codex-mcp-client"));
            editor.dispatch_terrain_job("test-token", &args, lease, true);
            let deadline = limit();
            loop {
                if let Some(answer) = reply() {
                    break answer;
                }
                assert!(Instant::now() < deadline, "terrain_sculpt never answered");
                editor.asset_import_frame(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let flat = file();
        let noise = json!({"mode":"noise","strength":4,"noise":{"seed":7,"size":20}});
        let done = call(&mut editor, noise.clone());
        assert_eq!(done["ok"], true, "{done}");
        let hills = file();
        assert_ne!(hills, flat);
        assert_eq!(editor.session.history_label(true), Some("Shape Terrain"));

        let steps = editor.session.history_position().0;
        for (args, label) in [
            (
                json!({"mode":"erode","strength":0.5,"passes":1,"paint_rules":
                    {"ground":0,"steep":1,"steep_from":20,"high":2,"high_from":4}}),
                "Shape Terrain",
            ),
            (
                json!({"mode":"stamp","strength":3,"center":[0,0],"radius":12,
                    "stamp":{"image":"crater","join":"subtract"}}),
                "Sculpt Terrain",
            ),
            (
                json!({"mode":"paint","paint_rules":
                    {"ground":3,"steep":1,"steep_from":20,"high":2,"high_from":4}}),
                "Paint Terrain",
            ),
        ] {
            let before = file();
            let done = call(&mut editor, args.clone());
            assert_eq!(done["ok"], true, "{args}: {done}");
            assert_ne!(file(), before, "{args}");
            assert_eq!(editor.session.history_label(true), Some(label), "{args}");
        }
        assert_eq!(editor.session.history_position().0, steps + 3);

        // A picture that is not there changes nothing.
        let before = file();
        let refused = call(
            &mut editor,
            json!({"mode":"stamp","strength":3,"center":[0,0],"radius":12,
                "stamp":{"image":"Assets/Nothing.png"}}),
        );
        assert_eq!(refused["error"]["code"], "asset_error", "{refused}");
        assert_eq!(file(), before);

        for _ in 0..4 {
            editor.command(Action::Undo);
        }
        assert_eq!(file(), flat);
        let flat_again = |editor: &ComponentWorkspace| {
            let store = editor.assets.as_ref().unwrap();
            store
                .read_accepted_terrain(&asset)
                .is_ok_and(|terrain| terrain.to_bytes().unwrap() == flat)
        };
        let deadline = limit();
        while !flat_again(&editor) {
            assert!(Instant::now() < deadline, "Undo never imported");
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let done = call(&mut editor, noise);
        assert_eq!(done["ok"], true, "{done}");
        assert_eq!(file(), hills, "the same call gives the same ground");
    }
}

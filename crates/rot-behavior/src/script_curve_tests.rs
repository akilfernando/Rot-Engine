//! Curve Script properties: the declaration forms and what Lua reads.
use std::collections::BTreeMap;

use rot_scene::component_scene::ScriptFile;
use rot_scene::{Curve, CurveEase, CurveKey, CurvePreset, PropertyValue};

use super::inspect_script_properties;
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

fn inspect(properties: &str) -> Result<Vec<(String, PropertyValue)>, String> {
    let file = ScriptFile {
        asset_id: "curves".into(),
        path: "Assets/curves.lua".into(),
        text: format!("return {{ properties = {{ {properties} }}, on_start = function() end }}"),
    };
    inspect_script_properties(&file, BTreeMap::new())
        .map(|declared| declared.unwrap().fields)
        .map_err(|error| error.message)
}

fn curve(keys: &[(f64, f64, CurveEase)]) -> PropertyValue {
    PropertyValue::Curve(Curve {
        keys: keys
            .iter()
            .map(|&(time, value, ease)| CurveKey::new(time, value, ease))
            .collect(),
    })
}

#[test]
fn a_curve_is_declared_by_a_preset_or_by_keys() {
    let presets = CurvePreset::ALL
        .map(|preset| format!("{0} = {{ curve = \"{0}\" }}", preset.name()))
        .join(", ");
    let declared = inspect(&presets).unwrap();
    assert_eq!(
        declared,
        CurvePreset::ALL
            .map(|preset| (
                preset.name().to_owned(),
                PropertyValue::Curve(preset.curve())
            ))
            .to_vec()
    );
    assert_eq!(
        inspect(r#"jump = { curve = { {0, 0, "ease_in"}, {0.5, 2.5, "step"}, {1, 1} } }, one = { curve = { { 2, 7 } } }"#)
            .unwrap(),
        [
            (
                "jump".into(),
                curve(&[
                    (0.0, 0.0, CurveEase::EaseIn),
                    (0.5, 2.5, CurveEase::Step),
                    (1.0, 1.0, CurveEase::Linear),
                ])
            ),
            ("one".into(), curve(&[(2.0, 7.0, CurveEase::Linear)])),
        ]
    );
    let full = format!(
        "full = {{ curve = {{ {} }} }}",
        (0..64)
            .map(|i| format!("{{ {i}, 0 }}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(inspect(&full).is_ok());
}

#[test]
fn a_bad_curve_declaration_is_refused_with_the_property_name() {
    let over = format!(
        "jump = {{ curve = {{ {} }} }}",
        (0..65)
            .map(|i| format!("{{ {i}, 0 }}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for (refused, problem) in [
        (r#"jump = { curve = "bounce" }"#, "no preset \"bounce\""),
        ("jump = { curve = {} }", "1 to 64 keys"),
        (over.as_str(), "1 to 64 keys"),
        ("jump = { curve = { { 1, 0 }, { 0, 1 } } }", "must rise"),
        ("jump = { curve = { { 1, 0 }, { 1, 1 } } }", "must rise"),
        ("jump = { curve = { { 0, 0/0 } } }", "finite"),
        ("jump = { curve = { { 1/0, 0 } } }", "finite"),
        (
            r#"jump = { curve = { { 0, 0, "bounce" } } }"#,
            "no ease \"bounce\"",
        ),
        ("jump = { curve = { { 0 } } }", "key 1 needs a time"),
        (
            "jump = { curve = { { 0, 0 }, { 1, 1, 2 } } }",
            "key 2 needs a time",
        ),
        (r#"jump = { curve = { { "0", 0 } } }"#, "key 1 needs a time"),
        (
            "jump = { curve = { { 0, 0, x = 1 } } }",
            "key 1 needs a time",
        ),
        ("jump = { curve = { 0, 1 } }", "key 1 needs a time"),
        (
            "jump = { curve = { [1] = { 0, 0 }, [3] = { 1, 1 } } }",
            "list of keys",
        ),
        ("jump = { curve = 3 }", "a preset name or a list of keys"),
        (
            r#"jump = { curve = "linear", min = 0 }"#,
            "the key \"min\" beside curve",
        ),
        (
            r#"jump = { 2, curve = "linear" }"#,
            "a list entry beside curve",
        ),
    ] {
        let error = inspect(refused).unwrap_err();
        assert!(error.contains("\"jump\""), "{refused}: {error}");
        assert!(error.contains(problem), "{refused}: {error}");
        assert!(
            error.contains("{ curve = \"ease_out\" }"),
            "{refused}: {error}"
        );
    }
    // A table that is no other form names the curve form among the rest.
    let error = inspect(r#"jump = { "a", 2 }"#).unwrap_err();
    assert!(error.contains("a curve { curve ="), "{error}");
}

/// The log lines of `on_start` for a script with these saved properties.
fn run(script: &str, props: BTreeMap<String, PropertyValue>) -> Vec<String> {
    let mut scene = empty_component_scene("curves");
    scene.objects.push(simple_object("owner", None));
    attach_file_script(
        &mut scene,
        "owner",
        "curves",
        "curves-file",
        "Assets/Curves.lua",
        script,
        props,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

const JUMP: &str = r#"local kept
return {
    properties = { jump = { curve = "ease_out" } },
    on_start = function(_, props, host)
        local jump = props.jump
        kept = jump
        host.log(string.format("%s %.4f %.4f %.4f %.4f %s", type(jump), jump:evaluate(-1),
            jump:evaluate(0.5), jump:evaluate(1), jump:evaluate(5), tostring(jump.duration)))
    end,
}"#;

#[test]
fn evaluate_and_duration_read_the_default_an_override_and_fall_back_from_a_stale_kind() {
    // The default: ease out from 0,0 to 1,1.
    assert_eq!(
        run(JUMP, BTreeMap::new()),
        ["userdata 0.0000 0.7500 1.0000 1.0000 1.0"]
    );
    // An override replaces the whole curve.
    let saved = curve(&[
        (0.0, 2.0, CurveEase::Linear),
        (1.0, 4.0, CurveEase::Step),
        (4.0, 10.0, CurveEase::Linear),
    ]);
    assert_eq!(
        run(JUMP, BTreeMap::from([("jump".to_owned(), saved)])),
        ["userdata 2.0000 3.0000 4.0000 10.0000 4.0"]
    );
    // A value of another kind left from an older declaration is ignored.
    for stale in [
        PropertyValue::Number(3.0),
        PropertyValue::NumberList(vec![0.0, 1.0]),
    ] {
        assert_eq!(
            run(JUMP, BTreeMap::from([("jump".to_owned(), stale)])),
            ["userdata 0.0000 0.7500 1.0000 1.0000 1.0"]
        );
    }
}

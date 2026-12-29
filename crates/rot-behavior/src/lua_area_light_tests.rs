//! A script reads and writes an Area Light's size and range during Play.
use crate::timeline_property_fields_tests::attach_lua;
use crate::visual_script_runtime_fields_tests::scene as field_scene;
use crate::{Engine, Limits, Runtime};
use rot_scene::{AreaShape, LightKind};

const LIGHT: &str = "light-component";

/// One tick of a script on an Area Light of the field's shape.
fn tick(field: &str, body: &str) -> Result<Runtime, String> {
    let entry = rot_assets::runtime_fields::runtime_field("light", field).unwrap();
    let mut scene = field_scene(entry);
    let script = format!(
        "return {{ on_update = function(o, props, dt, host)\n\
         local light = host.self:component(\"Light\")\n{body}\nend }}"
    );
    attach_lua(&mut scene, "subject", &script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine
        .step(&mut runtime)
        .map_err(|error| error.to_string())?;
    Ok(runtime)
}

fn failure(field: &str, body: &str) -> String {
    tick(field, body).map(drop).unwrap_err()
}

#[test]
fn a_script_sizes_an_area_light_and_the_frame_draws_it() {
    let runtime = tick(
        "kind.shape.width",
        "assert(light.width == 2 and light.height == 1 and light.radius == nil)\n\
         assert(light.range == 5 and light.spot_angle == nil)\n\
         light:set_width(4)\nlight:set_height(0.5)\nlight:set_range(9)",
    )
    .unwrap();
    let overrides = runtime.visual_overrides_snapshot().unwrap();
    let light = &overrides.lights[LIGHT];
    assert_eq!(
        (light.width, light.height, light.radius),
        (Some(4.0), Some(0.5), None)
    );
    let LightKind::Area { shape, range, .. } = light.shape(&rot_scene::Light::area(None).kind)
    else {
        unreachable!()
    };
    assert_eq!(range, 9.0);
    assert_eq!(
        shape,
        AreaShape::Rectangle {
            width: 4.0,
            height: 0.5
        }
    );

    let runtime = tick(
        "kind.shape.radius",
        "assert(light.radius == 1 and light.width == nil)\nlight:set_radius(2.5)",
    )
    .unwrap();
    let overrides = runtime.visual_overrides_snapshot().unwrap();
    assert_eq!(overrides.lights[LIGHT].radius, Some(2.5));
}

#[test]
fn a_size_the_light_does_not_have_or_out_of_range_is_refused_by_name() {
    for (field, body, wanted) in [
        (
            "kind.shape.radius",
            "light:set_width(1)",
            "requires a rectangle area Light",
        ),
        (
            "kind.shape.width",
            "light:set_radius(1)",
            "requires a disc area Light",
        ),
        (
            "kind.shape.width",
            "light:set_height(0)",
            "must be between 0.01 and 1000",
        ),
        (
            "kind.range",
            "light:set_width(1)",
            "requires a rectangle area Light",
        ),
        ("kind.shape.width", "light:set_spot_angle(20)", "spot"),
    ] {
        let error = failure(field, body);
        assert!(error.contains(wanted), "{field} {body}: {error}");
    }
}

//! Animation stacks written by the in-test writer: a triangle "Tri" at the
//! root with an empty "Bone" under it, animated by curves on either.
use super::*;
use serde_json::Value;

const SECOND: f64 = 46_186_158_000.;
const LINEAR: i32 = 0x4;
const CONSTANT: i32 = 0x2;
const CUBIC: i32 = 0x8;

/// One curve's records.
#[derive(Clone)]
struct Keys {
    times: Vec<i64>,
    values: Vec<f32>,
    flags: Vec<i32>,
    data: Vec<f32>,
    counts: Vec<i32>,
}

fn ticks(seconds: &[f64]) -> Vec<i64> {
    seconds
        .iter()
        .map(|s| (s * SECOND).round() as i64)
        .collect()
}

/// Every key with the same interpolation flags and attribute data.
fn keys(flag: i32, seconds: &[f64], values: &[f32], data: [f32; 4]) -> Keys {
    Keys {
        times: ticks(seconds),
        values: values.to_vec(),
        flags: vec![flag],
        data: data.to_vec(),
        counts: vec![seconds.len() as i32],
    }
}

fn linear(seconds: &[f64], values: &[f32]) -> Keys {
    keys(LINEAR | 0x100, seconds, values, [0.; 4])
}

/// Curves on one property of one object: (axis, keys) with axis "X".."Z".
struct Channel {
    target: i64,
    property: &'static str,
    axes: Vec<(&'static str, Keys)>,
}

fn channel(target: i64, property: &'static str, axes: Vec<(&'static str, Keys)>) -> Channel {
    Channel {
        target,
        property,
        axes,
    }
}

struct Stack {
    name: &'static str,
    /// LocalStart and LocalStop in seconds.
    span: Option<(f64, f64)>,
    layers: Vec<Vec<Channel>>,
}

fn stack(name: &'static str, span: Option<(f64, f64)>, channels: Vec<Channel>) -> Stack {
    Stack {
        name,
        span,
        layers: vec![channels],
    }
}

fn curve_record(id: i64, keys: &Keys) -> Node {
    n(
        "AnimationCurve",
        vec![Property::I64(id), class_name("", "AnimCurve"), s("")],
        vec![
            n("Default", vec![Property::F64(0.)], vec![]),
            n("KeyVer", vec![Property::I32(4008)], vec![]),
            n("KeyTime", vec![Property::I64s(keys.times.clone())], vec![]),
            n(
                "KeyValueFloat",
                vec![Property::F32s(keys.values.clone())],
                vec![],
            ),
            n(
                "KeyAttrFlags",
                vec![Property::I32s(keys.flags.clone())],
                vec![],
            ),
            n(
                "KeyAttrDataFloat",
                vec![Property::F32s(keys.data.clone())],
                vec![],
            ),
            n(
                "KeyAttrRefCount",
                vec![Property::I32s(keys.counts.clone())],
                vec![],
            ),
        ],
    )
}

/// Tri (id 1) at the root, Bone (id 2) under it, a material (id 30) on
/// Tri, and the stacks.
fn animated(settings: Node, tri: Vec<Node>, bone: Vec<Node>, stacks: Vec<Stack>) -> Vec<u8> {
    let mut objects = vec![
        geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
        model(1, "Tri", "Mesh", tri),
        model(2, "Bone", "Null", bone),
        material(30, "Paint", "Lambert", vec![]),
    ];
    let mut connections = vec![connect(1, 0), connect(10, 1), connect(2, 1), connect(30, 1)];
    let mut next = 1000;
    let mut id = || {
        next += 1;
        next
    };
    for stack in stacks {
        let stack_id = id();
        let mut list = Vec::new();
        if let Some((start, stop)) = stack.span {
            list.push(p(
                "LocalStart",
                "KTime",
                vec![Property::I64((start * SECOND).round() as i64)],
            ));
            list.push(p(
                "LocalStop",
                "KTime",
                vec![Property::I64((stop * SECOND).round() as i64)],
            ));
        }
        objects.push(n(
            "AnimationStack",
            vec![
                Property::I64(stack_id),
                class_name(stack.name, "AnimStack"),
                s(""),
            ],
            vec![props(list)],
        ));
        for (number, channels) in stack.layers.into_iter().enumerate() {
            let layer_id = id();
            objects.push(n(
                "AnimationLayer",
                vec![
                    Property::I64(layer_id),
                    class_name(&format!("Layer{number}"), "AnimLayer"),
                    s(""),
                ],
                vec![],
            ));
            connections.push(connect(layer_id, stack_id));
            for channel in channels {
                let node_id = id();
                objects.push(n(
                    "AnimationCurveNode",
                    vec![
                        Property::I64(node_id),
                        class_name("T", "AnimCurveNode"),
                        s(""),
                    ],
                    vec![props(vec![])],
                ));
                connections.push(connect(node_id, layer_id));
                connections.push(connect_property(node_id, channel.target, channel.property));
                for (axis, keys) in channel.axes {
                    let curve_id = id();
                    objects.push(curve_record(curve_id, &keys));
                    connections.push(connect_property(curve_id, node_id, &format!("d|{axis}")));
                }
            }
        }
    }
    file(settings, objects, connections)
}

fn z_up_cm() -> Node {
    global_settings(vec![
        pi("UpAxis", 2),
        pi("FrontAxis", 1),
        pi("FrontAxisSign", -1),
        p1("UnitScaleFactor", 1.0),
        p1("CustomFrameRate", 10.0),
    ])
}

/// Y up in centimetres, so 100 units are a metre.
fn y_up_cm_10_fps() -> Node {
    global_settings(vec![
        p1("UnitScaleFactor", 1.0),
        p1("CustomFrameRate", 10.0),
    ])
}

/// A clip's payload tracks by (node path, property).
fn tracks(decoded: &glb::DecodedModel, clip: &str) -> BTreeMap<(String, String), Value> {
    let id = &decoded.info.clips[clip].id;
    let payload: Value = serde_json::from_slice(&decoded.clips[id]).unwrap();
    payload["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| {
            (
                (
                    track["node"].as_str().unwrap().to_owned(),
                    track["property"].as_str().unwrap().to_owned(),
                ),
                track.clone(),
            )
        })
        .collect()
}

use std::collections::BTreeMap;

fn times(track: &Value) -> Vec<f64> {
    track["times"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_f64().unwrap())
        .collect()
}

fn values(track: &Value) -> Vec<Vec<f64>> {
    track["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            v.as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_f64().unwrap())
                .collect()
        })
        .collect()
}

/// The value of a track at one of its key times.
fn at(track: &Value, time: f64) -> Vec<f64> {
    let index = times(track)
        .iter()
        .position(|t| (t - time).abs() < 1e-6)
        .unwrap_or_else(|| panic!("no key at {time}: {:?}", times(track)));
    values(track)[index].clone()
}

fn local_rotation(info: &ModelInfo, path: &str) -> DQuat {
    let [x, y, z] = info.nodes[path].rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x)
}

fn turn(a: DQuat, b: DQuat) -> f64 {
    let q = a.normalize().conjugate() * b.normalize();
    2. * q.xyz().length().atan2(q.w.abs())
}

/// The static import of the same file with these `Lcl` values.
fn statically(settings: Node, tri: Vec<Node>, bone: Vec<Node>) -> ModelInfo {
    decode(&animated(settings, tri, bone, vec![])).info
}

fn warnings_of(bytes: &[u8]) -> Vec<String> {
    decode(bytes).info.warnings
}

fn failure(bytes: &[u8]) -> String {
    convert(bytes).unwrap_err().to_string()
}

// ------------------------------------------------------------------ tests

#[test]
fn keys_land_where_the_static_import_puts_the_same_pose() {
    // Rotation order ZXY with pre- and post-rotation and a rotation pivot
    // on the root (in a Y-up metre file) and on a child (in a Z-up
    // centimetre file, where the axis change sits on the root).
    let fixed = || {
        vec![
            pi("RotationOrder", 4),
            p3("PreRotation", [10., 20., 30.]),
            p3("PostRotation", [5., 0., -15.]),
            p3("RotationPivot", [0.5, 0., 0.]),
        ]
    };
    let with = |translation: [f64; 3], rotation: [f64; 3]| {
        let mut list = fixed();
        list.push(p3("Lcl Translation", translation));
        list.push(p3("Lcl Rotation", rotation));
        list
    };
    let rest = with([1., 2., 3.], [0., 0., 0.]);
    let channels = |target| {
        vec![
            channel(
                target,
                "Lcl Rotation",
                vec![
                    ("X", linear(&[0., 1.], &[0., 40.])),
                    ("Y", linear(&[0., 1.], &[0., -25.])),
                    ("Z", linear(&[0., 1.], &[0., 70.])),
                ],
            ),
            // Only Y: X and Z keep the rest values 1 and 3.
            channel(
                target,
                "Lcl Translation",
                vec![("Y", linear(&[0., 1.], &[2., 5.]))],
            ),
        ]
    };
    for (settings, target, path) in [
        (y_up_cm_10_fps as fn() -> Node, 1, "Tri"),
        (z_up_cm, 2, "Tri/Bone"),
    ] {
        let (tri, bone) = if target == 1 {
            (rest.clone(), vec![])
        } else {
            (vec![], rest.clone())
        };
        let bytes = animated(
            settings(),
            tri.clone(),
            bone.clone(),
            vec![stack("Turn", Some((0., 1.)), channels(target))],
        );
        let decoded = decode(&bytes);
        // Three axes turning together over ten frames leave the quaternion
        // arc between the two keys, so frame keys follow the Euler curves.
        assert_eq!(
            decoded.info.warnings,
            ["Animation \"Turn\": rotation keys added at 10 fps to follow its Euler curves."]
        );
        assert_eq!(decoded.info.clips["Turn"].duration, 1.0);
        let tracks = tracks(&decoded, "Turn");
        let rotation = &tracks[&(path.to_owned(), "rotation".to_owned())];
        let translation = &tracks[&(path.to_owned(), "translation".to_owned())];
        assert_eq!(rotation["interpolation"], "linear");
        assert_eq!(times(rotation).len(), 11);
        for (time, pose) in [
            (0., rest.clone()),
            (0.5, with([1., 3.5, 3.], [20., -12.5, 35.])),
            (1., with([1., 5., 3.], [40., -25., 70.])),
        ] {
            let (tri, bone) = if target == 1 {
                (pose, vec![])
            } else {
                (vec![], pose)
            };
            let info = statically(settings(), tri, bone);
            let expected_rotation = local_rotation(&info, path);
            let expected_translation =
                DVec3::from_array(info.nodes[path].translation.map(f64::from));
            let got = DQuat::from_slice(&at(rotation, time));
            assert!(
                turn(got, expected_rotation) < 1e-5,
                "{path} at {time}: {got} vs {expected_rotation}"
            );
            let got = DVec3::from_slice(&at(translation, time));
            assert!(
                (got - expected_translation).abs().max_element() < 1e-5,
                "{path} at {time}: {got} vs {expected_translation}"
            );
        }
    }
}

#[test]
fn time_unit_and_stack_span_set_the_clip() {
    // Keys from 1 s to 3 s, stack span 1 s to 2.5 s: the clip starts at the
    // span's start and lasts 1.5 s; the last key is sampled at the end.
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Slide",
            Some((1., 2.5)),
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", linear(&[1., 2., 3.], &[0., 100., 300.]))],
            )],
        )],
    );
    let decoded = decode(&bytes);
    assert_eq!(decoded.info.clips["Slide"].duration, 1.5);
    let tracks = tracks(&decoded, "Slide");
    let track = &tracks[&("Tri/Bone".to_owned(), "translation".to_owned())];
    assert_eq!(times(track), [0., 1., 1.5]);
    // Centimetres: 100 units are a metre.
    let xs: Vec<f64> = values(track).iter().map(|v| v[0]).collect();
    assert!((xs[0] - 0.).abs() < 1e-6 && (xs[1] - 1.).abs() < 1e-6);
    assert!((xs[2] - 2.).abs() < 1e-6, "{xs:?}");
    // Without a span the keys set it.
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Keys",
            None,
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", linear(&[1., 3.], &[0., 100.]))],
            )],
        )],
    );
    assert_eq!(decode(&bytes).info.clips["Keys"].duration, 2.0);
}

#[test]
fn rotations_stay_in_one_hemisphere_and_follow_long_euler_turns() {
    // Z turns 0, 170, 340 degrees: each step is short, but 340 degrees is
    // close to -20, so a sign flip between keys would take the long way.
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![
            stack(
                "Spin",
                Some((0., 0.2)),
                vec![channel(
                    2,
                    "Lcl Rotation",
                    vec![("Z", linear(&[0., 0.1, 0.2], &[0., 170., 340.]))],
                )],
            ),
            // 270 degrees in one 1 s segment: the short arc would turn
            // back 90 degrees, so keys are added at the frame rate.
            stack(
                "Long",
                Some((0., 1.)),
                vec![channel(
                    2,
                    "Lcl Rotation",
                    vec![("Z", linear(&[0., 1.], &[0., 270.]))],
                )],
            ),
        ],
    );
    let decoded = decode(&bytes);
    let spin = &tracks(&decoded, "Spin")[&("Tri/Bone".to_owned(), "rotation".to_owned())];
    let keys: Vec<DQuat> = values(spin).iter().map(|v| DQuat::from_slice(v)).collect();
    assert!(
        keys.windows(2).all(|pair| pair[0].dot(pair[1]) > 0.),
        "{keys:?}"
    );
    assert!(!decoded
        .info
        .warnings
        .iter()
        .any(|w| w.contains("\"Spin\": rotation keys added")));
    let long = &tracks(&decoded, "Long")[&("Tri/Bone".to_owned(), "rotation".to_owned())];
    assert_eq!(times(long).len(), 11, "{:?}", times(long));
    let middle = DQuat::from_slice(&at(long, 0.5));
    let expected = DQuat::from_rotation_z(135_f64.to_radians());
    assert!(turn(middle, expected) < 1e-5, "{middle}");
    assert!(decoded.info.warnings.contains(
        &"Animation \"Long\": rotation keys added at 10 fps to follow its Euler curves.".to_owned()
    ));
}

#[test]
fn constant_keys_step_and_curved_keys_resample_with_one_warning() {
    let x = |keys: Keys| channel(2, "Lcl Translation", vec![("X", keys)]);
    // All constant: one step track with the key times.
    let step = keys(CONSTANT, &[0., 0.5, 1.], &[0., 100., 200.], [0.; 4]);
    // Constant then linear: the jump becomes a 1 ms ramp before 0.5 s.
    let mixed = Keys {
        flags: vec![CONSTANT, LINEAR],
        data: vec![0.; 8],
        counts: vec![1, 2],
        ..keys(0, &[0., 0.5, 1.], &[0., 100., 200.], [0.; 4])
    };
    // Cubic keys on a line, with slopes on that line (200 cm per second):
    // resampled at 10 fps onto the same line.
    let on_line = keys(CUBIC, &[0., 1.], &[0., 200.], [200., 200., 0., 0.]);
    // Cubic keys with flat tangents ease in and out.
    let eased = keys(CUBIC, &[0., 1.], &[0., 100.], [0., 0., 0., 0.]);
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![
            stack("Step", Some((0., 1.)), vec![x(step)]),
            stack("Mixed", Some((0., 1.)), vec![x(mixed)]),
            stack("Line", Some((0., 1.)), vec![x(on_line)]),
            stack("Ease", Some((0., 1.)), vec![x(eased)]),
        ],
    );
    let decoded = decode(&bytes);
    let track = |clip: &str| {
        tracks(&decoded, clip)[&("Tri/Bone".to_owned(), "translation".to_owned())].clone()
    };
    let step = track("Step");
    assert_eq!(step["interpolation"], "step");
    assert_eq!(times(&step), [0., 0.5, 1.]);
    let mixed = track("Mixed");
    assert_eq!(mixed["interpolation"], "linear");
    assert_eq!(times(&mixed).len(), 4, "{:?}", times(&mixed));
    assert!((at(&mixed, 0.499)[0] - 0.).abs() < 1e-6);
    assert!((at(&mixed, 0.5)[0] - 1.).abs() < 1e-6);
    let line = track("Line");
    assert_eq!(times(&line).len(), 11);
    for (time, value) in times(&line).iter().zip(values(&line)) {
        assert!((value[0] - 2. * time).abs() < 1e-5, "{time}: {value:?}");
    }
    let ease = track("Ease");
    // Hermite with flat ends: 3s^2 - 2s^3 of one metre.
    assert!((at(&ease, 0.5)[0] - 0.5).abs() < 1e-6);
    assert!(
        (at(&ease, 0.2)[0] - 0.104).abs() < 1e-6,
        "{:?}",
        at(&ease, 0.2)
    );
    let warnings = &decoded.info.warnings;
    for clip in ["Line", "Ease"] {
        let expected =
            format!("Animation \"{clip}\": curved keys resampled at 10 fps. Check the motion: curve shapes are verified only for linear keys.");
        assert!(warnings.contains(&expected), "{warnings:?}");
    }
    assert!(!warnings.iter().any(|w| w.contains("\"Step\"")));
    assert_eq!(
        warnings
            .iter()
            .filter(|w| w.contains("\"Mixed\""))
            .collect::<Vec<_>>(),
        ["Animation \"Mixed\": stepped keys in a linear track become 1 ms ramps."]
    );
}

#[test]
fn extra_layers_and_curves_off_model_transforms_warn_and_skip() {
    let layered = Stack {
        name: "Walk",
        span: Some((0., 1.)),
        layers: vec![
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", linear(&[0., 1.], &[0., 100.]))],
            )],
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", linear(&[0., 1.], &[0., -500.]))],
            )],
        ],
    };
    let colour = stack(
        "Tint",
        Some((0., 1.)),
        vec![
            channel(
                30,
                "DiffuseColor",
                vec![("X", linear(&[0., 1.], &[0., 1.]))],
            ),
            channel(2, "Visibility", vec![("X", linear(&[0., 1.], &[0., 1.]))]),
            channel(
                2,
                "Lcl Scaling",
                ["X", "Y", "Z"]
                    .map(|axis| (axis, linear(&[0., 1.], &[1., 2.])))
                    .to_vec(),
            ),
        ],
    );
    // A stack whose only curves are off model transforms, one with no span
    // and a single key, and weighted cubic tangents.
    let only_colour = stack(
        "Glow",
        Some((0., 1.)),
        vec![channel(
            30,
            "DiffuseColor",
            vec![("X", linear(&[0., 1.], &[0., 1.]))],
        )],
    );
    let still = stack(
        "Still",
        None,
        vec![channel(
            2,
            "Lcl Translation",
            vec![("X", linear(&[0.5], &[1.]))],
        )],
    );
    let weighted = stack(
        "Heavy",
        Some((0., 1.)),
        vec![channel(
            2,
            "Lcl Translation",
            vec![(
                "X",
                keys(CUBIC | 0x0300_0000, &[0., 1.], &[0., 1.], [0.; 4]),
            )],
        )],
    );
    let decoded = decode(&animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![layered, colour, only_colour, still, weighted],
    ));
    let warnings = &decoded.info.warnings;
    for expected in [
        "Animation \"Walk\": blended layers \"Layer1\" skipped; only the first layer imports.",
        "Animation \"Tint\": curves on \"DiffuseColor\" of \"Paint\" skipped; only model \
         translation, rotation and scale import.",
        "Animation \"Tint\": curves on \"Visibility\" of \"Bone\" skipped; only model \
         translation, rotation and scale import.",
        "Animation \"Glow\" has no transform curves; the clip is skipped.",
        "Animation \"Still\" has no length; the clip is skipped.",
        "Animation \"Heavy\": tangent weights and TCB settings ignored.",
        "Animation \"Heavy\": curved keys resampled at 10 fps. Check the motion: curve shapes are verified only for linear keys.",
    ] {
        assert!(
            warnings.iter().any(|w| w == expected),
            "{expected}: {warnings:?}"
        );
    }
    assert_eq!(
        decoded.info.clips.keys().collect::<Vec<_>>(),
        ["Heavy", "Tint", "Walk"]
    );
    // The first layer imports; the second does not move it.
    let walk = &tracks(&decoded, "Walk")[&("Tri/Bone".to_owned(), "translation".to_owned())];
    assert!((at(walk, 1.)[0] - 1.).abs() < 1e-6);
    // The clip keeps its transform curves.
    assert_eq!(
        tracks(&decoded, "Tint").keys().cloned().collect::<Vec<_>>(),
        [("Tri/Bone".to_owned(), "scale".to_owned())]
    );
}

#[test]
fn broken_curves_and_clips_beyond_the_limits_fail_by_name() {
    let one = |keys: Keys| {
        animated(
            y_up_cm_10_fps(),
            vec![],
            vec![],
            vec![stack(
                "Bad",
                Some((0., 1.)),
                vec![channel(2, "Lcl Translation", vec![("X", keys)])],
            )],
        )
    };
    let good = linear(&[0., 0.5, 1.], &[0., 1., 2.]);
    let cases = [
        (
            Keys {
                values: vec![0., 1.],
                ..good.clone()
            },
            "has 3 key times and 2 values",
        ),
        (
            Keys {
                values: vec![0., f32::NAN, 1.],
                ..good.clone()
            },
            "non-finite key value",
        ),
        (
            Keys {
                times: ticks(&[0., 0.75, 0.5]),
                ..good.clone()
            },
            "key times that do not increase",
        ),
        (
            Keys {
                times: ticks(&[0., 0.5, 0.5]),
                ..good.clone()
            },
            "key times that do not increase",
        ),
        (
            Keys {
                flags: vec![0x1],
                ..good.clone()
            },
            "key interpolation 0x1",
        ),
        (
            Keys {
                counts: vec![2],
                ..good.clone()
            },
            "key attributes for fewer keys",
        ),
        (
            Keys {
                counts: vec![4],
                ..good.clone()
            },
            "key attributes for more keys",
        ),
        (
            Keys {
                data: vec![],
                ..good.clone()
            },
            "malformed key attributes",
        ),
        (
            linear(
                &(0..1025).map(|i| f64::from(i) / 1024.).collect::<Vec<_>>(),
                &[0.; 1025],
            ),
            "1025 keys; Rot holds at most 1024 per track",
        ),
    ];
    for (keys, expected) in cases {
        let message = failure(&one(keys));
        assert!(message.contains("FBX animation \"Bad\""), "{message}");
        assert!(message.contains(expected), "{expected}: {message}");
    }
    // Longer than 600 s.
    let long = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Epic",
            Some((0., 601.)),
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", linear(&[0., 1.], &[0., 1.]))],
            )],
        )],
    );
    let message = failure(&long);
    assert!(message.contains("\"Epic\": lasts 601.0 s"), "{message}");
    // Curved keys over 200 s at 10 fps need 2000 keys on one track.
    let curved = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Slow",
            Some((0., 200.)),
            vec![channel(
                2,
                "Lcl Translation",
                vec![("X", keys(CUBIC, &[0., 200.], &[0., 1.], [0.; 4]))],
            )],
        )],
    );
    let message = failure(&curved);
    assert!(message.contains("\"Slow\" on \"Bone\""), "{message}");
    assert!(message.contains("1024"), "{message}");
    // Scale beyond Rot's range.
    let huge = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Grow",
            Some((0., 1.)),
            vec![channel(
                2,
                "Lcl Scaling",
                vec![("X", linear(&[0., 1.], &[1., 5000.]))],
            )],
        )],
    );
    let message = failure(&huge);
    assert!(message.contains("\"Grow\" on \"Bone\""), "{message}");
    // More stacks than a model holds clips.
    let many: Vec<Stack> = (0..=glb::MAX_MODEL_CLIPS)
        .map(|_| stack("Clip", Some((0., 1.)), vec![]))
        .collect();
    let message = failure(&animated(y_up_cm_10_fps(), vec![], vec![], many));
    assert!(message.contains("257 animation stacks"), "{message}");
}

/// `bones` empties at the root, each with linear curves on the named
/// properties' X axes, keyed at `keys` times.
fn many_bones(bones: usize, properties: &[&'static str], keys: usize) -> Vec<u8> {
    let mut objects = vec![
        geometry(10, "Tri", &TRIANGLE, &[0, 1, !2], vec![]),
        model(1, "Tri", "Mesh", vec![]),
        n(
            "AnimationStack",
            vec![Property::I64(20), class_name("Crowd", "AnimStack"), s("")],
            vec![props(vec![
                p("LocalStart", "KTime", vec![Property::I64(0)]),
                p("LocalStop", "KTime", vec![Property::I64(SECOND as i64)]),
            ])],
        ),
        n(
            "AnimationLayer",
            vec![Property::I64(21), class_name("Base", "AnimLayer"), s("")],
            vec![],
        ),
    ];
    let mut connections = vec![connect(1, 0), connect(10, 1), connect(21, 20)];
    let seconds: Vec<f64> = (0..keys).map(|i| i as f64 / (keys - 1) as f64).collect();
    let values: Vec<f32> = (0..keys).map(|i| 1. + i as f32 / keys as f32).collect();
    let mut id = 100_000;
    for bone in 0..bones {
        let bone_id = 1000 + bone as i64;
        objects.push(model(bone_id, &format!("B{bone}"), "Null", vec![]));
        connections.push(connect(bone_id, 0));
        for property in properties {
            id += 2;
            objects.push(n(
                "AnimationCurveNode",
                vec![Property::I64(id), class_name("T", "AnimCurveNode"), s("")],
                vec![],
            ));
            connections.push(connect(id, 21));
            connections.push(connect_property(id, bone_id, property));
            objects.push(curve_record(id + 1, &linear(&seconds, &values)));
            connections.push(connect_property(id + 1, id, "d|X"));
        }
    }
    file(y_up_cm_10_fps(), objects, connections)
}

#[test]
fn clips_with_more_tracks_or_keys_than_rot_holds_fail_by_name() {
    let message = failure(&many_bones(
        257,
        &["Lcl Translation", "Lcl Rotation", "Lcl Scaling"],
        2,
    ));
    assert!(
        message.contains("\"Crowd\": has more than 768 tracks"),
        "{message}"
    );
    let message = failure(&many_bones(65, &["Lcl Translation"], 1024));
    assert!(
        message.contains("\"Crowd\": has more than 65536 keys"),
        "{message}"
    );
}

#[test]
fn animated_scale_under_children_that_inherit_scale_otherwise_fails_by_name() {
    // Bone inherits RrSs; non-uniform animated scale on its parent breaks it.
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![pi("InheritType", 0)],
        vec![stack(
            "Squash",
            Some((0., 1.)),
            vec![channel(
                1,
                "Lcl Scaling",
                vec![("Y", linear(&[0., 1.], &[1., 0.5]))],
            )],
        )],
    );
    let message = failure(&bytes);
    assert!(message.contains("\"Bone\" inherits scale"), "{message}");
    // Uniform scale is fine for RrSs.
    let uniform = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![pi("InheritType", 0)],
        vec![stack(
            "Grow",
            Some((0., 1.)),
            vec![channel(
                1,
                "Lcl Scaling",
                vec![
                    ("X", linear(&[0., 1.], &[1., 2.])),
                    ("Y", linear(&[0., 1.], &[1., 2.])),
                    ("Z", linear(&[0., 1.], &[1., 2.])),
                ],
            )],
        )],
    );
    assert!(warnings_of(&uniform).is_empty());
}

#[test]
fn truncated_and_byte_flipped_animated_files_never_panic() {
    let bytes = animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![stack(
            "Wave",
            Some((0., 1.)),
            vec![
                channel(
                    2,
                    "Lcl Rotation",
                    vec![("Z", keys(CUBIC, &[0., 1.], &[0., 90.], [10., 0., 0., 0.]))],
                ),
                channel(
                    2,
                    "Lcl Translation",
                    vec![("X", linear(&[0., 1.], &[0., 1.]))],
                ),
            ],
        )],
    );
    assert!(!decode(&bytes).info.clips.is_empty());
    damaged_inputs_never_panic(&bytes, 1, &[0xff, 0x01, 0x80]);
}

#[test]
fn truncated_and_byte_flipped_blender_animated_file_never_panics() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/fbx/animated_arm.fbx"
    );
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(decode(&bytes).info.clips.len(), 2);
    // Prefixes every 997 bytes and flips every 89th byte keep the debug run
    // short; the written-file test flips every byte.
    for end in (0..bytes.len()).step_by(997) {
        decode_any(&bytes[..end]);
    }
    let mut copy = bytes.clone();
    for index in (0..copy.len()).step_by(89) {
        copy[index] ^= 0xff;
        decode_any(&copy);
        copy[index] ^= 0xff;
    }
}

#[test]
fn a_step_key_inside_a_linear_track_warns_once_per_clip() {
    // Constant then linear on two axes: two 1 ms ramps, one warning.
    let mixed = || Keys {
        flags: vec![CONSTANT, LINEAR],
        data: vec![0.; 8],
        counts: vec![1, 2],
        ..keys(0, &[0., 0.5, 1.], &[0., 100., 200.], [0.; 4])
    };
    // A constant key that holds the same value makes no ramp.
    let level = Keys {
        flags: vec![CONSTANT, LINEAR],
        data: vec![0.; 8],
        counts: vec![1, 2],
        ..keys(0, &[0., 0.5, 1.], &[100., 100., 200.], [0.; 4])
    };
    let x = |name, axes| {
        stack(
            name,
            Some((0., 1.)),
            vec![channel(2, "Lcl Translation", axes)],
        )
    };
    let decoded = decode(&animated(
        y_up_cm_10_fps(),
        vec![],
        vec![],
        vec![
            x("Mixed", vec![("X", mixed()), ("Y", mixed())]),
            x("Level", vec![("X", level)]),
            x(
                "Step",
                vec![(
                    "X",
                    keys(CONSTANT, &[0., 0.5, 1.], &[0., 100., 200.], [0.; 4]),
                )],
            ),
            x("Line", vec![("X", linear(&[0., 1.], &[0., 100.]))]),
        ],
    ));
    let warnings = &decoded.info.warnings;
    let expected = "Animation \"Mixed\": stepped keys in a linear track become 1 ms ramps.";
    assert_eq!(
        warnings.iter().filter(|w| *w == expected).count(),
        1,
        "{warnings:?}"
    );
    assert!(
        !warnings
            .iter()
            .any(|w| ["\"Level\"", "\"Step\"", "\"Line\""]
                .iter()
                .any(|clip| w.contains(clip))),
        "{warnings:?}"
    );
    // The ramp itself stays.
    let mixed = &tracks(&decoded, "Mixed")[&("Tri/Bone".to_owned(), "translation".to_owned())];
    assert_eq!(mixed["interpolation"], "linear");
    assert!((at(mixed, 0.499)[0] - 0.).abs() < 1e-6);
    assert!((at(mixed, 0.5)[0] - 1.).abs() < 1e-6);
}

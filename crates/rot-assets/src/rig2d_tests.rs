use super::*;
use crate::AssetKind;

/// A picture from rows of text: `#` is opaque and anything else see-through,
/// each letter `scale` by `scale` pixels.
fn picture(rows: &[&str], scale: usize) -> ([u32; 2], Vec<u8>) {
    let (wide, high) = (rows[0].len() * scale, rows.len() * scale);
    let mut rgba = vec![0; wide * high * 4];
    for y in 0..high {
        for x in 0..wide {
            if rows[y / scale].as_bytes()[x / scale] == b'#' {
                rgba[(y * wide + x) * 4 + 3] = 255;
            }
        }
    }
    ([wide as u32, high as u32], rgba)
}

fn rig_of(rows: &[&str], scale: usize, detail: u32) -> Rig2d {
    let (size, rgba) = picture(rows, scale);
    let picture = RigPicture {
        size,
        rgba: &rgba,
        rect: [0, 0, size[0], size[1]],
    };
    let rig = Rig2d::from_picture(&picture, RigSettings { detail, alpha: 10 }).unwrap();
    covers(&rig, &picture);
    rig
}

fn doubled(rig: &Rig2d, corners: [u32; 3]) -> f64 {
    let [a, b, c] = corners.map(|corner| rig.points[corner as usize].map(f64::from));
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Triangles that hold a place, edges included.
fn holding(rig: &Rig2d, p: [f64; 2]) -> usize {
    let side =
        |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    (rig.triangles.iter())
        .filter(|corners| {
            let [a, b, c] = corners.map(|corner| rig.points[corner as usize].map(f64::from));
            let sides = [side(a, b), side(b, c), side(c, a)];
            sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
        })
        .count()
}

/// Every opaque pixel is under exactly one triangle, and the triangles do
/// not lie over each other.
fn covers(rig: &Rig2d, picture: &RigPicture<'_>) {
    let [left, top, wide, high] = picture.rect;
    for y in 0..high {
        for x in 0..wide {
            let at = ((top + y) * picture.size[0] + left + x) as usize * 4 + 3;
            // Off the lines between whole pixels.
            let p = [f64::from(x) + 0.4871, f64::from(y) + 0.5237];
            let held = holding(rig, p);
            assert!(held < 2, "two triangles over pixel {x} {y}");
            if picture.rgba[at] >= rig.settings.alpha {
                assert_eq!(held, 1, "pixel {x} {y} is cut off");
            }
        }
    }
    for corners in &rig.triangles {
        assert!(doubled(rig, *corners) > 0.0, "a flat or turned triangle");
    }
}

fn bone(name: &str, parent: Option<&str>, from: [f32; 2], to: [f32; 2]) -> RigBone {
    RigBone {
        name: name.into(),
        parent: parent.map(str::to_owned),
        from,
        to,
        order: 0,
    }
}

const RING: [&str; 7] = [
    ".......", ".#####.", ".#...#.", ".#...#.", ".#...#.", ".#####.", ".......",
];

#[test]
fn a_hole_stays_open_and_has_an_outline_of_its_own() {
    let rig = rig_of(&RING, 8, 5);
    assert_eq!(rig.outline.len(), 2);
    assert_eq!(holding(&rig, [28.1, 28.2]), 0, "the middle is open");
    // A hole of a few pixels is filled: it would only cost points.
    let (size, mut rgba) = picture(&["####", "####", "####", "####"], 12);
    rgba[(24 * 48 + 24) * 4 + 3] = 0;
    let picture = RigPicture {
        size,
        rgba: &rgba,
        rect: [0, 0, 48, 48],
    };
    let rig = Rig2d::from_picture(&picture, RigSettings::default()).unwrap();
    assert_eq!(rig.outline.len(), 1);
}

#[test]
fn one_pixel_makes_two_triangles() {
    let rig = rig_of(&["#"], 1, 5);
    assert_eq!((rig.points.len(), rig.triangles.len()), (4, 2));
    // In the middle of an empty picture its outline has room around it.
    let rig = rig_of(&["...", ".#.", "..."], 1, 10);
    assert!(rig.triangles.len() >= 2);
}

#[test]
fn two_islands_stay_apart_and_each_follows_its_own_bone() {
    let mut rig = rig_of(&["##..##", "##..##", "##..##"], 10, 5);
    assert_eq!(rig.outline.len(), 2);
    rig.bones = vec![bone("left", None, [10.0, 2.0], [10.0, 28.0])];
    rig.set_weights();
    // No way leads to the right part, so it takes the nearest bone whole.
    assert!(rig.weights.iter().all(|shares| shares == &[(0, 1.0)]));
    rig.bones
        .push(bone("right", None, [50.0, 2.0], [50.0, 28.0]));
    rig.set_weights();
    for (point, shares) in rig.points.iter().zip(&rig.weights) {
        let own = u32::from(point[0] > 30.0);
        assert_eq!(shares, &[(own, 1.0)], "{point:?}");
    }
}

/// A body with an arm hanging beside it, one letter apart.
const ARM: [&str; 9] = [
    "########..",
    "########..",
    "###...##..",
    "###...##..",
    "###...##..",
    "###...##..",
    "###...##..",
    "###...##..",
    "###.......",
];

#[test]
fn a_hand_beside_the_leg_does_not_follow_it() {
    let mut rig = rig_of(&ARM, 6, 6);
    rig.bones = vec![
        bone("body", None, [9.0, 6.0], [9.0, 52.0]),
        bone("arm", Some("body"), [42.0, 6.0], [42.0, 46.0]),
    ];
    rig.set_weights();
    rig.validate().unwrap();
    let share = |rig: &Rig2d, point: usize, bone: u32| {
        (rig.weights[point].iter())
            .find(|(held, _)| *held == bone)
            .map_or(0.0, |(_, share)| *share)
    };
    let mut seen = [0; 2];
    for (index, &[x, y]) in rig.points.iter().enumerate() {
        if y > 30.0 {
            let own = u32::from(x > 27.0);
            seen[own as usize] += 1;
            assert!(
                share(&rig, index, own) > 0.99,
                "{x} {y} {:?}",
                rig.weights[index]
            );
        }
    }
    assert!(seen[0] > 3 && seen[1] > 3, "{seen:?}");
    // One pixel apart is still apart: the outline does not join them.
    let wide = 100;
    let mut big = vec![0; (wide * 120 * 4) as usize];
    for y in 0..120_u32 {
        for x in 0..wide {
            let open = y >= 20 && x == 50;
            big[((y * wide + x) * 4 + 3) as usize] = if open { 0 } else { 255 };
        }
    }
    let picture = RigPicture {
        size: [wide, 120],
        rgba: &big,
        rect: [0, 0, wide, 120],
    };
    let rig = Rig2d::from_picture(
        &picture,
        RigSettings {
            detail: 5,
            alpha: 10,
        },
    )
    .unwrap();
    assert_eq!(holding(&rig, [50.51, 90.03]), 0, "the gap stays open");
}

#[test]
fn a_bend_shares_its_points_and_the_ends_keep_theirs() {
    let mut rig = rig_of(&["####################"], 10, 7);
    rig.bones = vec![
        bone("upper", None, [0.0, 5.0], [100.0, 5.0]),
        bone("fore", Some("upper"), [100.0, 5.0], [200.0, 5.0]),
    ];
    rig.set_weights();
    let fore = |x: f32| {
        let mut near: Vec<(f32, f32)> = (rig.points.iter().zip(&rig.weights))
            .map(|(point, shares)| {
                let share = shares.iter().find(|(bone, _)| *bone == 1);
                ((point[0] - x).abs(), share.map_or(0.0, |(_, share)| *share))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near[0].1
    };
    assert!(fore(0.0) < 0.001 && fore(200.0) > 0.999);
    let middle = fore(100.0);
    assert!((0.3..=0.7).contains(&middle), "{middle}");
    assert!(fore(85.0) < middle && fore(115.0) > middle);
}

/// A figure with a head, two arms and two legs, and seven bones.
fn figure() -> Rig2d {
    static FIGURE: std::sync::OnceLock<Rig2d> = std::sync::OnceLock::new();
    FIGURE.get_or_init(new_figure).clone()
}

fn new_figure() -> Rig2d {
    let rows = [
        "......###......",
        "......###......",
        "#######.#######",
        "###############",
        "......###......",
        "......###......",
        ".....#####.....",
        ".....##.##.....",
        ".....##.##.....",
        ".....##.##.....",
    ];
    let mut rig = rig_of(&rows, 8, 5);
    rig.bones = vec![
        bone("hips", None, [60.0, 52.0], [60.0, 30.0]),
        bone("head", Some("hips"), [60.0, 18.0], [60.0, 2.0]),
        bone("arm_l", Some("hips"), [46.0, 26.0], [24.0, 26.0]),
        bone("hand_l", Some("arm_l"), [24.0, 26.0], [2.0, 26.0]),
        bone("arm_r", Some("hips"), [74.0, 26.0], [118.0, 26.0]),
        bone("leg_l", Some("hips"), [48.0, 54.0], [48.0, 78.0]),
        bone("leg_r", Some("hips"), [72.0, 54.0], [72.0, 78.0]),
    ];
    rig.set_weights();
    rig.validate().unwrap();
    rig
}

#[test]
fn the_same_picture_makes_the_same_file_everywhere() {
    use sha2::{Digest, Sha256};
    let rig = figure();
    assert_eq!(rig, new_figure());
    let text = rig.to_json();
    assert_eq!(Rig2d::read_json(text.as_bytes()).unwrap(), rig);
    let digest = Sha256::digest(text.as_bytes());
    let digest: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // Pinned: a change here means every creator's rigs change when remade.
    assert_eq!(
        (rig.points.len(), rig.triangles.len(), digest.as_str()),
        (149, 208, "454b4cc63a42b4ac"),
    );
}

#[test]
fn a_frame_inside_a_sheet_uses_its_own_corner() {
    let (size, rgba) = picture(&["....", ".##.", ".##.", "...."], 10);
    let whole = Rig2d::from_picture(
        &RigPicture {
            size,
            rgba: &rgba,
            rect: [10, 10, 20, 20],
        },
        RigSettings::default(),
    )
    .unwrap();
    assert_eq!(whole.rect, [10, 10, 20, 20]);
    assert!(whole.points.contains(&[0.0, 0.0]) && whole.points.contains(&[20.0, 20.0]));
}

#[test]
fn the_mesh_lies_on_the_plane_and_higher_bones_draw_last() {
    let mut rig = figure();
    let mesh = rig.to_mesh().unwrap();
    assert!(mesh.has_complete_skinning() && mesh.has_complete_uvs());
    let [width, height] = [120.0, 80.0];
    for ((vertex, uv), point) in (mesh.vertices.iter())
        .zip(mesh.texcoords.as_ref().unwrap())
        .zip(&rig.points)
    {
        assert_eq!(vertex.position[1], 0.0);
        assert_eq!(vertex.position[0], (point[0] / width - 0.5) * 10.0);
        assert_eq!(vertex.position[2], (point[1] / height - 0.5) * 10.0);
        assert_eq!(*uv, [point[0] / width, 1.0 - point[1] / height]);
    }
    for weights in mesh.skin_weights.as_ref().unwrap() {
        assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }
    let hand = |mesh: &Mesh| {
        // Where the first triangle that only the hand moves comes.
        let joints = mesh.skin_joints.as_ref().unwrap();
        mesh.indices
            .chunks(3)
            .position(|corners| corners.iter().all(|&at| joints[at as usize][0] == 3))
            .unwrap()
    };
    let before = hand(&mesh);
    rig.bones[3].order = 1;
    let after = hand(&rig.to_mesh().unwrap());
    assert!(
        after > before && after + 1 >= rig.triangles.len() / 2,
        "{before} {after}"
    );
    // Without bones it is a flat picture with no skin.
    rig.bones.clear();
    rig.set_weights();
    assert!(!rig.to_mesh().unwrap().has_complete_skinning());
}

#[test]
fn a_broken_file_is_refused_with_its_reason() {
    let refuse = |change: &dyn Fn(&mut serde_json::Value), reason: &str| {
        let mut value: serde_json::Value = serde_json::from_str(&figure().to_json()).unwrap();
        change(&mut value);
        let bytes = serde_json::to_vec(&value).unwrap();
        let message = Rig2d::read_json(&bytes).unwrap_err().to_string();
        assert!(message.contains(reason), "{reason}: {message}");
        assert!(message.len() < 160, "{message}");
    };
    use serde_json::json;
    refuse(
        &|v| v["points"] = json!(vec![[0.0, 0.0]; 4097]),
        "4097 points; the most is 4096",
    );
    refuse(
        &|v| v["triangles"] = json!(vec![[0, 1, 2]; 8193]),
        "8193 triangles; the most is 8192",
    );
    refuse(&|v| v["triangles"] = json!([]), "no triangles");
    refuse(&|v| v["triangles"][0] = json!([0, 1, 9999]), "triangle 0");
    refuse(&|v| v["triangles"][0] = json!([1, 1, 2]), "triangle 0");
    refuse(&|v| v["outline"][0] = json!([0, 1]), "outline 0");
    refuse(
        &|v| v["bones"][0]["parent"] = json!("hand_l"),
        "is on itself",
    );
    refuse(
        &|v| v["bones"][1]["parent"] = json!("tail"),
        "missing bone, \"tail\"",
    );
    refuse(
        &|v| v["bones"][1]["name"] = json!("hips"),
        "two bones are named \"hips\"",
    );
    refuse(&|v| v["bones"][1]["name"] = json!(" "), "needs a name");
    refuse(
        &|v| v["bones"][1]["to"] = json!([60.0, 18.0]),
        "has no length",
    );
    refuse(&|v| v["bones"][1]["to"] = json!([1e9, 18.0]), "too far");
    refuse(
        &|v| {
            let bone = v["bones"][0].clone();
            v["bones"] = json!(vec![bone; 129]);
        },
        "129 bones; the most is 128",
    );
    refuse(
        &|v| v["weights"][0] = json!([[0, 0.5]]),
        "do not add up to 1",
    );
    refuse(
        &|v| v["weights"][0] = json!([[0, -1.0], [1, 2.0]]),
        "outside 0 to 1",
    );
    refuse(&|v| v["weights"][0] = json!([[7, 1.0]]), "missing bone, 7");
    refuse(&|v| v["weights"][0] = json!([]), "1 to 4 bones");
    refuse(&|v| v["weights"][0] = json!([[0, 0.5], [0, 0.5]]), "twice");
    refuse(&|v| v["weights"] = json!([]), "weights for 0 of");
    refuse(
        &|v| v["points"][0] = json!([-1.0, 0.0]),
        "point 0 is outside",
    );
    refuse(
        &|v| v["rect"] = json!([1, 0, 120, 80]),
        "does not fit the 120 by 80",
    );
    refuse(
        &|v| v["rect"] = json!([4294967295_u32, 0, 2, 80]),
        "does not fit",
    );
    refuse(&|v| v["picture"] = json!([0, 80]), "picture sides");
    refuse(&|v| v["settings"]["detail"] = json!(99), "detail must be");
    refuse(&|v| v["version"] = json!(2), "version 1");
    // JSON holds no NaN; numbers too large for a float are infinite.
    let text = figure()
        .to_json()
        .replacen("\"from\":[60.0", "\"from\":[1e99", 1);
    assert!(Rig2d::read_json(text.as_bytes()).is_err());
    let mut rig = figure();
    rig.weights[0] = vec![(0, f32::NAN)];
    assert!(rig.validate().is_err());
    assert!(Rig2d::read_json(b"{").is_err());
    assert!(Rig2d::read_json(&vec![b' '; MAX_RIG2D_BYTES + 1]).is_err());
}

#[test]
fn a_picture_a_mesh_cannot_be_made_from_says_why() {
    let (size, rgba) = picture(&["...", "..."], 4);
    let make = |rect, detail| {
        let picture = RigPicture {
            size,
            rgba: &rgba,
            rect,
        };
        Rig2d::from_picture(&picture, RigSettings { detail, alpha: 1 })
            .unwrap_err()
            .to_string()
    };
    assert!(make([0, 0, 12, 8], 5).contains("see-through"));
    assert!(make([4, 0, 12, 8], 5).contains("does not fit"));
    assert!(make([0, 0, 12, 8], 0).contains("Detail"));
    // A sheet of specks needs more points than a rig may have.
    let mut specks = vec![0; 256 * 256 * 4];
    for y in (0..256).step_by(4) {
        for x in (0..256).step_by(4) {
            specks[(y * 256 + x) * 4 + 3] = 255;
        }
    }
    let picture = RigPicture {
        size: [256, 256],
        rgba: &specks,
        rect: [0, 0, 256, 256],
    };
    let message = Rig2d::from_picture(&picture, RigSettings::default())
        .unwrap_err()
        .to_string();
    assert!(message.contains("more than 4096 points"), "{message}");
}

#[test]
fn bones_rename_and_go_and_their_points_follow_the_parent() {
    let mut rig = figure();
    assert!(!rig.rename_bone(2, "hips") && !rig.rename_bone(2, " "));
    assert!(rig.rename_bone(2, "upper"));
    assert_eq!(rig.bones[3].parent.as_deref(), Some("upper"));
    let share = |rig: &Rig2d, point: usize, bone: u32| -> f32 {
        (rig.weights[point].iter())
            .filter(|(held, _)| *held == bone)
            .map(|(_, share)| share)
            .sum()
    };
    let before = rig.clone();
    rig.remove_bone(3);
    rig.validate().unwrap();
    assert!((0..rig.points.len()).any(|point| share(&before, point, 3) > 0.9));
    for point in 0..rig.points.len() {
        let both = share(&before, point, 2) + share(&before, point, 3);
        assert!((share(&rig, point, 2) - both).abs() < 1.5e-3);
    }
    // The last root's points go to the bone nearest them.
    rig.remove_bone(0);
    rig.validate().unwrap();
    assert!(rig.bones.iter().all(|bone| bone.parent.is_none()));
    while !rig.bones.is_empty() {
        rig.remove_bone(0);
        rig.validate().unwrap();
    }
}

#[test]
fn a_brush_adds_takes_and_softens_and_weights_still_add_up() {
    let mut rig = figure();
    let brush = |bone, mode, strength| RigBrush {
        bone,
        mode,
        center: [48.0, 72.0],
        radius: 10.0,
        strength,
    };
    let share = |rig: &Rig2d, bone: u32| -> f32 {
        (rig.weights.iter().flatten())
            .filter(|(held, _)| *held == bone)
            .map(|(_, share)| share)
            .sum()
    };
    let (own, other) = (share(&rig, 5), share(&rig, 1));
    assert!(rig.paint_weights(&brush(1, RigBrushMode::Add, 0.5)));
    rig.validate().unwrap();
    assert!(share(&rig, 1) > other && share(&rig, 5) < own);
    let painted = share(&rig, 1);
    assert!(rig.paint_weights(&brush(1, RigBrushMode::Smooth, 1.0)));
    rig.validate().unwrap();
    assert!(rig.paint_weights(&brush(1, RigBrushMode::Subtract, 1.0)));
    rig.validate().unwrap();
    assert!(share(&rig, 1) < painted);
    // Taking a point from its only bone gives it to the parent.
    assert!(rig.paint_weights(&brush(5, RigBrushMode::Subtract, 1.0)));
    rig.validate().unwrap();
    assert!(share(&rig, 5) < own);
    assert!(!rig.paint_weights(&brush(99, RigBrushMode::Add, 1.0)));
}

#[test]
fn a_rig_file_is_written_whole_and_imports_as_a_mesh() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Assets")).unwrap();
    let source = "Assets/hero.rig2d";
    let publish = |before: Option<&[u8]>, after: Option<&[u8]>| {
        crate::publish_project_rig2d(folder.path(), source, "rig-hero", before, after)
    };
    let first = figure();
    let bytes = first.to_json().into_bytes();
    publish(None, Some(&bytes)).unwrap();
    assert!(publish(None, Some(&bytes)).is_err(), "a second new file");
    let (store, issues) = crate::AssetStore::open_project(folder.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(store.asset_info("rig-hero").unwrap().kind, AssetKind::Mesh);
    let mesh = store.mesh("rig-hero").unwrap();
    assert_eq!(mesh.vertices.len(), first.points.len());
    assert!(mesh.has_complete_skinning());
    let (read, held) = crate::read_project_rig2d(folder.path(), source).unwrap();
    assert_eq!((&read, &held), (&first, &bytes));
    let mut second = first.clone();
    second.remove_bone(6);
    let changed = second.to_json().into_bytes();
    assert!(publish(Some(b"other"), Some(&changed)).is_err());
    publish(Some(&bytes), Some(&changed)).unwrap();
    assert!(crate::read_project_rig2d(folder.path(), "Assets/../hero.rig2d").is_err());
    publish(Some(&changed), None).unwrap();
    assert!(std::fs::read_dir(folder.path().join("Assets"))
        .unwrap()
        .next()
        .is_none());
}

/// Slanted and round edges are steps of pixels. Their outline runs along the
/// steps, not over each one.
#[test]
fn a_slanted_edge_does_not_keep_its_pixel_steps() {
    let side = 96_i32;
    let of = |solid: &dyn Fn(i32, i32) -> bool| -> Rig2d {
        let rgba: Vec<u8> = (0..side * side)
            .flat_map(|at| [255, 255, 255, 255 * u8::from(solid(at % side, at / side))])
            .collect();
        let picture = RigPicture {
            size: [side as u32; 2],
            rgba: &rgba,
            rect: [0, 0, side as u32, side as u32],
        };
        let settings = RigSettings {
            detail: 5,
            alpha: 10,
        };
        let rig = Rig2d::from_picture(&picture, settings).unwrap();
        covers(&rig, &picture);
        rig
    };
    let disc = of(&|x, y| (x - 48).pow(2) + (y - 48).pow(2) < 40 * 40);
    // Runs of 251 and 190 pixels, with a triangle's side a little over 3.
    let limb = of(&|x, y| (10..86).contains(&x) && (y - 20 - x / 2).abs() < 8);
    let found = [disc.outline[0].len(), limb.outline[0].len()];
    assert!(found[0] < 100 && found[1] < 90, "{found:?}");
}

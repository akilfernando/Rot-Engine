//! An update of the ground gives what a whole bake gives.
use super::*;
use glam::DMat4;
use rapier3d_f64::math::Rotation;
use rot_scene::navigation::{NavAgent, NavLink};

use super::super::links::NavLinkSlot;

/// Numbers that are the same on every run (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn within(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }
}

/// Half the side of the floor; most things lie on it, some over its edge.
const HALF: f64 = 5.0;

fn turned(dice: &mut Dice) -> Rotation {
    let yaw = dice.within(-3.2, 3.2);
    match dice.below(4) {
        0 => Rotation::IDENTITY,
        1 | 2 => Rotation::from_rotation_y(yaw),
        // Ramps, some too steep to walk on.
        _ => Rotation::from_rotation_y(yaw) * Rotation::from_rotation_x(dice.within(-0.9, 0.9)),
    }
}

/// A bumpy sheet of triangles.
fn sheet(dice: &mut Dice, half: f64) -> SharedShape {
    const SIDE: u32 = 5;
    let mut points = Vec::new();
    for z in 0..SIDE {
        for x in 0..SIDE {
            let at = |index: u32| half * (2.0 * f64::from(index) / f64::from(SIDE - 1) - 1.0);
            points.push(Vector::new(at(x), dice.within(-0.2, 0.2), at(z)));
        }
    }
    let mut triangles = Vec::new();
    for z in 0..SIDE - 1 {
        for x in 0..SIDE - 1 {
            let corner = z * SIDE + x;
            triangles.push([corner, corner + SIDE, corner + 1]);
            triangles.push([corner + 1, corner + SIDE, corner + SIDE + 1]);
        }
    }
    SharedShape::trimesh(points, triangles).unwrap()
}

/// Something a level is made of, anywhere on the floor or over its edge.
fn thing(dice: &mut Dice) -> NavSolid {
    let at = Vector::new(
        dice.within(-HALF, HALF),
        // On the floor, or a storey or two up.
        [0.0, 0.0, 2.6, 5.3][dice.below(4)] + dice.within(-0.4, 0.4),
        dice.within(-HALF, HALF),
    );
    let shape = match dice.below(7) {
        // Walls thinner than a cell.
        0 | 1 => SharedShape::cuboid(dice.within(0.5, 2.5), 1.2, dice.within(0.005, 0.08)),
        // Decks and ramps.
        2 | 3 => SharedShape::cuboid(dice.within(0.6, 2.5), 0.1, dice.within(0.6, 2.5)),
        4 => SharedShape::ball(dice.within(0.1, 1.2)),
        5 => SharedShape::capsule_y(dice.within(0.1, 1.0), dice.within(0.1, 0.6)),
        _ => {
            let half = dice.within(0.6, 2.0);
            sheet(dice, half)
        }
    };
    NavSolid::new(shape, Pose::from_parts(at, turned(dice))).unwrap()
}

fn floor(half: f64) -> NavSolid {
    let at = Vector::new(0.0, -0.5, 0.0);
    let shape = SharedShape::cuboid(half, 0.5, HALF);
    NavSolid::new(shape, Pose::from_parts(at, Rotation::IDENTITY)).unwrap()
}

/// Make a few of the changes a script can make to a level on a floor
/// `half` as wide.
fn change(dice: &mut Dice, solids: &mut Vec<NavSolid>, half: f64) {
    for _ in 0..=dice.below(3) {
        if solids.len() < 2 {
            solids.push(thing(dice));
            continue;
        }
        let index = 1 + dice.below(solids.len() - 1);
        let held = solids[index].clone();
        let small = Vector::new(dice.within(-0.3, 0.3), 0.0, dice.within(-0.3, 0.3));
        match dice.below(9) {
            0 => solids.push(thing(dice)),
            // The last one takes its place, as in physics.
            1 => drop(solids.swap_remove(index)),
            2 => solids[index] = thing(dice),
            3 | 4 => {
                let pose = Pose::from_parts(held.pose.translation + small, held.pose.rotation);
                solids[index] = NavSolid::new(held.shape, pose).unwrap();
            }
            5 | 6 => {
                let pose = Pose::from_parts(held.pose.translation, turned(dice));
                solids[index] = NavSolid::new(held.shape, pose).unwrap();
            }
            // Another size of the same kind where it stands.
            7 => {
                let grown = match held.shape.as_typed_shape() {
                    TypedShape::Cuboid(old) => {
                        let [x, y, z] = old.half_extents.to_array();
                        SharedShape::cuboid(x * 1.3, y, z * 0.7)
                    }
                    TypedShape::Ball(old) => SharedShape::ball(old.radius * 1.2),
                    TypedShape::Capsule(old) => {
                        SharedShape::capsule_y(old.segment.b.y * 0.8, old.radius)
                    }
                    _ => sheet(dice, 1.0),
                };
                solids[index] = NavSolid::new(grown, held.pose).unwrap();
            }
            // The grid's own bounds change now and then.
            _ => solids[0] = floor(half + [0.0, 0.7, 1.4][dice.below(3)]),
        }
    }
}

/// One Blocked area, one that costs more and an obstacle.
fn areas(dice: &mut Dice) -> Vec<super::super::AreaBox> {
    use super::super::areas::{area_boxes, NavAreaSlot, SlotKind};
    use rot_scene::navigation::{NavArea, NavObstacle};
    let slot = |owner: usize, kind| NavAreaSlot {
        id: format!("area-{owner}"),
        owner,
        enabled: true,
        kind,
    };
    let slots = [
        slot(
            0,
            SlotKind::Area(NavArea {
                blocked: true,
                ..NavArea::default()
            }),
        ),
        slot(
            1,
            SlotKind::Area(NavArea {
                cost: 3.0,
                ..NavArea::default()
            }),
        ),
        slot(2, SlotKind::Obstacle(NavObstacle::default())),
    ];
    let world: [DMat4; 3] = std::array::from_fn(|_| {
        DMat4::from_translation(glam::DVec3::new(
            dice.within(-HALF, HALF),
            0.0,
            dice.within(-HALF, HALF),
        ))
    });
    area_boxes(&slots, &Default::default(), &world, |_| true)
}

/// Navigation Links between places on the floor.
fn links(dice: &mut Dice) -> Vec<NavLinkSlot> {
    (0..6)
        .map(|index| {
            let mut place = || {
                [
                    dice.within(-HALF, HALF) as f32,
                    0.0,
                    dice.within(-HALF, HALF) as f32,
                ]
            };
            let link = NavLink {
                start: place(),
                end: place(),
                bidirectional: index % 2 == 0,
                arc_height: 1.0,
            };
            NavLinkSlot::at(&format!("link-{index}"), link, DMat4::IDENTITY)
        })
        .collect()
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

#[track_caller]
fn assert_same_survey(made: &Survey, whole: &Survey, name: &str) {
    assert_eq!(made.frame, whole.frame, "{name}");
    assert_eq!(bits(&made.raw), bits(&whole.raw), "heights, {name}");
    let normals = |survey: &Survey| -> Vec<u64> {
        survey.normals.iter().map(|value| value.to_bits()).collect()
    };
    assert_eq!(normals(made), normals(whole), "normals, {name}");
    assert_eq!(made.below, whole.below, "{name}");
    assert_eq!(made.columns, whole.columns, "{name}");
}

#[track_caller]
fn assert_same_grid(made: &NavGrid, whole: &NavGrid, name: &str) {
    assert_eq!(bits(&made.heights), bits(&whole.heights), "cells, {name}");
    assert_eq!(made.regions, whole.regions, "regions, {name}");
    assert_eq!(
        made.base.as_deref().map(bits),
        whole.base.as_deref().map(bits),
        "ground under the areas, {name}"
    );
    assert!(made.same_ground(whole), "{name}");
}

/// The heart of the package: over many random changes, each update made
/// from the one before it is the whole bake, bit for bit: every surface,
/// every cell of every agent size, every region and every link, with areas
/// and without, on small cells and larger ones, also after the level had no
/// collider at all.
#[test]
fn an_update_equals_a_whole_bake_over_random_changes() {
    let sizes = [(0.1, 45.0), (0.4, 45.0), (0.45, 15.0), (1.2, 60.0)].map(|(radius, slope)| {
        GridKey::new(&NavAgent {
            radius,
            max_slope_degrees: slope,
            ..NavAgent::default()
        })
    });
    let (mut reframed, mut layered, mut untouched, mut opened, mut nothing) = (0, 0, 0, 0, 0);
    let (mut emptied, mut coarse, mut linked) = (0, 0, 0);
    for seed in 0..40 {
        let dice = &mut Dice(seed);
        // Every eighth level is more than 102 units wide.
        let half = if seed % 8 == 5 { 90.0 } else { HALF };
        let mut solids = vec![floor(half)];
        for _ in 0..4 + dice.below(8) {
            solids.push(thing(dice));
        }
        let areas = if seed % 2 == 0 {
            areas(dice)
        } else {
            Vec::new()
        };
        let links = links(dice);
        let linked_grid = |survey: &Survey, key| {
            let mut grid = survey.grid(key, &areas);
            grid.bind_links(&links);
            grid
        };
        let mut survey = Survey::of(&solids, None).map(Arc::new).unwrap();
        let mut grids = sizes
            .map(|key| Arc::new(linked_grid(&survey, key)))
            .to_vec();
        for step in 0..12 {
            let name = format!("seed {seed}, change {step}");
            let old = solids.clone();
            if dice.one_in(12) {
                // The last fixed collider goes, and then there are others.
                let gone = differences(&old, &[]);
                let none = update(Some(&survey), &grids, &[], &gone, &areas, None).unwrap();
                assert!(none.survey.is_none() && none.grids.is_empty(), "{name}");
                change(dice, &mut solids, half);
                let back = differences(&[], &solids);
                let made = update(None, &[], &solids, &back, &areas, None).unwrap();
                survey = made.survey.unwrap();
                let whole = Survey::of(&solids, None).unwrap();
                assert_same_survey(&survey, &whole, &name);
                grids = sizes
                    .map(|key| Arc::new(linked_grid(&survey, key)))
                    .to_vec();
                emptied += 1;
                continue;
            }
            change(dice, &mut solids, half);
            if dice.one_in(4) {
                // Physics made again hands out equal solids in any order.
                solids[1..].reverse();
            }
            let changes = differences(&old, &solids);
            if changes.is_empty() {
                nothing += 1;
            }
            let made = update(Some(&survey), &grids, &solids, &changes, &areas, None).unwrap();
            let new = made.survey.unwrap();
            let whole = Survey::of(&solids, None).unwrap();
            assert_same_survey(&new, &whole, &name);
            reframed += usize::from(new.frame != survey.frame);
            layered += usize::from(!new.columns.is_empty());
            coarse += usize::from(new.frame.cell > CELL);
            for ((held, made), key) in grids.iter_mut().zip(made.grids).zip(sizes) {
                match made {
                    Some(made) => {
                        opened += usize::from(!made.opened.is_empty());
                        // As when it lands.
                        let mut grid = NavGrid::clone(&made.grid);
                        grid.bind_links(&links);
                        *held = Arc::new(grid);
                    }
                    // This one keeps its links.
                    None => untouched += 1,
                }
                let whole = linked_grid(&whole, key);
                assert_same_grid(held, &whole, &format!("{name}, {key:?}"));
                assert_eq!(
                    format!("{:?}", held.links),
                    format!("{:?}", whole.links),
                    "links, {name}, {key:?}"
                );
                linked += usize::from(held.links.is_some());
            }
            survey = new;
        }
    }
    // The changes cover what they are meant to.
    let seen = [reframed, layered, untouched, opened, nothing];
    assert!(
        reframed > 20 && layered > 100 && untouched > 50 && opened > 300 && nothing > 3,
        "{seen:?}"
    );
    let seen = [emptied, coarse, linked];
    assert!(emptied > 20 && coarse > 40 && linked > 200, "{seen:?}");
}

#[test]
fn equal_solids_in_another_order_are_no_difference() {
    let dice = &mut Dice(7);
    let solids: Vec<NavSolid> = (0..9).map(|_| thing(dice)).collect();
    // The same solids cooked again, as when physics is rebuilt.
    let dice = &mut Dice(7);
    let mut again: Vec<NavSolid> = (0..9).map(|_| thing(dice)).collect();
    again.rotate_left(4);
    assert!(differences(&solids, &again).is_empty());
    // Two alike, one taken away: one difference, where they stood.
    let twice = [solids[0].clone(), solids[0].clone(), solids[1].clone()];
    let once = [solids[1].clone(), solids[0].clone()];
    assert_eq!(differences(&twice, &once), vec![solids[0].rect()]);
    assert_eq!(differences(&once, &twice), vec![solids[0].rect()]);
}

#[test]
fn a_cancelled_update_gives_nothing() {
    let solids = [floor(HALF)];
    let survey = Survey::of(&solids, None).map(Arc::new).unwrap();
    let grid = Arc::new(survey.grid(GridKey::new(&NavAgent::default()), &[]));
    let next = [floor(HALF + 1.0)];
    let changes = differences(&solids, &next);
    let cancel = AtomicBool::new(true);
    let update = |cancel: &AtomicBool| {
        update(
            Some(&survey),
            std::slice::from_ref(&grid),
            &next,
            &changes,
            &[],
            Some(cancel),
        )
    };
    assert!(update(&cancel).is_none());
    cancel.store(false, Relaxed);
    assert!(update(&cancel).is_some());
}

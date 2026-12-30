//! Where an agent stands when the level changes at its own place: under a
//! block that comes down on it, on a floor that goes, in every state.
use super::*;

fn flat() -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene
}

fn radius(object: &mut ObjectNode, radius: f32) {
    for part in &mut object.components {
        if let Component::NavAgent(agent) = &mut part.kind {
            agent.radius = radius;
        }
    }
}

/// How a block comes to be where an agent walks.
#[derive(Clone, Copy, Debug)]
struct Drop {
    tall: f32,
    /// Lowered from above over twelve ticks, not put there in one.
    lowered: bool,
    /// The agent's script sets the destination in every tick.
    asks: bool,
    /// Something elsewhere has ground under it, so grids have lower floors.
    storeys: bool,
    /// Height of the agent's origin.
    origin: f32,
    /// How far beside the agent's line the block's centre is.
    aside: f32,
}

/// A walker along X with a 2 by 2 block put over it: the greatest height it
/// had, and how it ended.
fn dropped(drop: Drop) -> (f32, NavStatus) {
    let mut scene = flat();
    scene.objects.push(box_object(
        "block",
        [0.0, -9.0, 0.0],
        [1.0, drop.tall * 0.5, 1.0],
        None,
    ));
    if drop.storeys {
        scene
            .objects
            .push(box_object("deck", [-8.0, 4.0, 8.0], [1.0, 0.1, 1.0], None));
    }
    let asks = if drop.asks { "true" } else { "tick == 1" };
    let object = agent(
        &mut scene,
        "walker",
        [-5.0, drop.origin, 0.0],
        &format!(
            "return {{ on_update = function(_, _, _, host)
                local tick = host.frame()
                if {asks} then
                    host.self:component('NavAgent'):set_destination({{5, 0, 0}})
                end
            end }}"
        ),
    );
    scene.objects.push(object);
    // Where the walker is when the ground changes, a little ahead.
    let (rest, aside) = (drop.tall * 0.5, drop.aside);
    let body = if drop.lowered {
        format!(
            r#"if tick == 40 then done = host.find("walker").transform.translation[1] + 0.9 end
            if tick >= 40 and tick <= 52 then
                put(host, "block", done, {rest} + (52 - tick) * 0.4, {aside})
            end"#
        )
    } else {
        format!(
            r#"if tick == 40 then
                put(host, "block", host.find("walker").transform.translation[1] + 0.2, {rest}, {aside})
            end"#
        )
    };
    stagehand(&mut scene, &body, "");
    let mut game = Game::new(&scene);
    let places: Vec<_> = (1..=600)
        .map(|tick| {
            game.to(tick);
            game.at("walker")
        })
        .collect();
    let block = game.at("block");
    let inside = |at: &&[f32; 3]| (at[0] - block[0]).abs() < 0.9 && (at[2] - block[2]).abs() < 0.9;
    assert!(places[44..].iter().any(|at| inside(&at)), "{drop:?} missed");
    let highest = places.iter().map(|at| at[1]).fold(0.0, f32::max);
    (highest, status(&game.runtime, "walker"))
}

/// An agent inside a new block stays at the height it walks at and leaves
/// by the nearest ground it could step to. It never goes up onto the block.
#[test]
fn an_agent_under_a_new_block_walks_out_and_is_not_lifted() {
    let mut drops = Vec::new();
    for tall in [1.5, 3.0] {
        for bits in 0..8 {
            drops.push(Drop {
                tall,
                lowered: bits & 1 != 0,
                asks: bits & 2 != 0,
                storeys: bits & 4 != 0,
                origin: 0.5,
                aside: 0.1 * bits as f32,
            });
        }
    }
    // An origin above the top of a low block, as a tall character has.
    for asks in [false, true] {
        drops.push(Drop {
            tall: 1.2,
            lowered: false,
            asks,
            storeys: false,
            origin: 1.0,
            aside: 0.0,
        });
    }
    let wrong: Vec<_> = drops
        .into_iter()
        .map(|drop| (drop, dropped(drop)))
        .filter(|(drop, (highest, status))| {
            (highest - drop.origin).abs() > 1e-3 || *status != NavStatus::Arrived
        })
        .collect();
    for (drop, end) in &wrong {
        println!("{end:?} {drop:?}");
    }
    assert!(wrong.is_empty(), "{} of 18", wrong.len());
}

/// A block too large to step out of holds the agent where it is, unreachable,
/// until it goes. One that stands idle is as little lifted.
#[test]
fn a_block_with_no_ground_near_holds_an_agent_until_it_goes() {
    let mut scene = flat();
    scene
        .objects
        .push(box_object("block", [0.0, -9.0, 0.0], [4.0, 0.6, 4.0], None));
    walker(&mut scene, "walker", [-3.0, 0.5, 0.0], [8.0, 0.0, 0.0]);
    let idle = agent(
        &mut scene,
        "idle",
        [1.0, 0.5, 1.0],
        "return { on_start = function() end }",
    );
    scene.objects.push(idle);
    let near = agent(
        &mut scene,
        "near",
        [-3.3, 0.5, 2.0],
        "return { on_start = function() end }",
    );
    scene.objects.push(near);
    stagehand(
        &mut scene,
        r#"if tick == 40 then put(host, "block", 0, 0.6, 0) end
        if tick == 80 then
            for _, id in ipairs({"idle", "near"}) do
                host.find(id):component("NavAgent"):set_destination({-8, 0, 2})
            end
        end
        if tick == 200 then put(host, "block", 0, -9, 0) end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(190);
        for id in ["walker", "idle"] {
            assert_eq!(status(&game.runtime, id), NavStatus::Unreachable, "{id}");
            assert_eq!(game.at(id)[1], 0.5, "{id}");
        }
        assert_eq!(game.at("idle"), [1.0, 0.5, 1.0]);
        // This one stood within reach of the floor.
        assert_eq!(status(&game.runtime, "near"), NavStatus::Arrived);
        let mut places = Vec::new();
        for tick in 191..=700 {
            game.to(tick);
            places.extend(["walker", "idle", "near"].map(|id| game.at(id)));
        }
        assert!(places.iter().all(|at| (at[1] - 0.5).abs() < 1e-3));
        for id in ["walker", "idle", "near"] {
            assert_eq!(status(&game.runtime, id), NavStatus::Arrived, "{id}");
        }
        places
    });
}

/// An upper floor goes under agents in every state. None of them walks the
/// floor below at the height of the one above, whenever it is asked to.
#[test]
fn a_floor_taken_away_under_agents_that_do_not_walk() {
    let mut scene = flat();
    scene
        .objects
        .push(box_object("deck", [0.0, 3.9, 0.0], [4.0, 0.1, 4.0], None));
    // Its going opens ground, so agents that found no way try again.
    scene
        .objects
        .push(box_object("crate", [8.0, 0.6, -8.0], [0.8, 0.6, 0.8], None));
    let ids = ["idle", "arrived", "waiting", "other-size"];
    for (index, id) in ids.iter().enumerate() {
        let start = match *id {
            "arrived" => "{-1, 4, 1}",
            "waiting" => "{8, 0, 8}",
            _ => "nil",
        };
        let mut object = agent(
            &mut scene,
            id,
            [index as f32 * 2.0 - 3.0, 4.5, 0.0],
            &format!(
                "return {{ on_start = function(_, _, host)
                    local goal = {start}
                    if goal then
                        host.self:component('NavAgent'):set_destination(goal)
                    end
                end }}"
            ),
        );
        if *id == "other-size" {
            radius(&mut object, 0.7);
        }
        scene.objects.push(object);
    }
    let send = |goal: &str| {
        format!(
            r#"for _, id in ipairs({{"idle", "arrived", "waiting", "other-size"}}) do
                host.find(id):component("NavAgent"):set_destination({goal})
            end"#
        )
    };
    let (down, up) = (send("{8, 0, 8}"), send("{0, 4, -2}"));
    stagehand(
        &mut scene,
        &format!(
            r#"if tick == 100 then
                put(host, "deck", 0, -20, 0)
                put(host, "crate", 8, -20, -8)
            end
            if tick == 150 then {down} end
            if tick == 200 then put(host, "deck", 0, 3.9, 0) end
            if tick == 250 then {up} end"#
        ),
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(99);
        let states = ids.map(|id| status(&game.runtime, id));
        assert_eq!(states[1..3], [NavStatus::Arrived, NavStatus::Unreachable]);
        let stood = ids.map(|id| game.at(id));
        let mut wrong = Vec::new();
        for tick in 100..=240 {
            game.to(tick);
            for (id, stood) in ids.iter().zip(stood) {
                if game.at(id) != stood {
                    wrong.push((tick, *id, game.at(id)));
                }
            }
        }
        wrong.dedup_by_key(|(_, id, _)| *id);
        wrong.truncate(8);
        assert!(wrong.is_empty(), "walked on air: {wrong:?}");
        for id in ids {
            assert_eq!(status(&game.runtime, id), NavStatus::Unreachable, "{id}");
        }
        game.to(600);
        for id in ids {
            // Four agents that keep clear of each other end near it.
            assert_eq!(status(&game.runtime, id), NavStatus::Arrived, "{id}");
            assert!((game.at(id)[1] - 4.5).abs() < 1e-3, "{id}");
        }
        ids.map(|id| game.at(id))
    });
}

/// The last fixed collider goes and comes back: nobody has ground, and then
/// each goes on from where it stood, on its own floor.
#[test]
fn a_level_that_loses_its_last_collider_gets_its_ground_back() {
    let mut scene = flat();
    walker(&mut scene, "walker", [-5.0, 0.5, 0.0], [5.0, 0.0, 0.0]);
    let idle = agent(
        &mut scene,
        "idle",
        [0.0, 0.5, 5.0],
        "return { on_start = function() end }",
    );
    scene.objects.push(idle);
    stagehand(
        &mut scene,
        r#"if tick == 40 then host.find("floor"):set_enabled(false) end
        if tick == 80 then
            host.find("idle"):component("NavAgent"):set_destination({5, 0, 5})
        end
        if tick == 120 then host.find("floor"):set_enabled(true) end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        game.to(110);
        assert!(ground(&game.runtime).is_empty());
        for id in ["walker", "idle"] {
            assert_eq!(status(&game.runtime, id), NavStatus::Unreachable, "{id}");
        }
        let held = [game.at("walker"), game.at("idle")];
        assert_eq!(held[1], [0.0, 0.5, 5.0]);
        game.to(500);
        for id in ["walker", "idle"] {
            assert_eq!(status(&game.runtime, id), NavStatus::Arrived, "{id}");
            assert_eq!(game.at(id)[1], 0.5, "{id}");
        }
        held
    });
}

/// A size first asked for in the very tick new ground lands is made from
/// the old. It is not kept, also when no size held before had a change, and
/// scripts hear of the ground they saw changing.
#[test]
fn a_size_first_asked_for_as_new_ground_lands_is_not_kept_old() {
    // A gap only a slim agent fits in, with a crate that leaves it.
    let mut scene = flat();
    for (id, z) in [("north", 1.0), ("south", -1.0)] {
        scene
            .objects
            .push(box_object(id, [0.0, 1.0, z], [4.0, 1.0, 0.4], None));
    }
    scene
        .objects
        .push(box_object("crate", [0.0, 0.5, 0.0], [0.5, 0.5, 0.6], None));
    let play = |asked: u64| {
        let mut scene = scene.clone();
        stagehand(
            &mut scene,
            &format!(
                r#"host.nav.reachable({{-9, 0, -9}}, {{9, 0, 9}}, {{radius = 1.5}})
                if tick >= {asked} then
                    host.nav.reachable({{-9, 0, -9}}, {{9, 0, 9}}, {{radius = 0.2}})
                end
                if tick == 10 then host.destroy(host.find("crate")) end"#
            ),
            r#"host.log("heard")"#,
        );
        let mut game = Game::new(&scene);
        let heard = game.to(40).len();
        (ground(&game.runtime), heard)
    };
    let (whole, heard) = play(30);
    // The large agent has no ground there either way.
    assert_eq!((whole.len(), heard), (2, 0));
    assert_eq!(whole[1].ground(0.0, 0.0), Some(0.0));
    for asked in 9..=16 {
        let (now, heard) = play(asked);
        for (now, whole) in now.iter().zip(&whole) {
            assert!(now.same_ground(whole), "first asked for on tick {asked}");
        }
        assert_eq!(heard, usize::from(asked < 14), "asked on tick {asked}");
    }
}

/// Two that keep clear of each other are under the same block, where there
/// is no ground to step apart on. Both still get out.
#[test]
fn two_agents_under_one_block_both_walk_out() {
    let mut scene = flat();
    scene.objects.push(box_object(
        "block",
        [0.0, -9.0, 0.0],
        [1.0, 0.75, 1.0],
        None,
    ));
    walker(&mut scene, "left", [-5.0, 0.5, 0.3], [5.0, 0.0, 2.0]);
    walker(&mut scene, "right", [-5.0, 0.5, -0.3], [5.0, 0.0, -2.0]);
    stagehand(
        &mut scene,
        r#"if tick == 40 then
            local x = host.find("left").transform.translation[1]
            put(host, "block", x + 0.2, 0.75, 0)
        end"#,
        "",
    );
    at_every_pace(|| {
        let mut game = Game::new(&scene);
        let mut places = Vec::new();
        for tick in 1..=700 {
            game.to(tick);
            places.extend([game.at("left"), game.at("right")]);
        }
        assert!(places.iter().all(|at| (at[1] - 0.5).abs() < 1e-3));
        for id in ["left", "right"] {
            assert_eq!(status(&game.runtime, id), NavStatus::Arrived, "{id}");
        }
        places
    });
}

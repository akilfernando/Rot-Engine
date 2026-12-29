//! What the fast path and Send To: Near are worth, printed and not
//! asserted. Run one by name with `--ignored --nocapture`.
use super::fast::tests::Time;
use super::session_tests::{crowd_scene, hosting, until, Game};
use super::*;

/// The age of the newest pose the other game has, in milliseconds, at each
/// tick of ten minutes at 20 updates a second.
fn ages(fast: bool) -> Vec<f64> {
    let time = Time::new();
    // Fair, and one packet in fifty lost: by TCP it stalls what follows.
    let line = NetConditions::new(40, 10, 2.0)
        .and_then(|line| line.with_loss(2.0, 0.0))
        .unwrap();
    let mut h = time.driver().with_conditions(line.with_seed(1));
    h.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    h.poll();
    let port = h.local_port().unwrap();
    if !fast {
        let Role::Host(host) = &mut h.role else {
            panic!("not hosting");
        };
        host.socket = None;
    }
    let mut a = time.driver().with_conditions(line.with_seed(2));
    a.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    let (mut newest, mut ages) = (None, Vec::new());
    for tick in 0..38_000u64 {
        time.advance(rot_behavior::DEFAULT_FIXED_TICK);
        if tick % 3 == 0 {
            h.apply(vec![NetCommand::Sync {
                tick,
                objects: vec![SyncPose {
                    object: "crate".into(),
                    translation: [(tick % 1000) as f32, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    velocity: None,
                }],
            }]);
        }
        h.poll();
        // Loopback needs a moment of real time.
        std::thread::sleep(Duration::from_micros(50));
        for event in a.poll() {
            if let NetEvent::Sync { tick, .. } = event {
                newest = newest.max(Some(tick));
            }
        }
        // Past the join and the opening of the path.
        if tick >= 2_000 {
            ages.push((tick - newest.unwrap()) as f64 * 1000.0 / 60.0);
        }
    }
    ages.sort_by(f64::total_cmp);
    ages
}

#[test]
#[ignore = "prints how old poses are at 2% loss by each path"]
fn pose_age_at_two_per_cent_loss() {
    for (name, fast) in [("TCP", false), ("UDP", true)] {
        let ages = ages(fast);
        let at = |share: f64| ages[((ages.len() - 1) as f64 * share) as usize];
        let mean = ages.iter().sum::<f64>() / ages.len() as f64;
        let late = ages.iter().filter(|age| **age > 160.0).count() as f64 / ages.len() as f64;
        println!(
            "{name}: mean {mean:.0} ms, 95% {:.0}, 99% {:.0}, 99.9% {:.0}, longest {:.0}; over 160 ms {:.2}% of ticks",
            at(0.95), at(0.99), at(0.999), at(1.0), late * 100.0
        );
    }
}

#[test]
#[ignore = "prints bytes a second for 500 objects with and without Near"]
fn bytes_a_second_with_500_objects() {
    for near in [false, true] {
        let time = Time::new();
        let scene = crowd_scene(500, near);
        let (mut h, port) = hosting(&scene, time.driver());
        let mut driver = time.driver();
        driver.apply(vec![NetCommand::Join {
            address: "127.0.0.1".into(),
            port,
        }]);
        let mut a = Game::new(&scene, driver);
        until("a joins", [&mut h, &mut a], |[h, a]| {
            time.advance(rot_behavior::DEFAULT_FIXED_TICK);
            h.runtime.net_stats().peers == 1 && a.runtime.net_stats().peers == 1
        });
        h.order(serde_json::json!({"op": "owner", "id": "hero", "peer": 2}));
        let (mut rates, mut busy) = (Vec::new(), Duration::ZERO);
        for tick in 0..900 {
            time.advance(rot_behavior::DEFAULT_FIXED_TICK);
            let start = Instant::now();
            h.step();
            busy += start.elapsed();
            std::thread::sleep(Duration::from_micros(200));
            a.step();
            if tick < 300 {
                busy = Duration::ZERO;
                continue;
            }
            for event in &a.events {
                if let NetEvent::Quality(quality) = event {
                    rates.push(quality.received_per_second);
                }
            }
        }
        println!(
            "near {near}: {:.0} kB/s to the other game, path {:?}, a host tick {:.2} ms",
            rates.iter().sum::<f64>() / rates.len() as f64 / 1000.0,
            h.runtime.net_stats().path,
            busy.as_secs_f64() * 1000.0 / 600.0,
        );
    }
}

//! Sync Animator frames over loopback. Every game listens on 127.0.0.1
//! port 0 or joins that port; nothing announces or searches.
use super::message_tests::session;
use super::tests::{has, host, pump};
use super::*;

fn pose(object: &str) -> AnimPose {
    AnimPose {
        object: object.into(),
        state: 2,
        time: 1.25,
        layer_time: 3.0,
        speed: 1.0,
        blend: Some((1, 0.5, 0.125, 0.25)),
        params: vec![(4, AnimValue::Number(1.0)), (2, AnimValue::Bool(true))],
        triggers: vec![0],
        full: false,
    }
}

#[test]
fn animators_reach_every_game_only_from_the_game_in_control() {
    let (mut h, mut a, mut b, _) = session();
    h.apply(vec![NetCommand::Anim {
        tick: 7,
        objects: vec![pose("crate")],
    }]);
    // The host controls "crate": a client's update for it goes nowhere.
    a.apply(vec![NetCommand::Anim {
        tick: 8,
        objects: vec![pose("crate")],
    }]);
    a.apply(vec![NetCommand::Send {
        to: None,
        name: "end".into(),
        payload: Json::Null,
    }]);
    let ended = NetEvent::Message {
        from: 2,
        name: "end".into(),
        payload: Json::Null,
    };
    let from_host = NetEvent::Anim {
        from: 1,
        tick: 7,
        objects: vec![pose("crate")],
    };
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        has(h, &ended) && has(a, &from_host) && has(b, &from_host) && has(b, &ended)
    });
    for events in [&hs, &as_, &bs] {
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, NetEvent::Anim { from: 2, .. } | NetEvent::PeerLeft(_))),
            "{events:?}"
        );
    }
}

#[test]
fn a_peer_with_a_bad_animator_update_is_dropped() {
    let (mut h, port) = host();
    let bad = |change: fn(&mut AnimPose)| {
        let mut pose = pose("crate");
        change(&mut pose);
        frame(&anim_wire(None, 1, &[pose])).unwrap()
    };
    let frames = [
        bad(|pose| pose.state = 256),
        bad(|pose| pose.object = "a b".into()),
        bad(|pose| pose.params = vec![(256, AnimValue::Bool(true))]),
        bad(|pose| pose.params = vec![(0, AnimValue::Bool(true)); 257]),
        bad(|pose| pose.triggers = vec![256]),
        bad(|pose| pose.triggers = vec![0; 257]),
        bad(|pose| pose.time = 1.0e10),
        bad(|pose| pose.params = vec![(1, AnimValue::Number(-1.0e10))]),
        bad(|pose| pose.blend = Some((0, 0.0, 0.0, 0.0))),
        bad(|pose| pose.blend = Some((300, 0.0, 0.0, 1.0))),
        frame(&anim_wire(None, 1, &[])).unwrap(),
        // A state index past u16 is not even a number this frame takes.
        frame(&Wire::Anim {
            from: None,
            tick: 1,
            objects: Vec::new(),
        })
        .unwrap()
        .into_iter()
        .take(4)
        .chain(
            br#"{"t":"anim","tick":1,"objects":[{"o":"c","s":70000,"t":0,"l":0,"v":1}]}"#
                .iter()
                .copied(),
        )
        .collect::<Vec<u8>>(),
    ];
    for (id, bytes) in (2..).zip(frames) {
        let mut bytes = bytes;
        // The last frame's length prefix is rewritten for its body.
        let body = (bytes.len() - 4) as u32;
        bytes[..4].copy_from_slice(&body.to_be_bytes());
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
}

#[test]
fn an_animator_update_is_bounded_and_fits_in_one_frame() {
    // The largest entry: a 128-byte ID, every parameter and every trigger
    // of a 256-parameter Animator, and a transition.
    let largest = AnimPose {
        object: "o".repeat(128),
        state: 255,
        time: -123_456_789.123_456_78,
        layer_time: 987_654_321.123_456_7,
        speed: -0.123_456_789_012_345_67,
        blend: Some((255, 1.0e9 - 0.1, 1.0e9 - 0.1, 1.0e9 - 0.1)),
        params: (0..256)
            .map(|index| (index, AnimValue::Number(-1.234_567_890_123_456_7e8)))
            .collect(),
        triggers: (0..256).collect(),
        full: true,
    };
    let one = frame(&anim_wire(
        Some(1),
        u64::MAX,
        std::slice::from_ref(&largest),
    ))
    .unwrap();
    // 7,808 bytes at most for one Animator, under the engine's estimate of
    // 10,048 (the ID, 192, 32 a parameter, 6 a trigger), which packs at
    // most 48 KiB of estimates into one frame of at most 64 KiB.
    assert!(one.len() <= 8_192, "{}", one.len());
    // A typical change: state, clocks, speed and one parameter.
    let typical = AnimPose {
        object: "capsule-1".into(),
        state: 1,
        time: 1.375,
        layer_time: 1.375,
        speed: 1.0,
        blend: None,
        params: vec![(4, AnimValue::Number(1.0))],
        triggers: Vec::new(),
        full: false,
    };
    let small = frame(&anim_wire(Some(1), 120, &[typical])).unwrap();
    assert_eq!(
        std::str::from_utf8(&small[4..]).unwrap(),
        r#"{"t":"anim","from":1,"tick":120,"objects":[{"o":"capsule-1","s":1,"t":1.375,"l":1.375,"v":1.0,"p":[[4,1.0]]}]}"#
    );
}

//! Messages to an object over loopback. Every game listens on 127.0.0.1
//! port 0 or joins that port; nothing announces or searches.
use super::tests::{has, host, pump, status};
use super::*;
use serde_json::json;

pub(super) fn join(port: u16) -> NetDriver {
    let mut driver = NetDriver::default();
    driver.apply(vec![NetCommand::Join {
        address: "127.0.0.1".into(),
        port,
    }]);
    driver
}

/// A host with clients 2 and 3, every greeting read.
pub(super) fn session() -> (NetDriver, NetDriver, NetDriver, u16) {
    let (mut h, port) = host();
    let mut a = join(port);
    pump([&mut h, &mut a], |[_, a]| has(a, &NetEvent::PeerJoined(1)));
    let mut b = join(port);
    pump([&mut h, &mut a, &mut b], |[_, a, b]| {
        has(a, &NetEvent::PeerJoined(3)) && has(b, &NetEvent::PeerJoined(2))
    });
    (h, a, b, port)
}

fn send_to(object: &str, to: Option<u32>, name: &str, payload: Json) -> NetCommand {
    NetCommand::SendTo {
        object: object.into(),
        to,
        name: name.into(),
        payload,
    }
}

fn got(from: u32, object: &str, name: &str, payload: Json) -> NetEvent {
    NetEvent::ObjectMessage {
        from,
        object: object.into(),
        name: name.into(),
        payload,
    }
}

fn end() -> NetCommand {
    NetCommand::Send {
        to: None,
        name: "end".into(),
        payload: Json::Null,
    }
}

fn ended(from: u32) -> NetEvent {
    NetEvent::Message {
        from,
        name: "end".into(),
        payload: Json::Null,
    }
}

#[test]
fn object_messages_reach_everyone_or_one_peer_through_the_host() {
    let (mut h, mut a, mut b, _) = session();
    a.apply(vec![
        send_to("crate", None, "open", json!({"x": 1})),
        send_to("lamp", Some(3), "dim", json!(0.5)),
        send_to("crate", Some(1), "host-only", json!("h")),
        end(),
    ]);
    h.apply(vec![
        send_to("rot-net-2-1", Some(2), "for-a", json!([1, 2])),
        end(),
    ]);
    let [hs, as_, bs] = pump([&mut h, &mut a, &mut b], |[h, a, b]| {
        has(h, &ended(2)) && has(a, &ended(1)) && has(b, &ended(2)) && has(b, &ended(1))
    });
    assert_eq!(
        hs,
        [
            got(2, "crate", "open", json!({"x": 1})),
            got(2, "crate", "host-only", json!("h")),
            ended(2),
        ]
    );
    assert_eq!(
        as_,
        [got(1, "rot-net-2-1", "for-a", json!([1, 2])), ended(1)]
    );
    let mut bs = bs;
    bs.retain(|event| !matches!(event, NetEvent::Message { .. }));
    assert_eq!(
        bs,
        [
            got(2, "crate", "open", json!({"x": 1})),
            got(2, "lamp", "dim", json!(0.5)),
        ]
    );
}

#[test]
fn a_peer_with_a_bad_object_message_is_dropped() {
    let (mut h, port) = host();
    let bad = |id: &str, name: &str, data: Json| {
        frame(&Wire::ObjectMsg {
            from: None,
            to: None,
            id: id.into(),
            name: name.into(),
            data,
        })
        .unwrap()
    };
    let frames = [
        bad("a b", "open", Json::Null),
        bad("", "open", Json::Null),
        bad(&"x".repeat(129), "open", Json::Null),
        bad("crate", "", Json::Null),
        bad("crate", &"n".repeat(65), Json::Null),
        bad("crate", "deep", json!({"a": {"b": {"c": {"d": 1}}}})),
        bad(
            "crate",
            "long",
            json!("s".repeat(MAX_STRING_BYTES_FOR_TESTS + 1)),
        ),
    ];
    for (id, bytes) in (2..).zip(frames) {
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        pump([&mut h], |[h]| has(h, &NetEvent::PeerJoined(id)));
        raw.write_all(&bytes).unwrap();
        let [hs] = pump([&mut h], |[h]| !h.is_empty());
        assert_eq!(hs, [NetEvent::PeerLeft(id)], "peer {id}");
    }
}

const MAX_STRING_BYTES_FOR_TESTS: usize = rot_behavior::net::MAX_STRING_BYTES;

#[test]
fn a_host_with_a_bad_object_message_or_another_protocol_ends_the_session() {
    for (bytes, reason) in [
        (
            frame(&Wire::ObjectMsg {
                from: Some(1),
                to: None,
                id: "a b".into(),
                name: "open".into(),
                data: Json::Null,
            })
            .unwrap(),
            "does not understand",
        ),
        (
            // A message claiming to come from this game itself.
            frame(&Wire::ObjectMsg {
                from: Some(2),
                to: None,
                id: "crate".into(),
                name: "open".into(),
                data: Json::Null,
            })
            .unwrap(),
            "does not understand",
        ),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut a = join(port);
        let (mut raw, _) = listener.accept().unwrap();
        let mut sent = frame(&Wire::Welcome { v: PROTOCOL, id: 2 }).unwrap();
        sent.extend(bytes);
        raw.write_all(&sent).unwrap();
        let [events] = pump([&mut a], |[a]| a.len() == 3);
        assert_eq!(events[1], status(NetStatus::Connected, Some(2)));
        assert!(
            matches!(&events[2], NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. } if error.contains(reason)),
            "{events:?}"
        );
    }
    // A host from before object messages is named as another version.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut a = join(port);
    let (mut raw, _) = listener.accept().unwrap();
    raw.write_all(&frame(&Wire::Welcome { v: 6, id: 2 }).unwrap())
        .unwrap();
    let [events] = pump([&mut a], |[a]| a.len() == 2);
    assert!(
        matches!(&events[1], NetEvent::Status { status: NetStatus::Offline, error: Some(error), .. }
            if error.contains("network protocol 6 and this game 8")),
        "{events:?}"
    );
}

#[test]
fn a_session_without_object_messages_sends_the_frames_it_sent_before() {
    // The frames a protocol 6 game sent, byte for byte, apart from the
    // version number in the welcome.
    let message = frame(&Wire::Msg {
        from: Some(1),
        to: None,
        name: "pos".into(),
        data: json!({"x": 1}),
        u: false,
    })
    .unwrap();
    assert_eq!(
        &message[4..],
        br#"{"t":"msg","from":1,"name":"pos","data":{"x":1}}"#
    );
    let welcome = frame(&Wire::Welcome { v: PROTOCOL, id: 2 }).unwrap();
    assert_eq!(&welcome[4..], br#"{"t":"welcome","v":8,"id":2}"#);
}

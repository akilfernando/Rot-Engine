//! Simulate: the same run as Play, with no player and no network.
use super::Shared;
use crate::strings::Text;
use rot_behavior::net::{NetCommand, NetEvent, NetStatus};
use std::sync::atomic::Ordering;

impl Shared {
    /// The run takes no input from the keyboard, pointer, touch or gamepads,
    /// and joins no network.
    pub(super) fn simulated(&self) -> bool {
        self.simulate.load(Ordering::Relaxed)
    }

    /// Whether the game sees a gamepad. Simulate shows it none.
    pub(super) fn gamepad_connected(&self) -> bool {
        !self.simulated() && self.gamepad_connected.load(Ordering::Relaxed)
    }

    /// `host.net.play_players`. Simulate runs the scene alone.
    pub(super) fn players(&self) -> u8 {
        if self.simulated() {
            1
        } else {
            self.play_players.load(Ordering::Relaxed)
        }
    }
}

/// Answer a script that hosts or joins as a failed attempt is answered, so a
/// game that waits for the result goes on. The rest needs a session.
pub(super) fn refuse_net(commands: &[NetCommand], answers: &mut Vec<NetEvent>) {
    if commands
        .iter()
        .any(|command| matches!(command, NetCommand::Host { .. } | NetCommand::Join { .. }))
    {
        answers.push(NetEvent::Status {
            status: NetStatus::Offline,
            id: None,
            error: Some(Text::SimulateNoNetwork.plain().into()),
        });
    }
}

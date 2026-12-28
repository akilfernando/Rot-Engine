//! A game run as a server with no window (`rot-player --server`), and the
//! network test conditions a Development Build takes from its command line.
use super::{AudioOutput, PlayerApp};
use rot_behavior::net::{NetCommand, NetEvent, NetStatus};

/// What a server's session did, written one line at a time to standard
/// output, and why the session ended once it has.
#[derive(Clone, Debug, Default)]
pub(super) struct ServerLog {
    ended: Option<String>,
}

impl ServerLog {
    /// Writes the joins, leaves and the end of the session among `events`.
    pub(super) fn events(&mut self, events: &[NetEvent]) {
        for event in events {
            match event {
                NetEvent::PeerJoined(peer) => println!("[Server] Peer {peer} joined."),
                NetEvent::PeerLeft(peer) => println!("[Server] Peer {peer} left."),
                NetEvent::Status {
                    status: NetStatus::Offline,
                    error,
                    ..
                } => {
                    self.ended = Some(error.clone().unwrap_or_else(|| "a script left it".into()));
                }
                _ => {}
            }
        }
    }
}

impl PlayerApp {
    /// Run as a server: no sound device is ever opened, and scripts read
    /// `host.net.server` as true.
    pub fn set_server(&mut self) {
        self.server = Some(ServerLog::default());
        self.audio = AudioOutput::offline(self.sounds.clone());
        self.audio.set_muted(true);
        if let Some(engine) = &mut self.engine {
            engine.set_net_server(true);
        }
    }

    /// Hosts the session on `address` and `port`, as `host.net.host` does;
    /// call it after Reset. The port it listens on, or why it cannot.
    pub fn host_server(&mut self, address: &str, port: u16) -> Result<u16, String> {
        let net = self.net.as_mut().ok_or("This game has no network.")?;
        net.apply(vec![NetCommand::Host {
            address: address.into(),
            port,
        }]);
        net.local_port()
            .ok_or_else(|| format!("Could not host on {address}:{port}."))
    }

    /// Why the server's session ended, once it has.
    pub fn server_session_ended(&self) -> Option<&str> {
        self.server.as_ref()?.ended.as_deref()
    }

    /// Makes every connection this game opens slow and uneven, for testing.
    pub fn set_net_conditions(&mut self, conditions: rot_app::NetConditions) {
        self.net = self.net.take().map(|net| net.with_conditions(conditions));
    }
}

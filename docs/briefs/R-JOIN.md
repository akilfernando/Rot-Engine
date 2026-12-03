# Keep game ticks running while joining a network session

**Outcome.** A creator can join by name, leave while the connection is pending and immediately start another session while the game remains responsive.

**Facts at `4feeb7c3`.** [NetDriver::join](../../crates/rot-app/src/net.rs) resolves synchronously and calls connect_timeout once for each returned address. [The player](../../crates/rot-player/src/player.rs) applies network commands on committed steps. Editor Play applies them in the behavior worker. Start from main after P5B-91 integration to avoid overlapping its network changes.

1. Move joining off the simulation path. Bound total elapsed time across addresses, tag each attempt with its owner/session, and ignore late completions after Leave, replacement Join or scene disposal. Preserve existing Lua events, states and error reporting.
2. Drive deterministic tests with delayed resolution, multiple addresses, connection failure, success and out-of-order completions. Prove ticks continue during a stalled attempt and old attempts cannot change the new session.
3. Exercise host/join/leave through Net Session in Play and a relocated player on loopback. Run the gate and report the measured tick behavior.

**Sample.** Use the existing Net Session project. Broad transport changes are outside this repair.

# Play together over a network

One running game hosts a session and others join it. The host is peer 1
and numbers each game that joins. Scripts send named messages, and every
game hears who arrives and who leaves. The engine adds no hidden
replication: your scripts decide what to send.

The sample in `examples/content/net-session` shows two games on one
machine, each moving its own capsule and seeing the other's.

## Host and join

In a [script](scripting.md), call these from a callback such as
`on_update` when a player presses a key or a Canvas button:

```lua
host.net.host(7777)               -- this machine only
host.net.host(7777, "0.0.0.0")    -- also games on the local network
host.net.join("127.0.0.1", 7777)  -- the host's address and port
host.net.leave()
```

`host.net.status()` returns `offline`, `hosting`, `joining` or
`connected`. `host.net.id()` is this game's peer number and
`host.net.peers()` lists the others.

## Send and receive

```lua
host.on("net_peer_joined", function(event, h) h.log("peer " .. event.peer .. " joined") end)
host.on("net_peer_left", function(event, h) h.log("peer " .. event.peer .. " left") end)
host.on("net:pos", function(event, h)
    -- event.from is the sender's peer number, event.data its payload.
end)
host.net.send("pos", { x = 1.5, z = -2 })     -- to everyone else
host.net.send("hello", "just you", 2)         -- to peer 2 only
```

Send plain data: numbers, strings, Booleans and tables of them. Object
handles can't be sent, because each game numbers its spawned objects in
its own way. Send a position, a name or your own ID instead. Keep
updates small and send movement about ten times a second, not every
tick. A `net_status` event reports a failed host or join, or a lost
connection, in `event.error`.

## Try it with two windows

1. Build the sample, or any game that uses `host.net`, from
   [Play and build](play-and-build.md).
2. Start the built game twice. Press **H** in one window to host and
   **J** in the other to join.
3. Move with **WASD** or the arrow keys. Each window shows its own teal
   capsule and an orange one for the other game.

Set the sample script's **Start** property to `host` or `join` to begin
without a key press, for example in a build that only hosts. You can
also press **Play** in the editor and join it from a built game.
Stopping Play, loading another scene or closing the game ends that game's
session. Play Checks always run offline.

Messages travel over TCP and arrive in the order they were sent. There's
no encryption, no NAT traversal for internet play and no automatic
transform replication. Host on `127.0.0.1` unless you mean to accept
games from other machines. [docs/LUA-API.md](../LUA-API.md#networking)
lists every function and limit.

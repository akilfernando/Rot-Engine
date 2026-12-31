# Play together over a network

One running game hosts a session and others join it. The host is peer 1
and numbers each game that joins. Objects with a **Net Sync** component
show the same movement in every game with no code, carry shared values
such as a score, scripts send named messages, and every game hears who
arrives and who leaves.

The sample in `examples/content/net-session` shows two games on one
machine, each moving its own capsule and seeing the other's. In it the
host presses N to take every game to a second room, where a walker paces
with **Sync Animator** on and G in any game asks it to step aside with
`host.net.send_to`.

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

Joining happens in the background, so the game keeps running while it
looks up the host's name and connects. The status stays `joining` until
the host welcomes the game, which then becomes `connected`. If nothing
answers within 5 seconds, a `net_status` event reports `offline` with
the reason. Call `host.net.leave()`, `host.net.join` again or
`host.net.host` while a join is in progress to give it up; a scene load
or stopping Play gives it up too.

## Find games on the local network

A host can announce itself, and players find it without typing an
address, like Unity's Network Discovery or Unreal's LAN sessions:

```lua
host.net.host(7777, "0.0.0.0")
host.net.announce("Ada's game")      -- nil stops announcing

host.on("net_found", function(event, h)
    -- event.address, event.port, event.name, event.peers, event.max_peers
    h.log(event.name .. " at " .. event.address)
end)
host.on("net_search_done", function(event, h) h.log("search finished") end)
host.net.search()                    -- listens for 2 seconds; up to 10
```

Each host is reported once per search, so a script can build a **Join a
game** list from `net_found` and call `host.net.join(event.address,
event.port)` for the one the player picks. Search finds copies with the
same [Game ID](play-and-build.md#keep-saves-across-updates), including the
project running in editor Play. If an older project has no ID, set it and
restart Play to enable local network search and announcements.

Searching uses UDP port 47,777 on the local network. On the host, a
firewall must let the game receive UDP on port 47,777 and TCP on the port
it hosts on. On the searching computer it must let the game send UDP
broadcasts and receive UDP answers from port 47,777; some firewalls do not
treat an answer to a broadcast as a reply. Only one game on a computer
can announce at a time; a second one gets a Console warning and keeps
its session. A host on `127.0.0.1` answers only searches from the same
computer. Searching does not cross the internet or reach other subnets.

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

A message sent this way always arrives, in order, so one lost packet
holds up everything behind it. For something you send often and that only
matters while it is new, such as where a player aims, let it be lost
instead:

```lua
host.net.send("aim", { x = 0.4, y = 1 }, nil, { unreliable = true })
```

It then goes by the [fast path](#the-fast-path-udp) where that is open. It may not
arrive, and one that a newer one overtook is dropped. Longer than about
1,100 bytes, it goes the ordinary way. A paused game does not get it.

### Message one object

`host.net.send_to` sends a message to the scripts on one object in the
other games, like an Unreal RPC on an actor. The object must have the same
ID in every game: a scene object with **Net Sync**, or one from
`host.net.spawn`. Any other object is an error.

```lua
host.net.send_to(door, "open", { by = host.net.id() })   -- every other game
host.net.send_to(door, "open", nil, 2)                   -- peer 2 only

-- In the door's own script:
on_net_message = function(transform, props, message, host)
    -- message.name, message.from, message.data, message.object
    if message.name == "open" then
        host.log("opened by " .. message.from)
    end
end,
```

Every script on the object that has `on_net_message` receives it, after
the tick's `host.on` network events and before `on_update`. Any game may
message any such object; the host passes the message on without reading
it. Names, payloads and limits are those of `host.net.send`. A game that
has no such object, for example because it was destroyed there, drops
the message and counts it in `host.net.stats().dropped`.

## Connection quality

Every game pings each game it is connected to once a second.
`host.net.ping()` returns the round trip in milliseconds: a client's to
the host, or on the host the mean over its clients. `host.net.ping(2)`
asks about one peer. A client talks only to the host, so it has no ping
for the other clients. `host.net.stats()` returns the role, the number
of other games, the ping, the bytes sent and received a second, and
whether updates go by UDP or TCP. On UDP it also has the per cent of
datagrams sent to this game that never arrived, over the last 5 seconds.

```lua
local ping = host.net.ping()
host.log(ping and string.format("%.0f ms", ping) or "measuring...")
```

A game that sends nothing for 5 seconds, because its cable was pulled or
its computer went to sleep, is dropped: the others hear `net_peer_left`,
and a client whose host goes quiet hears `net_status` with status
`offline` and the error "the host stopped answering".

A paused game stays connected: paused or stepped in the editor, or on a
paused menu, it keeps answering pings and a host
keeps passing messages between its other players. Its scripts do not
react until it runs again; then they receive what arrived meanwhile, in
order, a tick's worth at a time. If far more arrives during a pause than
a game can hold, its session ends with `net_status` `offline` and an
error saying so. A game that is stuck for 5 seconds, rather than paused,
is still dropped.

Turn on **Stats** in the Game view, or in a development build's toolbar,
to see a Network row such as
`Host · 3 peers · 24 ms · 1.8 kB/s · UDP · 2% lost` while a session is
live.

## Replicate movement with Net Sync

Select an object, choose **Add Component > Net Sync**, and it replicates
like Unity's Network Transform. The game that owns it sends its position
and rotation; every other game in the session shows it, smoothed between
updates and about two updates behind.

- **Send Rate** is how many updates a second the owner sends while the
  object moves, from 1 to 60. The default is 20. A still object is sent
  once a second.
- **Interpolate** blends between received positions. Turn it off to jump
  to each one as it arrives.
- **Sync Animator** also sends the object's state machine Animator, like
  Unity's Network Animator. It is off unless you turn it on.
- **Send To** is which games get the object: **Everyone**, **Near** or
  **Owner Only**. See [Large levels](#large-levels).

The host owns every synced object until a script hands one to another
game. The game that owns an object moves it however it likes, by script,
animation, physics or a Kinematic Rigid Body; the others follow:

```lua
host.on("net_peer_joined", function(event, h)
    if h.net.status() == "hosting" then
        h.net.set_owner(h.find("capsule-2"), event.peer)
    end
end)
-- In on_update: only move what this game owns.
if host.net.is_owner(capsule) then capsule:set_transform(pose) end
```

`host.net.owner(object)` tells you which peer owns it. When a game
leaves, its objects return to the host, and a game that joins late
receives every owner and position at once. During Play the Inspector
shows which game each synced object is **Controlled By**.

Net Sync replicates objects placed in the scene and objects spawned
with `host.net.spawn`, which have the same ID in every game. Objects
from `host.spawn` exist only in the game that spawned them. Net Sync
moves position and rotation only, not scale or other components.

### Large levels

In a large level, a game needs only the objects around its player. **Send
To** says which games get an object, like Unity's network visibility or
Unreal's relevancy:

- **Everyone** is the default.
- **Near** sends it to the games that control an object within **Near
  Distance** of it, 50 units unless you change it. The distance is
  measured between the objects' positions in the world, five times a second,
  from every enabled Net Sync object that game controls. Once a game has
  the object, it keeps it until it is a tenth further away than that, so
  an object at the edge does not flicker. A game that controls nothing,
  such as one that has just joined, gets everything.
- **Owner Only** sends it to the game that controls it, for example a hand
  of cards.

The host decides, also for objects another game controls, and always has
every object itself. The game that controls an object always has it too.

In a game that is not sent an object, the object is **hidden**, not
destroyed. It and everything under it stop drawing, colliding, animating
and running scripts, as if switched off with `set_enabled(false)`:
`on_disable` runs, and `on_enable` when it comes back. It comes back where
it is by then, without sliding there, with its shared values and Animator
as they are now. The values that changed meanwhile arrive as `net_value`.

While an object is hidden in a game, scripts there still find it with
`host.find`:

- It stays where it was last seen, and `host.net.value` returns the last
  value received.
- `object.enabled` and `set_enabled` read and set the object's own switch,
  which applies when the object comes back. Saves keep that switch too.
- Messages sent to it with `host.net.send_to` do not reach that game.
- Destroying a spawned object removes it there as well.

A spawned object that is out of range arrives hidden, and so does an
object with Near or Owner Only when a game joins, until the host says the
game gets it. A Net Sync object under a hidden one is hidden with it, and
a Near object above one that a game gets is sent as well.

[World Parts](scene.md#large-worlds-in-parts) do not follow the session. Each
game brings them by its own active camera, or by the one object in **Measure
From**. When a client walks away from the host, the host has no ground under
that player, and a server with no window measures from its scene's camera.
Keep what synced objects stand on and run into in the scene itself, and use
World Parts for scenery. A build warns about a scene with both.

A script on the host can decide for one game, whatever **Send To** says:

```lua
host.net.set_visible(ghost, 2, true)    -- peer 2 always gets it
host.net.set_visible(ghost, 2, false)   -- peer 2 never gets it
host.net.set_visible(ghost, 2, nil)     -- back to Send To
```

This lasts until the object, that game, the scene or the session goes. The
game that controls an object has it even so. Hiding saves traffic and
work; do not rely on it alone to keep a secret, since every game's scene
file still holds the object. An older editor refuses a scene that uses
**Send To**.

### Animators

With **Sync Animator** on, the game that owns the object sends its
Animator's current state, the time in it, any transition in progress, the
playback speed and the parameters that changed, at the **Send Rate**.
Every other game shows the same state and pose, about two updates behind
like the position, and takes no transition of its own. Layers and blend
trees follow through the parameters.

- A trigger set in the owning game reaches every other game once: there it
  is set for the one tick its update arrives, and `on_animation_event`
  markers still fire as the clips play.
- Only changes are sent. While nothing changes, a running Animator sends
  its time once a second; one that has not started sends nothing. A game
  that joins receives every parameter. A typical update is about 110 bytes
  per object; the largest possible, with every one of 256 parameters and
  triggers, is under 8 KB.
- In a game that does not own the object, `set_float`, `set_trigger`,
  `play`, `speed` and the other Animator writes are ignored, with one
  Console warning. Check `host.net.is_owner` first.
- Root Motion moves the object only in the owning game; the others follow
  its position through Net Sync. Two Bone IK targets and single-clip
  Animators are not sent. Only the object's first state machine Animator
  is synced.

### Let the host decide where a player is

With plain Net Sync the game that controls an object says where it is, and
everyone believes it: a changed copy of your game can walk through walls.
Turn on **Host Decides** on the player's Net Sync and the host decides
instead. The player's game sends what the player presses, the host moves
the character, and its answer counts. So that the player does not wait for
that answer, the same movement script runs in the player's game at once,
as in Unity's Netcode for Entities or Unreal's Character Movement.

1. Give the player a **Character Controller** and a **Net Sync** with
   **Host Decides** on.
2. Write its movement as `on_predict`. The host and the player's game both
   run it, so it may use only what it is given:

   ```lua
   return {
     properties = { speed = 5.0 },
     on_predict = function(state, input, dt, host)
       local down = state.grounded and 0 or -4 * dt
       local step = host.properties.speed * dt
       local moved = host.move(state, {input.move_x * step, down, input.move_z * step})
       state.grounded = moved and moved.grounded
     end,
   }
   ```

3. Let the host spawn each player and hand it over in the next tick:

   ```lua
   host.on("net_peer_joined", function(event, host)
     new = {player = host.net.spawn(player_prefab, pose), peer = event.peer}
   end)
   -- In on_update. The object is there from the next tick on.
   if new and new.player.transform then
     host.net.set_owner(new.player, new.peer)
     new = nil
   end
   ```

[Steps that can run again](../LUA-API.md#steps-that-can-run-again) lists
what `on_predict` can use. The same script works for the host's own player
and in a game without a network; those take no detour. The sample in
`examples/content/host-decides` has two to four players, a wall and a
sliding platform.

**When the two differ.** The player's game keeps its last two seconds of
input. If the host's answer is more than 0.005 away, it takes the answer
and runs the inputs after it again. The object then glides to the right
place in 0.15 seconds; the camera and everything below it glide with it.
Past 3 units it jumps. Set the Animator and play sounds in `on_update`, which
never runs a tick again. **Stats** and `host.net.stats().corrections` count
corrections in the last second. On a steady line there should be none while
a player walks among things that stand still. These can cause one:

| What differs | Why | What to do |
| --- | --- | --- |
| Moving platforms and doors, other players | Steps meet them where this game shows them now, which is a little behind the host | Expect a small correction on contact |
| Dynamic bodies | Every game has them somewhere else, so steps go through them on both sides | Block players with something that stands still |
| An object only one game has switched off, moved or hidden | The step meets it in one game | Change it in every game, for example with a shared value |
| The script's properties | Each game has its own copy | Change them in every game |
| `on_update` moving the object in the player's game | The host does not see it | Move it in `on_predict`, or on the host |
| Another computer's `math.sin` | Its last digit can differ | Nothing: far below 0.005 |

A host script may still move the player, for example to a respawn point or
with a push. The player's game takes that over with the next answer.

**What the host checks.** Nothing the player's game says about a place is
used. The host runs one step for each of its own ticks, and at most 15
more to make up for ones that arrived late, so sending more or faster
gains nothing. It keeps at most 32 waiting inputs and drops the oldest
past that. An input it has already run, one over 256 ticks ahead, a number
past what the action can give, an unknown action or an object the sender
does not control is dropped, and Play goes on. A step whose result cannot
be used, such as a turn past 10,000 radians or a place out of the world
for the object, a collider below it or its camera, is left out with one
line in the Console. The player's game holds the host's answers to the
same rules, so a step for one game never ends the other's Play. What is
not checked: mouse movement has no limit of its own, and a game that
spawns its own player chooses the place, so let the host spawn it. Shared
values, Animators and messages come from the controlling game as before.

**What happens when...**

| | |
| --- | --- |
| An input is lost | Each is sent three times. If all are, the host goes on without it and corrects the player |
| No answer comes for two seconds | The player stands still and goes on with the next answer |
| Control changes | Inputs still on their way are dropped. The new game starts from where it sees the object |
| A game joins late | It gets the object from the host like any other |
| The object is out of reach by **Send To** | The game that controls it always has it; for the others it goes and comes back as with plain Net Sync |
| The player's game pauses, or its time scale is 0 | It sends nothing; the character stands still on the host, also in the air |
| The host hitches | It catches up as far as its 15 steps go. If it is still behind a second later, it passes over the oldest inputs: one correction and no lasting delay |
| The host pauses | The player goes on for two seconds, then waits, and is corrected |
| The time scale is something else | `on_predict` still gets whole ticks, so both games agree |
| The object is switched off or destroyed on the host | Its steps stop and its inputs are dropped |
| The host leaves | The player goes on alone from where it is |
| The host loads a scene for everyone | Everything starts anew in the new scene |

Everyone else sees the object as with plain Net Sync. Without an
`on_predict` script, only the host moves an object with **Host Decides**,
and the game that controls it sees that a little behind.

### Physics objects

Net Sync works beside a **Dynamic** Rigid Body, like Unity's Network
Rigidbody: a thrown ball or a pushed crate looks the same to every
player. The game that controls the object simulates it and sends its
velocity with its position. Every other game moves it to the received
position instead of simulating it, so gravity and forces there do not
move it, yet things in that game still collide with it and are pushed
by it. When control moves to another game, the object carries on from
where that game shows it, at the velocity it last received.

The Rigid Body stays Dynamic in the scene and `body_type` still reads
`"dynamic"`; `RigidBody.simulated` is `false` while another game
controls it. `set_velocity`, `add_force` and `add_impulse` on such a body
do nothing and write one warning to the Console, so check
`host.net.is_owner` first:

```lua
if host.net.is_owner(ball) then
    ball:component("RigidBody"):add_impulse({0, 5, 0})
end
```

Games do not predict or extrapolate a Dynamic body. One they do not
control shows about two updates behind, like any synced object, and a game
cannot push another game's body with its own physics. With **Host
Decides** the host simulates the body whichever game controls it.

### The fast path (UDP)

Net Sync's positions and Animators go by UDP when they can, so a lost
packet costs one update of a few objects rather than holding up every one
behind it. There is nothing to turn on. The host uses the same port number
for UDP as for TCP; when it first has something to send this way, it gives
each game a random key over TCP, and the two try UDP out. If an answer
comes back, updates go that way. If not, because a firewall or router
blocks UDP or another program has the port, everything stays on TCP and
works the same, only slower to recover from loss. Each game has its own
path, so one can be on UDP and another on TCP in the same session.

- An object's last position is sent by TCP as well, a quarter of a second
  after it stops, and once a second while it keeps moving. Animator
  states, triggers and Boolean parameters always go by TCP. So everything
  ends up right however much is lost.
- If nothing comes back by UDP for 3 seconds, updates return to TCP. The
  games keep trying, and go back to UDP when it works again.
- Spawns, shared values, owners, scene loads and ordinary messages always
  go by TCP.
- To let games on other computers use it, allow the game's port for UDP as
  well as TCP in the host's firewall.

The traffic is **not encrypted**. A datagram counts only if it carries the
session's key, comes from the address the game joined from and passes
every check a TCP message does, so a stranger who only knows your address
can do nothing with it, and gets no answer. But someone who can read the
traffic, for example on the same open Wi-Fi, can read the key and forge
updates. Do not host for strangers over a network you do not trust.

### What another game can send

A changed game can send any place, spawn, value or message the rules
allow. These do not end your game by themselves, and it is the same for a
player whose host has a changed game:

- **A place that cannot be used**, for example one that takes a collider
  or light below the object out of the world, or turns a sphere collider
  below an unevenly scaled parent. It is left out: the object stays where
  it was and follows the next good one. If a parent moves later so that a
  place no longer works, the object goes back to where it was.
- **A spawn that cannot be used**, such as an uneven scale on a prefab
  with a sphere collider. The other spawns of the tick appear.
- **A body thrown out of the world.** In a session it stops at the end of
  the world with a line in the Console.

The Console names the player once for each kind. After 64 such lines it
has room for one more every 10 seconds.

Your own scripts decide what a message means, and a changed game can send
one your script did not expect, such as a number where it reads a table.
If a script fails while it handles a message, a shared value or a player
who joins or leaves, Play in the editor stops and shows the error. A built
game and a server write the error once for each script and event, leave
out the rest of that handler and call the others. This also covers what a
coroutine does later if such a handler started it.

In a built game these handlers have instructions of their own. If messages
and shared values use up a tick's worth, the rest of that tick's are
dropped. Players who join or leave and scenes that load are always told.

What a handler calls has limits of its own as well: 256 `host.net` calls,
1,024 physics queries and 4,096 events a tick, and 64 waiting coroutines a
script. A player who sends much uses up those, not the ones of your
`on_update`. All players share them.

These still end the game:

- A mistake anywhere else, for example in `on_update`.
- A mistake in a `net_status` handler.
- A mistake in a script on an object that another player spawned, outside
  a message handler. Such scripts also share the limits of your own.
- A script that moves an object out of the world, also from a place near
  the end of it where another player left the object.
- Handlers that keep all they hear, for example in a global table, until
  the scripts have no memory left.

So check what you read in the first case too:

```lua
local score = host.net.value(capsule, "score")
if type(score) ~= "number" then score = 0 end
```

## Spawn objects in every game

Players, projectiles and pickups are spawned while playing, like
Unity's `NetworkObject.Spawn`. Give your script a prefab property and
call `host.net.spawn` instead of `host.spawn`:

```lua
properties = { ball = "prefab" },
-- In on_update:
if host.button("fire").pressed then
    local ball = host.net.spawn(props.ball, pose)
end
```

The prefab appears in every game in the session with the same ID, and a
game that joins later receives it too. The game that spawned it controls
it: if the prefab has **Net Sync**, that game moves it and the others
follow. The host can hand it to another game with `host.net.set_owner`.

`host.destroy` on a spawned object removes it from every game. Only the
game that controls it, or the host, may destroy it. When a game leaves,
the objects it controls go with it, and a game that leaves the session
removes every spawned object it was showing. Outside a session
`host.net.spawn` is the same as `host.spawn`.

A game spawns up to 64 objects a tick and holds up to 1,024. What its
handlers of messages spawn is counted apart, with the same limits. The
players of a host share 1,024 between them, whatever the host has spawned:
an object past that disappears again in the game that spawned it. The
prefab must be one a Script property in the scene refers to, in every
game. If a game receives a spawn it can't create, it skips it and writes
one warning to the Console.

## Share values on synced objects

Health, a score or a team colour belong to an object, like Unity's
`NetworkVariable` or an Unreal replicated property. The game that
controls an object with **Net Sync** sets named values on it, and every
game reads the same values:

```lua
local score = host.net.value(capsule, "score") or 0
host.net.set_value(capsule, "score", score + 1)

host.on("net_value", function(event, h)
    -- event.object, event.key, event.value (nil when removed), event.from
    h.log(event.key .. " is now " .. tostring(event.value))
end)
```

The game that sets a value reads it back at once and hears no event;
every other game hears `net_value` when it arrives. A game that joins
later receives every value, after the spawned objects, with one
`net_value` each. Setting `nil` removes a value, and setting the value
it already has sends nothing.

Only the game that controls the object may set its values: the host,
until it hands the object on, or the game that spawned it. Elsewhere
`set_value` is an error naming the controlling peer. Values stay when
the host hands the object to another game, and go when a spawned object
is destroyed. Outside a session values work in that game alone, so one
script serves single-player and network play; starting or leaving a
session clears them.

A value is `nil`, a Boolean, a number, a string up to 256 bytes or a
list of 1 to 4 numbers, such as a colour. Keys are 1 to 32 bytes, an
object holds up to 16 values that your game added, and a game makes up to
256 changes a tick. What a handler of a message adds is counted apart. The
players of a host share 32 on an object, whatever the host has added: one
past that is removed again in the game that set it. For larger or one-off
data, send a message.

## Load a scene for everyone

The host can take every game in the session to another scene, like
Unity's `NetworkSceneManager.LoadScene` or Unreal's `ServerTravel`:

```lua
if host.net.status() == "hosting" then
    host.net.load_scene("arena.scene.json")
end
host.on("net_scene_loaded", function(event, h)
    -- event.scene; event.waiting lists games still loading after 30 s
end)
```

Only the host may call it. The scene is named as for `host.load_scene`,
and games name it to each other by its scene ID, so it must be in every
game's Scenes in Build. Each game hears `net_scene_loading` as the last
network event of a tick and loads the scene before its next one. The
session carries on: the status, peer numbers and pings stay.

- Objects from `host.net.spawn`, shared values and owners end with the old
  scene. The host owns every Net Sync object in the new one and hands
  them out again, for example from `net_scene_loaded`.
- What a game sends from the old scene after it hears the load is dropped
  and counted in `host.net.stats().dropped`, and so is anything another
  game sent before it heard the load. What arrives for the new scene
  while a game loads waits for it.
- The host hears `net_scene_ready` or `net_scene_failed` for each game,
  and every game hears `net_scene_loaded` once all have loaded, or after
  30 seconds with the games still loading in `event.waiting`. A loading
  game is not dropped for being quiet during those 30 seconds.
- A game that can't load the scene leaves the session with the reason and
  plays on alone in its old scene.
- A game that joins after a load first loads the session's scene; the
  others hear `net_peer_joined` once it has.
- One load runs at a time. `host.load_scene` still leaves the session and
  loads the scene in that game alone.

## Try it with two windows

1. Build the sample, or any game that uses `host.net`, from
   [Play and build](play-and-build.md).
2. Start the built game twice. Press **H** in one window to host and
   **F** in the other to find that game and join it. **J** joins this
   computer's host directly. To play across computers, set the sample
   script's **Address** property to `0.0.0.0`.
3. Move with **WASD** or the arrow keys. The host moves the teal
   capsule and the game that joined the orange one; each window shows
   both, kept in step by Net Sync.
4. Press **B** to throw a ball from your capsule. It is a Dynamic Rigid
   Body: your game's physics bounces and rolls it to a stop, the other
   window shows it in the same place, and after six seconds it
   disappears from both.
5. Chase your ball and touch it to catch it. Your capsule's score goes
   up in both windows, and a third window that joins later shows it too.

Set the sample script's **Start** property to `host`, `find` or `join` to
begin without a key press, for example in a build that only hosts. `auto`
hosts in player 1 and joins in every other player, as below. You can
also press **Play** in the editor and join it from a built game.

## Play with several players from the editor

Like Unity's Multiplayer Play Mode or Unreal's Number of Players, the
editor can start the other players for you:

1. Choose **2 Players**, **3 Players** or **4 Players** in **Players**
   beside **Play**. The choice is kept for each project in the editor's own
   settings, not in the scene.
2. Press **Play**. The editor runs the game in the Game view as player 1,
   and one more game window opens for each other player, titled
   **Player 2** and so on, already running the open scene.
3. **Stop** closes the extra windows. So do a Play restart, a Play that
   fails to start, and closing the editor. A window you close yourself is
   just gone; Play goes on.

A script tells the players apart with `host.net.play_player`: 1 in the
editor and in an ordinary game, 2 to 4 in the extra windows.
`host.net.play_players` is how many there are. Neither can be changed:

```lua
if host.net.play_player == 1 then
    host.net.host(7777)
else
    host.net.join("127.0.0.1", 7777)
end
```

The extra windows run the project's Scenes in Build, starting at the open
scene, from the saved files: save first to include your changes, or the
Console says they run the saved version. Play cooks them once into
`.rot-cache/play-players/` inside the project with the build's own cook and
reuses that while nothing changes, so a second Play starts at once. A cook
error stops Play with the build's message in the Console.

Extra players make no sound while **Mute Extra Players** is on, under
**Players**; it is on by default. **Pause** and **Step** act on the
editor's game only: the extra windows keep running, and a paused editor
stays in the session. With **1 Player**, Play is exactly as before.
Stopping Play, loading another scene with `host.load_scene` or closing
the game ends that game's session; `host.net.load_scene` keeps it. Play
Checks always run offline.

## Test with a slow connection

Like Unity's Network Simulator, **Connection** beside **Players** makes
Play's network slow and uneven, so you see what a player on a poor line
would see before any player does. It applies to the editor's game and to
every extra player, and is kept for each project in the editor's own
settings, not in the scene.

| Connection | Delay | Jitter | Stalls | Loss | Reordering |
| --- | --- | --- | --- | --- | --- |
| **Good** | none | none | none | none | none |
| **Fair** | 40 ms | up to 10 ms | none | none | none |
| **Slow** | 120 ms | up to 40 ms | 0.5% | 0.5% | 0.5% |
| **Poor** | 250 ms | up to 150 ms | 3% | 3% | 3% |

**Custom** sets the numbers yourself: a **Delay** of 0 to 500 ms added to
everything each game sends, a **Jitter** of 0 to 500 ms added at random on
top, and three chances:

- **Stalls**, 0 to 10%, is for what goes by TCP: a send waits 300 ms more,
  as a lost packet does before TCP sends it again. A stall holds everything
  sent after it too, and then it all arrives at once. By TCP nothing arrives
  out of order and nothing is lost.
- **Loss** and **Reordering**, 0 to 50%, are for what goes by UDP: a
  datagram never arrives, or waits 50 ms more while later ones pass it.

Each game delays what it sends, so a ping between two games reads about
twice the delay. The limits keep every wait under 1.3 seconds, so no
setting makes a game look gone.

A built game takes the same numbers on its command line, as `--net-delay`,
`--net-jitter`, `--net-stall`, `--net-loss` and `--net-reorder`, and writes
`[Net] Test conditions on: ...` to its log. Only a Development Build, or
an extra player that the editor's Play starts, accepts them; any other
build refuses them and does not start.

## Run a server with no window

`rot-player --server` hosts the game's start scene with no window, no GPU
and no sound device, like a Unity dedicated server build or an Unreal
dedicated server. It runs in real time until you stop it and works in
any build:

```sh
rot-player --server                       # this computer, port 7777
rot-player --server --port 7000 --address 0.0.0.0   # other computers too
```

It writes `[Server] Peer 2 joined.` and `[Server] Peer 2 left.` as games
come and go, and the scripts' logs. To stop it, type `stop` and press
Enter, or end its input; it says `[Server] Stopped after N ticks.`, and
every game in the session hears that the host closed it. Ctrl+C ends it
at once; the connections close with it. If the session ends, for example
because a script calls `host.load_scene` or `host.net.leave`, the server
stops with the reason. A server reads its input, so run it from a
terminal or a script that keeps the input open.

The server is still a player to scripts: it is the host, peer 1, from its
first tick, and `host.net.status()` is `"hosting"`. A script tells it is
running with no window with `host.net.server`, which is `true` only
there, and skips what only a player at the screen needs:

```lua
if host.net.server then
    host.log("waiting for players")
elseif host.net.status() == "offline" then
    host.net.join("127.0.0.1", 7777)
end
```

A script need not call `host.net.host` on a server. If one does, the
session starts again on the address and port it names, and games already
in it are dropped.

Messages travel over TCP and arrive in the order they were sent, unless
you send them as `unreliable`. There's no encryption and no NAT traversal
for internet play. What another game controls shows a little behind. Host on `127.0.0.1` unless you mean to accept
games from other machines. [docs/LUA-API.md](../LUA-API.md#networking)
lists every function and limit.

# Script Calls

Open `lever-door.scene.json` and press Play. The orange runner walks to the
right at two metres a second. When it passes the yellow lever, the lever
tips over and opens the blue door, and the Console shows
`Door opened by Lever` and `Door open: true, rising 3 m`. The door rises
three metres in two seconds. The runner waits in front of it until it is
all the way up, then walks under it and stops at the far end. The camera
keeps the runner in the same place on screen the whole way.

Each object has its own script in `Assets/`:

- `Door.lua` offers three functions in its `functions` table: `open`,
  `is_open` and `raised`. Each receives the door's own `properties` and
  `host`, then the caller's arguments.
- `Lever.lua` gets the door's script with `properties.door:script("Door")`,
  calls `door:call("open", host.self.name)`, then reads back
  `door:call("is_open")` and `door.properties.height`.
- `Runner.lua` asks `door:call("raised")` each tick and waits at `stop_x`
  until the door has risen.
- `Follow.lua` moves the camera in `on_late_update`, which runs after every
  `on_update` in the tick. It reads the runner's pose from this tick, so the
  camera does not trail a tick behind.

Change `speed` on the Door to see the runner wait longer or not at all.
The rules for calls are in the [Lua API](../../../docs/LUA-API.md#script).

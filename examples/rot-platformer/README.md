# Canopy Crossing

Follow the coins through Canopy Crossing, Fern Ravine and Amber Summit. Each course has ten coins. If you
miss a jump, you return to the meadow and keep the coins you collected.
Reaching a flag shows the overlook, then opens the next course with your score. The third flag completes the trail.

In the Rot Engine Project Hub, choose **Open Project** and select this
folder. The project opens `title.scene.json` and imports its assets.
Start editor **Play**, then choose **Play** on the title to load the trail.
Each flag records a course time, and the first two flags unlock the next
course. On a later launch, **Continue** opens the highest unlocked
course. The Console reports your time and the best saved time for that course.

Choose **Options → Change Jump** to bind another key or button. Jump and
Music volume stay in effect across restarts. Editor Play saves belong to
this project and can be cleared from **Edit → Clear Play Save Data…**.
**Quit** returns
to editing in the editor or closes the standalone game.

Click the **Game** image to take control of the trail. **Esc** or gamepad
**Start** opens the pause menu, which also offers **Options** and **Quit**.
Switch to **Scene** during Play for the editor camera. Choose an aspect
ratio or **Maximize on Play** in the Game toolbar. To work directly on the
course, open `level-1.scene.json`.

| Input | Action |
| --- | --- |
| **W A S D**, **arrow keys**, or **left stick** | Move relative to the camera |
| **Either Shift** | Run |
| **Mouse movement** or **right stick** | Look right to turn right and up to look toward the sky |
| **Scroll wheel** | Zoom |
| **Space** or the **lower face button** | Jump |
| **F4** | Change the first Jump control |
| **M** | Toggle the Music bus between full and quarter volume |

After **F4**, press another key or gamepad button. The Console reports the
new binding. **Esc** cancels a pending capture.

The editor Console reports your score and logs when you reach each flag.
In a standalone game these messages go to the terminal. Choose **File →
Build…** and select a Linux output folder. Run `application` from that
folder, then choose **Play** or **Continue** on the title. The folder contains everything it
needs and can be moved as a unit.
See the [getting started guide](../../docs/guide/getting-started.md).

## How it works

- **Menu Controls** listens for Canvas clicks and manages the title, pause
  and Options canvases through `menus.lua`.
- **Player** owns a capsule Character Controller. `player.lua` reads the
  movement actions, applies gravity and turns the skinned **Runner Rig**.
  The rig's Locomotion state blends Idle, Walk and Run by speed, and
  crossfades to Jump in the air. `runner_footsteps.lua` plays alternating-pitch
  one-shots from the Walk and Run foot-contact markers.
  A Particle System emits a dust puff when the Player lands.
- **Follow Camera** orbits the player using the mouse. Its sphere cast shortens
  the camera's distance when a blocker on the Ground layer is behind the player.
- **Goal Camera** overlooks the summit. The first finish event asks Lua to
  blend to it over one second.
- The islands use the imported geometry as Mesh Colliders. Windward Rock
  has zero friction and Side Meadow has 0.8 bounciness for rigid bodies.
- **Level Ambience** loops a wind pad. **Summit Flag** has a spatial hum
  that fades with distance from the active camera. The Player's Audio Sources
  play each footstep and jump as one-shots.
- **Trail Music** loops a streamed FLAC on the Music bus. Press **M** to
  lower it while leaving the effects at their current level. The pause menu
  freezes Music and SFX. Its buttons still play **Menu Click** on the UI bus.
- Each route coin spawns a short golden particle burst, plays a chime and
  removes itself. The Kill Plane's `game.lua` keeps score and requests a
  respawn. A looping sparkle marks each flag, whose sensor reports the finish.
- In **Project Settings → Physics**, Pickup interacts only with Player.
  Route coins and spawned bonus coins inherit Pickup from the Coin prefab.
  Islands, the overhang and its pillar use Ground. The Kill Plane uses Enemy
  and the flag sensor uses Default.

## Asset credits

| Files | Source and license |
| --- | --- |
| `Assets/Kenney/*.glb`, `Assets/Kenney/Textures/colormap.png` | Kenney's [Starter Kit 3D Platformer](https://github.com/KenneyNL/Starter-Kit-3D-Platformer/tree/3fa8a04b1c01ab23db43123d4ce814a34c3fc7f0), [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Copied from [Rot Yard](../rot-yard/README.md). |
| `Assets/runner.glb` | Kenney's [Animated Characters 1, v1.1](https://opengameart.org/content/animated-characters-1), [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Combines the medium character with its Survivor Female A texture and the source Idle, Run and Jump clips in one GLB. Rot Engine derived the one-second Walk loop by resampling Run over the same stride phase and blending toward the first Idle pose, with less motion in the hips and spine. |
| `Assets/*.wav`, `Assets/Trail Music.flac`, `Assets/Heart Strip.png`, `Assets/*.lua` | Synthesized and authored for Canopy Crossing. Dedicated to the public domain under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). |

Collecting a route coin removes it and places a bonus coin at a random spot
on the starting meadow. Collect the bonus to move it again. The ten route
coins count toward the flag total. The route coins are placed instances of
`Assets/Coin.prefab`. The kill plane's Script uses the same asset to spawn
the bonus, and its parent tells the coin script to tint it blue and skip
scoring. The Player Script exposes speed, run multiplier and jump height in the Inspector.
Bonus positions repeat when you restart
Play, so the sample can be replayed with the same inputs.

The **Game HUD** Canvas shows route coins and three hearts. Falling costs
one heart and returns the player to the meadow. After the third fall the
hearts refill after a short pause. Reaching the last flag reveals **Trail Complete**.

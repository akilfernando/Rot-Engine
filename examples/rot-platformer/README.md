# Canopy Crossing

Follow the coins through Canopy Crossing, Fern Ravine, and Amber Summit.
Each course has ten route coins, a checkpoint on Fern Ledge, and a summit
flag. A fall or enemy contact costs one heart and sends you back to the
checkpoint or the starting meadow. You keep the coins you have collected.
Jump on top of an enemy as you come down to defeat it and bounce clear.

Board the Meadow Ferry from Side Meadow and jump back to Windward Rock
as it reaches the other end. Keep clear of the Bark Beetle on Fern Ledge
and the Moss Mite on Side Meadow. The third lost heart opens **Game Over**.
**Retry** resets this course's hearts, coins, enemies, and checkpoint.

Each flag records your time and shows the course results. Choose
**Continue** to take your score into the next course. The last flag shows
**Trail Complete** and lets you return to the title. On a later launch,
**Continue** on the title opens the highest unlocked course.

## Open and play

In the Rot Engine Project Hub, choose **Open Project** and select this folder.
The project opens `title.scene.json` and imports its assets. Start editor
**Play** and choose **Play** on the title. Click the **Game** image to give
it input. Switch to **Scene** for the editor camera or open `level-1.scene.json`
to work directly on the first course.

In `level-1.scene.json`, open **Window → Play Checks…** and choose **Run
Saved Check**. The saved replay drives the runner to the flag and checks
that the course results open.

| Input | Action |
| --- | --- |
| **W A S D**, **arrow keys**, or **left stick** | Move relative to the camera |
| **Either Shift** | Run |
| **Mouse movement** or **right stick** | Orbit the camera |
| **Scroll wheel** | Zoom |
| **Space** or **South** (bottom face button) | Jump |
| **Esc** or **Start** | Pause, resume, or back out of Options |
| **Tab**, **arrow keys**, or **D-pad** | Navigate menus |
| **Enter** or **South** | Activate the focused menu button |
| **F4** | Change the first Jump control |
| **M** | Toggle Music between full and quarter volume |

**Options** is available from the title and pause menus. Drag the **Music**
or **Effects** slider, or focus it and press left or right, to set each
volume. Choose **Change
Jump**, then press the key or gamepad button you want. **Esc** cancels a
capture. South still activates menu buttons after rebinding Jump.

The engine stores the Jump control and both volume settings alongside
unlocked courses and best times. Editor Play has its own save for the project
under **Edit → Clear Play Save Data…**. **Quit** stops editor Play or closes
the standalone game.

Choose **File → Build and Run** on Windows or Linux. Select a new output
folder to package the title and all three courses. Move the whole folder
to relocate the build, then run `application.exe` on Windows or
`application` on Linux and choose **Play** or **Continue**.
The window opens as **Canopy Crossing** and fills with the authored game.
The display name and product version are in **Project Settings → Build**.
[Play and build guide](../../docs/guide/play-and-build.md)

## How the sample is built

In the first course, **Grass 01** switches to three simple blades below
9% of the view height. Find the alternate in **Mesh Renderer → Level of Detail**.

- **Menu Controls** runs `Assets/menus.lua` for the title, pause, Options,
  Game Over, and results canvases. Menu Click plays on the UI bus. The
  results camera finishes its blend before the results pause the simulation.
- **Player** uses a capsule Character Controller. `Assets/player.lua` reads
  movement, applies gravity, and turns the skinned Runner Rig. The Animator
  blends Idle, Walk, and Run by resolved movement speed and crossfades to
  Jump. `Assets/runner_footsteps.lua` plays alternating-pitch one-shots at the
  animation's foot contacts. A Particle System emits dust on landing.
- **Follow Camera** orbits the player and uses a Ground sphere cast to shorten
  its arm near obstacles. **Goal Camera** blends in when the finish sensor
  on the summit flag activates.
- The islands use Mesh Colliders. **Meadow Ferry** combines an imported mesh
  blocker and kinematic Rigid Body. `Assets/moving_platform.lua` moves it
  from its authored start. The checkpoint is a Pickup-layer sensor beside
  the route on Fern Ledge. The Player script stores its respawn position and
  tints the marker green.
- **Bark Beetle** runs `Assets/patroller.lua` and reverses at ledge edges.
  **Moss Mite** runs `Assets/chaser.lua` and pursues nearby players while
  there is ground ahead. `Assets/Scripts/enemy.lua` holds the Ground raycast
  and stomp tests. Both enemies use Enemy-layer sensors. The Player spawns
  a detached **Enemy Burst** prefab when a stomp defeats either type.
- The route coins are instances of **Coin**. Each collected route coin emits
  **Coin Burst**, plays a chime, adds a point, and puts a blue bonus coin in
  the starting meadow. Touching the bonus moves it again. Bonus coins do
  not count toward the course total.
- The **Kill Plane** runs `Assets/game.lua` for score, damage, and finish events.
  Its fallback height check catches falls outside the plane. The Game HUD
  shows coins and hearts. `Assets/Scripts/progress.lua` saves unlocks and
  best times. Pickup interacts only with Player in **Project Settings →
  Physics**.
- **Trail Music** streams a FLAC on Music. **Level Ambience** loops a wind
  pad and **Summit Flag** emits a spatial hum. Jump, footsteps, coin pickup,
  and damage use synthesized one-shots.

## Asset credits

| Files | Source and license |
| --- | --- |
| `Assets/Kenney/*.glb`, `Assets/Kenney/Textures/colormap.png` | Copied from [Rot Yard](../rot-yard/README.md). Kenney's [Starter Kit 3D Platformer](https://github.com/KenneyNL/Starter-Kit-3D-Platformer/tree/3fa8a04b1c01ab23db43123d4ce814a34c3fc7f0), [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). |
| `Assets/runner.glb` | Combines the medium character, Survivor Female A texture, and Idle, Run, and Jump clips. Rot Engine derived the one-second Walk from Run, adjusted the Idle and Jump arm poses, and aligned the Walk and Run loop endpoints. Kenney's [Animated Characters 1, v1.1](https://opengameart.org/content/animated-characters-1), [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). |
| `Assets/*.wav`, `Assets/Trail Music.flac`, `Assets/Heart Strip.png`, `Assets/*.prefab`, and Lua scripts | Synthesized or authored for Canopy Crossing. [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). |

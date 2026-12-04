# Hands-on checklist

Checks only a person at a focused window can do: 27 open rows of size `user`
in [follow-ups.csv](follow-ups.csv), grouped so each project is opened once.
About 77 minutes of checks plus 10 of setup; D2 and G4 are matters of taste
and can wait. An agent wrote the steps on 2026-12-04 from the guide, the
editor's strings and the code. Nobody has walked them, and four steps are
marked **UNCONFIRMED**. The CSV rows are the record: tell an agent what you
saw and it marks the row done or files the fault.

Each item says **Open**, **Do**, **Works** and **Fault**.

## 0. Before you start (setup, about 5 minutes, not timed below)

- **Refresh the install first.** The installed `~/.local/bin/rot-editor` dates from
  Dec 3 03:55. It predates Vehicles, Player Look, drag scrolling, the camera
  framings, the Walk Controller and the recovery changes that several items need.
  From the main checkout, at current main: `python3 scripts/install_local.py`.
- Copy the samples so the originals stay clean:
  `mkdir -p ~/rot-hands-on/builds && cd ~/Projects/rot_engine && cp -r examples/rot-yard examples/content/{harbor-bell,platformer-2d,terrain,ui-scroll,ui-slider,ui-toggle,ui-input,chase-camera,vehicle,net-session} ~/rot-hands-on/`
- To open a copy, use **Projects → Open Project… → Browse…** and pick the
  `.scene.json` named in the group (Browse… opens a scene file, per the code).
- Have headphones or speakers ready (D1). Plug in a gamepad if you have one (F2, G1).
- For A7/A8 you need an MCP app (for example Claude Code) with `rot-mcp` registered.
- **Your editor's pid** (A3, A10): agents may have test editors open on workspace 2,
  so do not match by name. Run `sleep 3; hyprctl activewindow -j | grep '"pid"'`
  and click your editor within the three seconds.

Projects are ordered so that you open each one once. Within each group, the
one-minute checks come first unless one check depends on another. Builds are
done inside each group, and section H runs all of them from a terminal.

---

## A. New project "Hands-On" (File → New Project, Basic 3D)

A1 and A2 happen while you create the project, so they come first.

### A1. Editor shell — Native file choosers and interactions that require OS focus need a hands-on review (2 min)
- Open: **Projects → New Project…**. Enter **Project Name** `Hands-On`.
- Do: 1. Click **Browse…** beside **Location** and choose `~/rot-hands-on` in the system dialog. 2. Later in the session, also use **Browse…** in **Open Project…** (every group), **Assets → Import…** (any image, then Cancel) and **Browse…** in **Build Application** (B1).
- Works: Each system dialog opens on top with keyboard focus, and its choice fills the field. Cancel leaves the editor as it was.
- Fault: The dialog opens behind the editor, the editor freezes while it is open, the path is ignored, or Cancel shows an error.

### A2. Lighting and shadows — First-frame time of a new shadowed Basic 3D project in a focused window (1 min)
- Open: Continue from A1. Choose **Basic 3D**.
- Do: 1. Start a stopwatch as you click **Create Project**. If you are offered an AI app, choose **Not Now**. 2. Stop it when the lit cube with its shadow on the ground first appears.
- Works: The scene appears within the 2 s "Open a small project" budget, and the cube's shadow is attached at its base with clean ground (no stripes).
- Fault: The time is over 2 s, there are blank or black frames before the scene, or the ground shows shadow acne or stripes.

### A3. Scene view — Open time and idle frames of the new-scene look in a focused window (2 min)
- Open: Continue in Hands-On. Leave the window focused.
- Do: 1. Record the open time from A2. 2. In a terminal, run `top -p <pid>` with your editor's pid (see the note under section 0). Keep your hands off the mouse for 10 s and read %CPU. 3. **UNCONFIRMED:** **Window → Profiler → Record** and check whether the graph stops gaining frames while idle. I could not confirm that recording does not itself cause redraws.
- Works: Idle CPU stays under about 1% of a core, and the editor is not redrawing continuously.
- Fault: CPU stays at several percent while idle, or the fan or GPU keeps working with nothing changing.
- Exact numbers: `python3 scripts/measure_budgets.py --foreground` measures this. It needs a release build with `--features rot-editor/inspection` and takes over the focused window, so run it while you are away.

### A4. Shaders — The shader text box was driven with injected keys only (2 min)
- Open: **Edit → Scene Display → Screen Color Shader**.
- Do: 1. Click into the source and change `return rgb;` to `return rgb.bgr;`. Use the mouse to place the caret, then arrows, Backspace and a paste. 2. Press Ctrl+Enter, or choose **Compile and Apply**. 3. Delete a `;`, apply again, then press Escape. 4. Press Enter and then Tab.
- Works: The colours swap after the apply. A bad edit shows an error and keeps the last look. Escape discards the pending edit. Enter adds a line, and Tab moves to the next control. **Edit → Undo** reverts the apply.
- Fault: Typed keys trigger editor shortcuts (for example W/E/R changing the gizmo), characters are lost or doubled, or Ctrl+Enter does nothing.

### A5. 2D — Constrain to 2D and the Create items were not clicked natively (2 min)
- Open: Hands-On.
- Do: 1. Choose **Object → 2D → Sprite**, then **Object → 2D → Physics Sprite**, then **Object → 2D → 2D Camera**. 2. Select **Cube** and choose **Add Component → Rigid Body**. Under **Freeze Position** / **Freeze Rotation**, press **Constrain to 2D**. 3. **Edit → Undo** back to the start.
- Works: Each menu item creates and selects its object (the Physics Sprite has a Sprite Renderer, a Box Collider and a frozen Dynamic Rigid Body). Constrain to 2D ticks Position Z and Rotation X and Y.
- Fault: A menu item does nothing or needs a second click, the wrong boxes are ticked, or Undo leaves a leftover.

### A6. Visual scripting — Typing in the editor and the Create menu item were tested in-process only (5 min)
- Open: Hands-On. Choose **Object → 3D Object → Cube** for a second cube.
- Do: 1. Choose **Assets → Create → Visual Script…**, type `Spinner` and click **Create**. 2. On the new cube, choose **Add Component → Script → Spinner.vscript**. 3. Select the file and choose **Edit Visual Script…**. Use **Add Variable** (`speed`, `90`), then **Add Event → On Update**, then **Add Action → Rotate**. Under **By**, open the **⌄** beside **Y** and choose **Variable → speed**, then **Save**. Use Tab, Enter and Escape as the guide describes. 4. **Play**, then **Stop**.
- Works: Every keystroke lands in the field you are editing. Enter confirms, and Escape cancels and then closes. **Save** saves, and in Play the cube turns at 90°/s.
- Fault: Keys leak to the Scene view or Hierarchy (for example, Delete removes an object), text is lost on Tab, or **Save** stays greyed with no reason shown.

### A7. AI workflow — Live AI approval prompts need a hands-on review (2 min)
- Open: Hands-On. Choose **Window → AI Connection…** and tick **Allow AI Apps to Connect**.
- Do: 1. Start your MCP app and ask it to "list the open Rot projects, connect to Hands-On and inspect the scene". **UNCONFIRMED:** whether `rot-mcp` is registered for your app outside the rot_engine checkout. If not, start the app from there. 2. When Rot asks, read the prompt, Tab to **Allow Once** and press Enter. 3. Optional: **Disconnect** the session, reconnect, and choose **Deny**.
- Works: The prompt appears in front and names the app. All three choices can be reached by keyboard and mouse. After **Allow Once** the app's name shows in **AI Connection**, and the viewport names the app while it works. **Deny** refuses.
- Fault: No prompt appears, the prompt is hidden or has no name, focus is stolen while you type elsewhere, or **Deny** still lets the app edit.

### A8. AI workflow — A graph made through MCP driven by a real held key in ordinary Play; the hidden test window never has focus, so only stepped input was checked (5 min)
- Open: Hands-On, with the app approved in A7.
- Do: 1. Ask the app: "Using only the Rot tools, follow 'Make a first mechanic' in docs/guide/ai.md: make Cube turn while I hold T." 2. When it finishes, click **Play**, click the **Game** image (or press Ctrl+Shift+G, **Focus Game Controls**), then hold T, release it and hold it again. 3. Click **Stop**.
- Works: Cube turns only while T is held (15° a tick, quickly) and stops as soon as you release. Nothing else in the editor reacts to T.
- Fault: The cube keeps turning after release, does not turn, or turns only after a click; or T triggers an editor action.

### A9. Extensibility — Package dialogs were not driven natively (2 min, finished in C1)
- Open: Hands-On, with the **Assets** root open in the Assets panel.
- Do: 1. Choose **Assets → Export Package…** and save `Hands-On.rotpackage` to `~/rot-hands-on` in the system dialog. 2. Finish in C1 (import into Rot Yard).
- Works: A save dialog appears with the name filled in, and the Console says "Exported N files from …".
- Fault: No dialog, a dialog behind the window, a frozen editor, or an error on Cancel.

### A10. Editor shell — Recovery of unfinished Inspector typing, and recovery from a real crash (5 min)
- Open: Hands-On (do this last in the group).
- Do: 1. Select **Cube**, type `2` in **Position Y** and press Enter. 2. Click **Position X**, type `12.5`, do not press Enter, and wait 3 s. 3. In a terminal, run `kill -9 <pid>` with your editor's pid (see the note under section 0); do not use `pkill`, which would also stop agents' test editors. 4. Start Rot Engine again.
- Works: **Recover Unfinished Work** opens. It lists **Committed Scene Changes** and **Typing in Progress (Not Applied)** with `12.5`, **Value before typing:** and a validity line. **Recover as New Scene** opens `scene Recovered.scene.json` with Y = 2, and the original is untouched. **Accept Recovery** removes the copy.
- Fault: There is no recovery window, the typing is missing, 12.5 is applied automatically, or `scene.json` itself was changed.

## B. New project "Walk" (File → New Project, Basic 3D)

### B1. Physics — Physical keyboard walkthrough of the Walk Controller in focused Play and the relocated build (5 min, finished in H1)
- Open: **Projects → New Project…**, then **Basic 3D**, named `Walk`, in `~/rot-hands-on`.
- Do: 1. Follow docs/guide/walk-controller.md "Set up the walker" steps 1–4: **Assets → Create → Walk Controller…**, a Script on Cube, a **Character Controller**, a Ground **Collider** with **Fit to Mesh**, and in **Edit → Project Settings… → Input Actions** two **Axis** actions `move_x` (A/D) and `move_z` (W/S) in **Negative keys (−1)** / **Positive keys (+1)**. Then **Third Person Follow** on Gameplay Camera. Optionally add the **Wall** cube from the route table. 2. **Play**, click **Game**, hold W, release, then try W+D. 3. **File → Save**, then **File → Build…** to `~/rot-hands-on/builds/walk`.
- Works: The cube walks only while a key is held, stops at once on release, does not drift, does not move faster diagonally, and stops at the wall.
- Fault: Movement sticks after release, keys are ignored until clicked again, the cube jitters or falls through Ground, or the camera snaps.

### B2. Build and platforms — Open Build Folder against a native file manager (1 min)
- Open: The build card from B1, in the bottom-right corner.
- Do: 1. Wait for **Build finished in N s**. 2. Click **Open Build Folder**.
- Works: The desktop file manager opens on `~/rot-hands-on/builds/walk`, showing `application`.
- Fault: Nothing opens, the wrong folder opens, the editor stalls, or the Console reports an error.

## C. Rot Yard copy (`~/rot-hands-on/rot-yard`, open `lift.scene.json`)

### C1. Extensibility — Package dialogs were not driven natively (part 2 of A9)
- Do: 1. Choose **Assets → Import Package…** and pick `~/rot-hands-on/Hands-On.rotpackage`. 2. Do it again with the same file.
- Works: A `Hands-On` folder appears in **Assets** with Spinner and the AI's Turn script, and the Console says "Imported N files into …". The second import is refused with a reason.
- Fault: The dialog misbehaves as in A9, the references are broken, or the second import silently duplicates.

### C2. Extensibility — No native key press was sent to an editor-script shortcut (2 min)
- Do: 1. Select **Sliding Gate** and press **Ctrl+Alt+S**. 2. Press Enter in the **Scatter Copies…** dialog, then Ctrl+Z. 3. Click into a text field (for example the Hierarchy search) and press Ctrl+Alt+S. Then **Play** and press it again. 4. Open **Help → Keyboard Shortcuts** and find **Editor Scripts**.
- Works: The keys open the dialog, Enter places a ring of copies, and one Ctrl+Z removes them all. In a text field nothing happens. In Play nothing happens and the Console says why. The shortcuts page lists Scatter Copies with Ctrl+Alt+S.
- Fault: The keys do nothing, run without the dialog, fire while typing or in Play, or the desktop takes Ctrl+Alt+S (note which).

### C3. Extensibility — Script Panels: keyboard reach, scale 1.5 and the palette entry not checked natively; tooltips in egui tests only (2 min)
- Do: 1. Press Ctrl+K (**Command Palette…**), type `Script Panels` and press Enter. 2. In the pane choose **Scene Report**, Tab to **Refresh** and press Enter, then click a report row and **Select Them**. 3. In **Edit → Preferences… → General**, set **UI Scale** to 1.5 and look at the pane, then set it back. 4. **Play** and hover a button.
- Works: The palette opens the pane, and every control can be reached by Tab. Rows select their objects. At 1.5 nothing is clipped or overlapping. In Play the buttons are disabled with a tooltip giving the reason.
- Fault: The palette has no entry, Tab skips the buttons, text is clipped at 1.5, or there is no tooltip.

## D. Harbor Bell copy (`~/rot-hands-on/harbor-bell`, open `harbor-bell.scene.json`)

### D1. Audio — Nobody has listened to bus effects; tests measure rendered audio only, and no build with one was captured (5 min, finished in H2)
- Do: 1. Stopped, open **Edit → Project Settings… → Audio**. On **SFX** (the cue's bus), set **Reverb** to 0.6, press **Play** and listen, then **Stop**. 2. Repeat with Reverb 0 and **Echo** 0.6, then with **Low Pass** ticked, then with **High Pass** ticked. 3. Leave Echo at 0.6, **File → Save**, then **File → Build…** to `~/rot-hands-on/builds/harbor-bell`.
- Works: Reverb rings on, Echo repeats about ⅓ s later and gets quieter, Low Pass muffles, and High Pass thins. There are no clicks or crackle.
- Fault: No audible change, distortion, a loud pop at Play or Stop, or the sound continuing after Stop.

### D2. Lighting and shadows — Have creators judge the two Harbor Bell looks against the intended moods and choose what to carry into their own scene (5 min)
- Do: 1. Follow docs/guide/harbor-bell-lighting.md "In the editor": **Edit → Scene Display → Sky & IBL**, choose the **Procedural Sky** preset **Studio**, then **Done**. Then **Evening Sun** color `223, 236, 255`, **Intensity** 0.65, Rotation X/Y −50/−40. 2. Look at **Game**. 3. Repeat with **Sunset**, `255, 215, 166`, 3.2, and −20/35.
- Works (your judgement): Cool reads as an overcast coast and warm reads as a low sun, with readable pedestal faces and bell highlight. Note which one you would carry into your own scene.
- Fault: Either look is blown out or murky, the two barely differ, or they do not match their named mood.

## E. 2D platformer copy (`~/rot-hands-on/platformer-2d`, open `platformer.scene.json`)

### E1. 2D — Tilemap strokes were exercised by tests only (2 min)
- Do: 1. Select **Level**. Under **Tile Palette**, click a tile to arm **Paint Tiles**. 2. Drag across empty cells in Scene, quickly and then slowly, then press Ctrl+Z. 3. Start a drag and press Escape before releasing. Press Escape again. 4. Use **Erase Tiles** with a drag.
- Works: An outline follows the cell under the pointer, and the cells fill with no gaps. One Ctrl+Z removes a whole stroke. Escape drops a drag in progress, and a second Escape puts the brush away.
- Fault: Gaps on fast drags, painting offset from the pointer, painting after release, or Undo going cell by cell.

## F. Terrain copy (`~/rot-hands-on/terrain`, open `hills.scene.json`)

### F1. Terrain, foliage, water — The per-layer Tiling field was drawn but never typed into or dragged (1 min)
- Do: 1. Select **Ground** and open its material with **Edit Material** in the **Mesh Renderer**. 2. Under **Terrain Layers**, type `1` in the rock layer's **Tiling** (now 0.25) and press Enter. 3. Drag the same field left and right, then press Ctrl+Z.
- Works: The rock repeat changes in Scene as you type and drag, and Undo restores 0.25.
- Fault: The field ignores typing, jumps while dragging, shows no visible change, or Undo misses it.

### F2. Terrain, foliage, water — Shift-click and the menu-bar Terrain from Selected Image in a focused window (2 min)
- Do: 1. With **Ground** selected, choose **Tools → Sculpt Terrain** in the Scene view. With **Raise**, click once, then hold Shift and click. 2. In **Assets**, select `Hills.png` and choose **Assets → Create → Terrain from Selected Image** from the menu bar.
- Works: A click raises the ground and Shift+click lowers it. A new `.terrain` appears beside the image. **UNCONFIRMED:** its file name, since `Hills.terrain` already exists.
- Fault: Shift is ignored, the menu item is greyed out with the image selected, or nothing appears.

### F3. Terrain, foliage, water — Sculpt and paint drags were injected events only (2 min)
- Do: 1. In **Sculpt Terrain**, drag with **Raise**, then with **Smooth**. 2. Choose **Paint** and a **Layer** (Dirt), then drag a path. 3. Press Escape mid-drag. Then use **Edit → Undo** and **Edit → Redo**.
- Works: The ground follows the ring while you drag. Each release is one **Sculpt Terrain** or **Paint Terrain** Undo step. Escape while holding drops the stroke.
- Fault: Lag or stutter while dragging, strokes split into many Undo steps, or the ring lagging the pointer. Known: the Paint bar overlaps the Inspector at 1280 px.

## G. Game UI samples (four small projects, then chase camera, vehicle and network)

### G1. Game UI — The scroll wheel was tested with injected events only (1 min)
- Open: `~/rot-hands-on/ui-scroll`, `save-list.scene.json`. Click **Play**, then the **Game** image.
- Do: 1. Hover the save list and roll the wheel both ways, past both ends.
- Works: The list scrolls, stops at the first and last saves, and the hint shows "N% down the list".
- Fault: The wheel does nothing, zooms, scrolls the whole editor, or goes past the ends.

### G2. Game UI — A list drag and thumb hover have never been seen on screen: the editor routes Game UI pointer input only to a focused window (2 min)
- Open: Same Play session as G1.
- Do: 1. Press on a save and drag up. 2. Hover the scroll bar thumb, hold it, and drag it. Press the track above and below it. 3. Click **Top**. 4. **Stop**, then **File → Build…** to `builds/ui-scroll`.
- Works: The list follows the drag and the pressed save does not click. The thumb lightens on hover and again while held. The track pages, and Top returns to the first save.
- Fault: The drag clicks the save, the thumb does not change or does not follow, or the list jumps.

### G3. Game UI — Slider drag and keys, Input Field typing and Toggle clicks in the Game view and a built game (focused window) (5 min, finished in H3)
- Open: Each in turn: `ui-slider/slider.scene.json`, `ui-toggle/options.scene.json` and `ui-input/name-entry.scene.json`. **Play** each and click **Game**.
- Do: 1. Slider: drag it, then focus it and use the arrows (it sets Music volume). 2. Toggle: click it, then Enter or Space (it mutes all sound). 3. Input Field: click, type a name, Backspace, Enter. 4. **File → Build…** each one to `builds/<name>`.
- Works: Each control responds on the first click. Typed text appears with no editor shortcuts firing, and Enter shows the greeting.
- Fault: Keys reach the editor (gizmo or Delete), the first click is swallowed, or the slider jumps or stalls.

### G4. Cameras — Whether the closer (3) and wider (6) follow-camera framings are good starting points; the values are untried suggestions for a creator to judge (2 min)
- Open: `~/rot-hands-on/chase-camera`, `cart-course.scene.json`. Select **Chase Camera**.
- Do: 1. Open **Examples** beside **Arm Distance** and choose **Closer framing**. Look at **Game**, then **Play** past the wall. 2. Do the same with **Wider framing**. 3. Ctrl+Z back to 4.5.
- Works (judgement): Each sets only Arm Distance, and Undo reverts it. Note whether 3 and 6 are useful starts compared with 4.5.
- Fault: The list changes other fields, Escape changes the value, or one framing is clearly unusable (clipping, or a lost cart).

### G5. Cameras — Follow camera look was never turned with a real mouse or gamepad, and cursor lock in a native window is unchecked (5 min, finished in H4)
- Open: Cart Course, as in G4.
- Do: 1. **Play**, click **Game**, and move the mouse in circles. Optionally use the right stick. 2. Look up and down to the limits. Let go for 2 s. 3. Press Esc. 4. **Stop**, then **File → Build…** to `builds/chase-camera`.
- Works: The view orbits the cart smoothly and pitch stops at the limits. It swings back behind the cart after 2 s. The cursor is hidden and held in Game until Esc releases it.
- Fault: Jerky or inverted look, the cursor escaping or staying locked after Esc, or look working only with stepped input.

### G6. Physics — How the buggy sample feels with real keys or a gamepad; it was driven by a script and by tests (2 min)
- Open: `~/rot-hands-on/vehicle`, `buggy-course.scene.json`.
- Do: 1. **Play**, click **Game**, and drive with W/S, A/D and Space (or the triggers, left stick and South). 2. Cross the bumps and climb the ramp to the finish.
- Works (feel): Steering and throttle respond at once and stop on release. The buggy takes the bumps without flipping, climbs the ramp, and the green banner rises at the finish.
- Fault: Keys stick, the response is delayed, it flips on small bumps, it cannot climb, or it has no reverse.

### G7. Networking — Editor Play with a live peer; Controlled By seen on screen (5 min)
- Open: `~/rot-hands-on/net-session`, `session.scene.json`. **File → Build…** to `builds/net-session`.
- Note: this sample can announce a hosted game to your local network so others find it. Agents were told never to run this sample for that reason; it is your network and your call.
- Do: 1. In a terminal, run `~/rot-hands-on/builds/net-session/application`. 2. In the editor, **Play**, click **Game** and press H to host. In the built window, press J. 3. Move with WASD in each, and press B. 4. In the editor, select each **Capsule** and read **Net Sync → Controlled By** in **Play Values**. Then close the built game.
- Works: Both windows show both capsules and the balls. Controlled By reads **This game** for the host's capsule and **Peer** 2 for the joiner's (the orange one), and it returns to the host when the built game closes. **Stats** in Game shows a Network row.
- Fault: The join fails, a capsule does not follow, Controlled By is missing or wrong, or the editor stutters.

## H. Built games (terminal, no editor needed)

Run each folder's `application`. If input is ignored, click the window.
**UNCONFIRMED:** whether a normal (non-development) build shows a **Control runtime** button.

### H1. Physics — Physical keyboard walkthrough of the Walk Controller … relocated build (part 2 of B1)
- Do: `mv ~/rot-hands-on/builds/walk ~/rot-hands-on/walk-moved && ~/rot-hands-on/walk-moved/application`. Then hold W, release, and try W+D.
- Works: The same as in the editor: it walks while held, stops on release, and stops at the wall. Fault: no input, sticky keys, or the build fails to start after the move.

### H2. Audio — … no build with one was captured (part 2 of D1)
- Do: Run `builds/harbor-bell/application`. Works: the cue plays with the echo. Fault: no echo, or no sound.

### H3. Game UI — Slider … Toggle clicks in … a built game (part 2 of G3; also run `builds/ui-scroll` for G2)
- Do: Run each UI build and repeat the G2 and G3 steps. Works/Fault: as in G2 and G3.

### H4. Cameras — … cursor lock in a native window is unchecked (part 2 of G5)
- Do: Run `builds/chase-camera/application`, move the mouse, press Esc, then click back in.
- Works: The cursor is locked and hidden while playing, Esc frees it, and a click resumes. Fault: the cursor leaves the window while locked, or stays trapped after Esc.

---

## Rows the owner cannot fully finish alone on this laptop

None is strictly impossible here, with these limits:

- **D2 (Harbor Bell looks)** asks for *creators* (plural) to judge. Your judgement
  is one creator's. A wider read needs other people.
- **G4 (framings 3 and 6)** is likewise a creator-taste call. One person's view
  is a first data point.
- **G7 (Networking)** can be done with the editor and a build on one machine.
  Joining from another computer (Address `0.0.0.0`, **F** to find over the LAN)
  needs a second machine, but the row does not ask for it.
- **G5, G6** gamepad halves need a physical controller; without one, only the
  keyboard and mouse halves are covered.
- **A7, A8** need an MCP-capable AI app installed and registered with `rot-mcp`.
- **D1** needs working audio output.

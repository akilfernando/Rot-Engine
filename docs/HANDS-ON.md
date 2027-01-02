# Hands-on checklist

This covers all 195 open rows of size `user` in
[follow-ups.csv](follow-ups.csv) on 2027-01-02. They are of three kinds:

- **Hands-on checks** (177 rows): something you do at the keyboard, mouse,
  controller or speakers and see a result. They are in sections A to U,
  grouped so each project is opened once. About 768 minutes of checks plus
  10 of setup; D2 and G4 are matters of taste and can wait.
- **Another machine or other people** (5 rows): checks this laptop cannot
  give alone. They are listed in
  [Rows the owner cannot fully finish alone](#rows-the-owner-cannot-fully-finish-alone-on-this-laptop).
- **Decisions and supplies** (13 rows): a question only you can answer, or
  something only you can provide. They have no steps; they are in the last
  section, [Decisions and things only you can supply](#decisions-and-things-only-you-can-supply).

Agents wrote the steps (sections A to H on 2026-12-04, B3, E2, G8 and
I to Q on 2026-12-05, the "Also covers" notes as packages P5B-149 to
P5B-153 landed, and D3, K2 and the P5B-151 and P5B-154 notes in D2 and G7
on 2026-12-08, I3, I4 and D4 on 2026-12-09, P2, R1, S1 and N2 on 2026-12-10, E3, J2, J3, N3, N4, Q2, T1 and U1 on 2026-12-14, and C4, E4, G9, K3, K4, L2, N5, R2, V1 and the P5B-208 note in B3 on 2026-12-15, and C5, C6, D5, E5, F4, F5, G10, G11, G12, K5, M2, P3, S2, S3, U2, W1, X1, Y1, Z1, AA1, AB1, AC1, AD1, AE1, AF1, AE2, A11, AG1, AH1, AJ1, AK1, AL1, AM1, AN1, AO1, AP1, AQ1, AR1, AS1, AT1, AU1, AV1, AV2, AW1, AX1, AY1, AZ1, BA1, BB1, BC1, BC2, BD1, BE1, BF1, BG1, BH1, BI1, BJ1, BK1, BL1, BM1, BN1, BO1, C7, C8, C9, D6, D7, E6, E7, G13, G14, G15, G16, G17, H5, I5, K6, M3, O2, O3, O4, P4, P5, T2, U3, W2, Y2, Z2 and the P5B-224 note in G6 on 2026-12-16, and BP1 and BP2 on 2026-12-31, and B4 and B5 on 2027-01-01, and AT2, Z3 and G20 on 2027-01-02) from the guide, the editor's strings, the samples and the
code. Nobody has walked them, and six steps are marked
**UNCONFIRMED**. The CSV rows are the record: tell an agent what you saw
or decided and it marks the row done or files the fault.

Each item says **Open**, **Do**, **Works** and **Fault**. A **Do** line
says first when the step makes a controller vibrate, plays sound, opens
a browser or starts another program.

## 0. Before you start (setup, about 5 minutes, not timed below)

- **Refresh the install first.** The installed `~/.local/bin/rot-editor` dates from
  Dec 3 03:55. It predates Vehicles, Player Look, drag scrolling, the camera
  framings, the Walk Controller and the recovery changes that several items need,
  and everything B3, E2, G8 and sections I to N check (checked 2026-12-05: still Dec 3 03:55).
  From the main checkout, at current main: `python3 scripts/install_local.py`.
- Copy the samples so the originals stay clean:
  `mkdir -p ~/rot-hands-on/builds && cd ~/Projects/rot_engine && cp -r examples/rot-yard examples/content/{harbor-bell,platformer-2d,terrain,ui-scroll,ui-slider,ui-toggle,ui-input,chase-camera,vehicle,net-session,input-modes,graded-look,timeline,particle-collision,material-shader,belt-crossing} ~/rot-hands-on/`
- To open a copy, use **Projects → Open Project… → Browse…** and pick the
  `.scene.json` named in the group (Browse… opens a scene file, per the code).
- Have headphones or speakers ready (D1, D3, D4, D5, K1). Plug in a gamepad if you have one
  (G5, G6, I1). I2 needs a controller that can rumble.
- For A7/A8, M1 and N1 you need an MCP app (for example Claude Code) with `rot-mcp`
  registered. G8 needs Claude Code or Codex installed and signed in.
- **Your editor's pid** (A3, A10): agents may have test editors open on workspace 2,
  so do not match by name. Run `sleep 3; hyprctl activewindow -j | grep '"pid"'`
  and click your editor within the three seconds.

Projects are ordered so that you open each one once. Within each group, the
one-minute checks come first unless one check depends on another. Groups A
to G make their builds inside the group, and section H runs them from a
terminal. Groups I to N, added later, run their own builds.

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
- Also covers (P5B-149): "Nobody has judged soft shadows or a Shadows Only blocker by eye…". While here (2 min, needs an editor from main after P5B-149): 1. Select the cube and set **Cast Shadows** to **Off**, then **Shadows Only**. 2. Select the sun and set **Softness** to 1. 3. Choose **Edit → Scene Display**, clear **Automatic** beside **Shadow Distance** and type 5. Works: the shadow goes, then the cube goes and its shadow stays; the edge softens without swimming as you orbit; distant shadows fade out. Fault: any of those does not happen, or typing in the field resets it.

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
- Also covers (P5B-144): "Variable and event name fields in the Visual Script editor could not be typed into by the driver". While here, rename a variable by typing and add **On Button Pressed**; the name must stick after **Save**.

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

### A11. Scripting — Nobody has added or removed a component in a running game by hand, in the editor or in a built game (4 min)
- Open: the "Hands-On" project. Needs an editor installed from main after P5B-268.
- Do: 1. In the **Assets** pane create a Lua script, put this in it and attach it to the cube:
  `local light, t = nil, 0 return { on_update = function(_, _, dt, host) t = t + dt if t < 1 then return end t = 0 if light then light:remove() light = nil else light = host.self:add_component("Light", { intensity = 5 }) end end }`
  2. Select the cube, press **Play** and watch the Inspector and the Game view for ten seconds. Press **Stop**. 3. Change `"Light"` to `"Camera"` in the script and play once more. Remove the script afterwards.
- Works: A light goes on and off once a second. The Inspector shows **Point Light · Runtime**, greyed out, only while it is on. After Stop it is gone and the scene is not marked changed. With Camera the Console says that kind cannot be added.
- Fault: A light that stays, anything else in the scene jumping when it changes, a component left on the cube after Stop, or a Camera that is added.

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

### B3. Documentation — Open Help and Help → Documentation were never clicked in a real window (4 min)
- Open: Walk, after B1. Needs an editor installed from main after P5B-208.
- Do: **Step 4 opens your web browser.** 1. Choose **Help → Documentation**. Type `rigid body` in the search field and click the first result. Click a link in the page, then press Escape twice. 2. Select **Cube**. On its **Character Controller** header, open the **Component Options** button (three dots) and choose **Open Help**. Repeat on the **Script** header, then close the window. 3. Hover the move tool on the toolbar, **Fit** on the Scene view's bar and a field label in the Inspector, for a second each. 4. Choose **Help → Documentation** again, then **Open on GitHub**.
- Works: The Documentation window opens inside the editor, with no browser. The search lists results with snippets; the first is the Rigid Body reference, and clicking it shows that heading. The first Escape clears the search and the second closes the window. **Open Help** shows the component reference at the Character Controller heading, then at the Script heading. Each hover shows a short line that says what the control does, not only its name. **Open on GitHub** opens the same page in the browser.
- Fault: A browser opens before step 4, the window keeps growing or will not close, a result or **Open Help** lands on the wrong heading, a tip is missing or only repeats the label, or the editor stalls. In step 4 a 404 can mean you are signed out of GitHub; sign in and try once more.
- Also covers (P5B-208): "The Documentation window and the new tips were checked with injected events and screenshots at 1280x800, not by a person…". Steps 1, 3 and 4 are that check.

### B4. Documentation — The tutorial has not been followed with a real screen reader (17 min)
- Open: **Projects → New Project…**, then **Basic 3D**, named `Lesson`, in `~/rot-hands-on`, with **Start the Tutorial** on. Needs an editor installed from main after P5B-315, and a screen reader such as Orca running before the editor starts.
- Do: 1. Listen to the first step in the **Tutorials** panel. 2. With the keyboard alone, press **Show Me**, then Enter, and go on like this to the step **Let the cube move**. 3. Press **Back**, then **Next**. 4. Press **Leave**, then **Resume**. 5. In **Edit → Preferences… → General**, set **UI Scale** to 1.5 and close the window. Follow three more steps, press **Back** and **Skip**, and set the scale back.
- Works: Each new step is read once: its number, its name and what to do. Focus stays where you were when a step appears. **Show Me** moves it to the control the step means, and that control's name is read. **Back** also says that the step is done. At 1.5 the outline is still around the control the step means, all of it in view and on no neighbour, and the panel's text and buttons are not cut off.
- Fault: A step is silent, is read twice or cuts off what you are doing, a button has no name, or focus jumps when a step appears. At 1.5 the outline is beside its control, too large or missing, or the panel is cut off.
- Also covers (P5B-315): "Nobody has looked at the tutorial's outline and panel at UI scale 1.5". Step 5 is that check.

### B5. Documentation — Nobody new to Rot has followed the walk tutorial (15 min)
- Open: a new Basic 3D project made as in B4, named `First Walk`, with someone who has not used Rot before at the computer and no screen reader. Needs an editor installed from main after P5B-315.
- Do: 1. Ask them to follow **Make a Cube Walk** to the end. 2. Watch without helping, and note each step where they stop, search or choose something else.
- Works: They reach **Finished** without help, the cube walks with W, A, S and D, and the outline is on the control they look for.
- Fault: They need your help, do a step in another place than the text means, or the tutorial goes on or waits when they do not expect it.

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

### C4. Extensibility — A script handle has not been dragged by a person (2 min)
- Open: Rot Yard copy, as above. Needs an editor installed from main after P5B-213.
- Do: 1. Select **Sliding Gate**. If no line and small square show beside the gate, turn on **View Presets → Script Gizmos** in the Scene view. 2. Drag the small square along its line and release. 3. Press Ctrl+Z. 4. Start another drag and press Escape before releasing. 5. Click the square without dragging.
- Works: A label follows the drag with the value. On release **open_x** in the gate's Script changes and Gate Beacon moves; one Ctrl+Z puts both back. Escape leaves everything as it was. A click changes nothing and keeps the selection. The square is easy to grab.
- Fault: The square is hard to hit, the drag moves the gate instead, the value changes before release, Undo takes more than one step, or Escape leaves a change.

### C5. Profiling and debugging — Nobody has yet taken two memory snapshots and compared them by hand in the editor or opened one saved by a built game (4 min)
- Open: Rot Yard copy, `riverside.scene.json`. Needs an editor installed from main after P5B-239.
- Do: 1. Choose **Window → Profiler**, then **Memory**, then **Take Snapshot**. 2. Press **Play**, wait a few seconds, and choose **Take Snapshot** again. 3. Turn on **Compare** and pick **Snapshot 1** in **Against**. 4. Type `roof` in **Filter Rows**, then clear it. 5. Click a row whose Kind is Mesh. 6. Press Stop.
- Works: Each snapshot lists textures, meshes, render targets, sounds and the Lua heap by size, with totals by kind and when it was taken. The comparison puts the largest growth first and marks new rows **New**; the Lua heap and the Game view's targets are new after Play starts. The filter narrows the table. Clicking a mesh row selects its model in **Assets**.
- Fault: A snapshot is empty or takes more than a moment, totals do not match the rows, the comparison is unsorted, the filter does nothing, or the click selects nothing. Say also whether the list tells you what you would want to know: most of the total sits in one **Other** row, and a built game's saved snapshot is opened with **Open Snapshot…**.

### C6. Profiling and debugging — Nobody has attached the editor's Profiler to a visible running Development Build by hand (5 min)
- Open: Rot Yard copy, `riverside.scene.json`. Needs an editor installed from main after P5B-240.
- Do: 1. Make a Development Build of the project and start it. 2. In the game, click **Profiler** beside **Stats**. 3. In the editor choose **Window → Profiler**, then **Attach to Running Game**, and pick the row naming the game and its process. 4. Watch for a few seconds, then move about in the game. 5. Choose **Save Capture**, then **Detach**. 6. Attach again, then close the game.
- Works: The game is listed once. Frames, GPU passes, systems and Lua rows arrive as the game runs and follow what you do in it; the tab names the game and offers **Detach**. The game does not slow or stutter while attached. After the game closes the tab keeps its frames and says the game ended.
- Fault: The game is not listed or is listed after it has closed, no frames arrive, the tab reports dropped frames straight after attaching, the game stutters while attached, or closing the game clears the tab. Say also whether you could find the saved capture: it is written to the game's logs folder with no dialog.

### C7. Scene view — Nobody has saved and gone back to a Scene view, or measured a distance, by hand; only tests and injected events have (4 min)
- Open: the copy. Needs an editor installed from main after P5B-259.
- Do: 1. Orbit and zoom the Scene view somewhere distinctive, open `gallery.scene.json` from the Assets pane, then come back to `lift.scene.json`. 2. Choose **View Presets → Saved Views → Save View…**, name it and press Enter. Move the view away, then press **Shift+F1**. 3. Save a second view, then use **Rename View** and **Remove View** on the first. Quit the editor, open the project again and look at the Saved Views list. 4. In the Scene view's **Tools** menu choose **Measure**. Click two points on the floor or a crate and read the label. Press **Shift+V** and click near two corners. Press **7** for the top view and click two points on empty ground. Press **Escape**.
- Works: Coming back to a scene, and after a restart, the view is where you left it. A saved view returns the camera to the same place and direction. The saved views survive a restart, and the scene is never marked changed. Measure shows a line, the distance and the X, Y and Z offsets; the numbers match the grid and the objects' sizes; with vertex snap the points sit on corners. Nothing is selected, moved or added by measuring.
- Fault: A view that comes back somewhere else or resets, a saved view lost, the scene marked changed, a measured point floating off the surface, a distance that does not match the grid, a click in Measure that selects or drags an object, or orbit and pan not working while measuring.

### C8. Hierarchy — Nobody has sorted a real scene's Hierarchy by name by hand; tests and ui_drive.py used injected events (3 min)
- Open: the copy, `riverside.scene.json`. Needs an editor installed from main after P5B-260.
- Do: 1. In the Hierarchy, open the menu to the right of **Create** that reads **Scene Order** and choose **Name**. Scroll the list. 2. Drag one cottage between two others, then onto another. Right-click an object and look at **Move Up** and **Move Down**. 3. Click one object and Shift-click another further down. Type in **Search Hierarchy**. 4. Choose **Scene Order** again. Close the editor without saving.
- Works: By name the cottages run 001, 002, 003 and so on with each one's parts in A to Z order, and scrolling stays smooth. A drop between rows makes the object a child of the row instead of moving it, with a tip that says why; Move Up and Move Down are greyed with the same reason. Shift-click selects the rows between as shown. Back in Scene Order the list is as it was, and the scene was never marked changed by sorting.
- Fault: Names out of order (10 before 2), a list that stutters, a drop that reorders the scene while sorted, a range that selects rows you cannot see between the two, or the scene marked changed by choosing an order.

### C9. Inspector — Nobody has searched the Inspector by hand; tests and ui_drive.py used injected events and set text (3 min)
- Open: the copy, `lift.scene.json`. Needs an editor installed from main after P5B-260.
- Do: 1. Select an object with several components. Click **Search Inspector** at the top right of the Inspector and type `mass`, then `shadow`, then the name of a component. 2. Type a word nothing matches. 3. With text in the field, select another object. Press **Escape** in the field. 4. Start typing a number into a field, leave it half typed, press **Ctrl+I** and type a letter.
- Works: Only rows whose label contains the text show, under their component's card; a component's name shows its whole card; a collapsed card with a match opens and closes again when the search is cleared. Nothing matching says so. The text stays when you select another object, and Escape brings every row back. The half-typed number is still there after the search.
- Fault: A matching row missing, a row that does not match left in (buttons and a few controls that are not rows do stay; that is a known gap), a card that stays open or closed wrongly after clearing, a lost half-typed value, or Ctrl+I doing something else.

## D. Harbor Bell copy (`~/rot-hands-on/harbor-bell`, open `harbor-bell.scene.json`)

### D1. Audio — Nobody has listened to bus effects; tests measure rendered audio only, and no build with one was captured (5 min, finished in H2)
- Do: 1. Stopped, open **Edit → Project Settings… → Audio**. On **SFX** (the cue's bus), set **Reverb** to 0.6, press **Play** and listen, then **Stop**. 2. Repeat with Reverb 0 and **Echo** 0.6, then with **Low Pass** ticked, then with **High Pass** ticked. 3. Leave Echo at 0.6, **File → Save**, then **File → Build…** to `~/rot-hands-on/builds/harbor-bell`.
- Works: Reverb rings on, Echo repeats about ⅓ s later and gets quieter, Low Pass muffles, and High Pass thins. There are no clicks or crackle.
- Fault: No audible change, distortion, a loud pop at Play or Stop, or the sound continuing after Stop.
- Also covers (P5B-151): "Nobody has listened to clip variations, a fade, a crossfade or an Audio Reverb Zone". While here (3 min, **plays sound**, needs an editor from main after P5B-151): press **Play** and listen as the Walker moves along the pier and into the Boathouse. Works: footsteps differ in pitch and loudness and no clip plays twice running; the music changes smoothly to the Boathouse track and back with no dip or click; steps ring inside the Boathouse and dry out as it leaves. Fault: identical steps, a gap or jump in the music, or no change in reverb.

### D2. Lighting and shadows — Have creators judge the two Harbor Bell looks against the intended moods and choose what to carry into their own scene (5 min)
- Do: 1. Follow docs/guide/harbor-bell-lighting.md "In the editor": **Edit → Scene Display → Sky & IBL**, choose the **Procedural Sky** preset **Studio**, then **Done**. Then **Evening Sun** color `223, 236, 255`, **Intensity** 0.65, Rotation X/Y −50/−40. 2. Look at **Game**. 3. Repeat with **Sunset**, `255, 215, 166`, 3.2, and −20/35.
- Works (your judgement): Cool reads as an overcast coast and warm reads as a low sun, with readable pedestal faces and bell highlight. Note which one you would carry into your own scene.
- Fault: Either look is blown out or murky, the two barely differ, or they do not match their named mood.
- Also covers (P5B-151): "Harbor Bell gained a Walker, a Boathouse and two music loops for P5B-151; the lighting guide's two looks were not judged again with them in the scene". While here (2 min): for each look, also orbit the Scene view to the **Walker** and the **Boathouse**. Works (your judgement): the new objects read clearly in both looks and the mood still holds. Fault: the Boathouse is lost in shadow, the Walker is blown out, or the new objects change your choice of look (note how).

### D3. Game view and Play — Mute Audio heard through a live audio device during Play (2 min)
- Open: Harbor Bell, after D1. Needs an editor installed from main after P5B-158.
- Do: **This plays sound.** 1. Press **Play** and listen for 3 s. 2. Turn on **Mute Audio** on the **Game** view's bar, listen for 5 s, then turn it off. 3. Choose **Edit → Mute Game Audio**, **Stop**, then **Play** again. 4. **Stop**. Select **Harbor Cue** and choose **Preview** on its **Audio Source**. 5. Choose **Edit → Mute Game Audio** again to turn muting off.
- Works: Sound stops at once when muted and comes back at the point the game has reached, since sounds keep playing silently. Muting is still on for the second Play. **Preview** is audible while muted. No click or pop at either switch.
- Fault: Sound keeps playing while muted, it restarts from the beginning when unmuted, there is a click or pop, the second Play is loud, or **Preview** is silent.

### D4. Audio — Nobody has listened to the Audio Mixer's Mute and Solo or watched its meters move on a real device; tests render offline and inject peaks (3 min)
- Open: Harbor Bell, after D3. Needs an editor installed from main after P5B-179.
- Do: **This plays sound.** 1. Choose **Window → Audio Mixer**. 2. Press **Play** and watch the meters for 5 s. 3. Choose **Solo** on **Music**, listen for 5 s, then turn it off. 4. Choose **Mute** on **SFX**, listen for 5 s, then turn it off. 5. Choose **Mute** on **Master**, look at **Mute Audio** on the **Game** view's bar, then turn it off. 6. Try to drag a fader, then **Stop**.
- Works: Each meter moves with its bus and rests when the bus is quiet. With **Music** soloed you hear only the pier music; the bell and footsteps come back when Solo is off. With **SFX** muted the bell and footsteps are silent and the music plays on. Master's **Mute** turns on **Mute Audio**. The faders do not move during Play. There is no click or pop at any switch.
- Fault: A meter that stays still or stays full, a muted bus that is still heard, other buses heard during a Solo, a click or pop, or a fader that changes the sound during Play.

### D5. Audio — Nobody has listened to the bus EQ, compressor or reverb and echo tuning, or to Harbor Bell with them; tests measure rendered audio only (4 min)
- Open: Harbor Bell, after D4. Needs an editor installed from main after P5B-223.
- Do: **This plays sound.** 1. Stopped, open **Edit → Project Settings… → Audio**. 2. Press **Play** and listen for 15 s with **Window → Audio Mixer** open. **Stop**. 3. Under **Master**, untick **Compressor**; under **Music**, untick **EQ**. **Play** and listen for 15 s again. **Stop**. 4. Under **SFX**, set **Reverb** to 0.40, then **Size** to 0.90. **Play** and listen to the bell. **Stop**. 5. Set **Echo** to 0.30 and **Time** to 500 ms. **Play** and listen to the bell. **Stop**. Press Ctrl+Z until the settings are back.
- Works: With the compressor on, the bell does not jump out over the music and Master's strip shows a reduction bar when it rings. Without the EQ the music sounds fuller in the bass and duller on top. A larger **Size** makes the bell ring on for longer. The echo repeats about twice a second. Nothing clicks, pops or distorts.
- Fault: No audible change from a setting, a harsh or pumping sound, a click when Play starts or a setting changes, or the reduction bar staying empty while the bell rings.

### D6. Audio — Nobody has listened to a ducked bus or a snapshot change, or looked at a snapshot's effects in the Audio Mixer (9 min)
- Open: the copy. Needs an editor installed from main after P5B-308, and sound on.
- Do: **This plays sound.** 1. Press **Play** and listen as the bell rings over the music. 2. Click in the Game view and press B to ring the bell again. 3. Press M, wait two seconds, and press M again. Press **Stop**. 4. Choose **Window → Audio Mixer**. In the **Snapshots** list choose **Apply** on each snapshot and watch the faders. 5. On the **Music** strip find **Duck**, raise how far it drops, and play again. 6. In Play press N, wait two seconds, and press N again; watch the strips meanwhile. 7. Stop, choose **Muffled** in the **Snapshots** list and look at its **Effects** and the **FX** marks.
- Works: The music dips under the bell without a click or a pump and comes back smoothly afterwards. M moves the whole mix between the two snapshots over about a second and a half. In Play the Music strip shows how far it is being held down. A larger drop is clearly quieter. N moves everything to a dull, distant sound over a second and back without a click, and the filter values on the strips move with it.
- Fault: A click or a jump at the start or end of the dip, music that pumps with each bell stroke, a dip that comes back too soon or too late to sound natural, a snapshot change that jumps instead of fading, a bus that swells halfway through N, or Duck fields you cannot make sense of from their labels and tips.

### D7. Audio — Nobody has listened to Harbor Bell's passing Motorboat or the Radio behind the Sea Wall; only offline renders were measured (4 min)
- Open: the copy; take a fresh one if yours is older than P5B-258. Needs an editor installed from main after P5B-258. **This plays sound**: turn **Mute Audio** off in the Game view first.
- Do: 1. Press **Play** and listen as **Motorboat** crosses behind the pier, more than once. 2. Listen to **Radio** as the Walker heads for the boathouse and passes the **Sea Wall**. 3. Press **Stop**. Select **Motorboat**, set **Doppler** to 0 in its **Audio Source** card and play again. 4. Stop. Select **Radio**, set **Occlusion** to 0 and play again.
- Works: The motor sounds higher as the boat comes toward you and lower as it leaves, changing smoothly as it passes, with no chirp when the boat starts its run again. The radio is quiet and dull behind the wall and clears within a moment of the Walker rounding it, with no click. With **Doppler** at 0 the motor's pitch is steady; with **Occlusion** at 0 the radio is clear throughout.
- Fault: A pitch that steps, warbles or chirps; a shift too small to hear or too large to believe; muffling that snaps on or off, or a radio that stays muffled in the open; or either effect changing how loud the rest of the mix is.

## E. 2D platformer copy (`~/rot-hands-on/platformer-2d`, open `platformer.scene.json`)

### E1. 2D — Tilemap strokes were exercised by tests only (2 min)
- Do: 1. Select **Level**. Under **Tile Palette**, click a tile to arm **Paint Tiles**. 2. Drag across empty cells in Scene, quickly and then slowly, then press Ctrl+Z. 3. Start a drag and press Escape before releasing. Press Escape again. 4. Use **Erase Tiles** with a drag.
- Works: An outline follows the cell under the pointer, and the cells fill with no gaps. One Ctrl+Z removes a whole stroke. Escape drops a drag in progress, and a second Escape puts the brush away.
- Fault: Gaps on fast drags, painting offset from the pointer, painting after release, or Undo going cell by cell.

### E2. 2D — A Box drag in the driven window painted a taller rectangle than the drag's screen span; one-way platforms and fill tools were not tried by a person (5 min)
- Do: 1. Turn on **2D** on the Scene view's bar. Select **Level**, click a tile under **Tile Palette**, then choose **Box**. Press on an empty cell, drag 4 cells right and 2 up, and release. Count the painted cells, then Ctrl+Z. 2. Choose **Fill**, click an empty cell, then Ctrl+Z. Press Escape twice. 3. **Play** and click **Game**. The runner starts on **Ledge**. Press S (or the down arrow) to drop through it. Walk under it with A/D and jump up through it with Space.
- Works: Box paints exactly the 5 by 3 rectangle from the press cell to the release cell, and one Ctrl+Z removes it. Fill paints the empty cells joined to the one you clicked, and one Ctrl+Z removes them. The runner drops through only when you press S, passes up through the ledge from below and lands on top.
- Fault: The rectangle is taller or shorter than the drag, it is offset from the pointer, Undo takes more than one step, or the runner sticks inside the ledge, cannot drop or cannot land on it.

### E3. Cameras — Camera Area blends and 2D follow have not been watched by a person in a running game (4 min)
- Open: the same copy. Needs an editor installed from main after P5B-206.
- Do: 1. **Play** and run the runner right along the level for 20 s, jumping onto the platforms, then back left to the start. 2. Run right into the roofed back room at the far end, wait two seconds, then run back out. 3. **Stop**.
- Works: The view holds still while the runner moves a little, then follows smoothly and a little ahead in the direction of travel; it never shows past the level's left, right, top or bottom edge. Entering the back room blends over about half a second to the room's camera, and leaving blends back to the following view.
- Fault: The view jitters, lags far behind or overshoots, shows empty space past an edge of the level, cuts instead of blending, or stays on the room's camera after the runner leaves.

### E4. 2D — The Sprite Editor, clip rows and the Scene view Preview bar have not been used by a person (4 min)
- Open: the same copy. Needs an editor installed from main after P5B-209.
- Do: 1. Select **Runner**. In the bar at the bottom of the Scene view, pick `run` beside **Preview** and choose **Play**, then **Pause**. 2. In the Inspector under **Sprite Renderer**, choose **Edit Frames…**, then **Auto Slice**. Click one frame, drag its pivot dot to the bottom edge, then choose **Apply Frames**. Press Ctrl+Z. 3. **Play**, stand still for two seconds, run right, then stop. **Stop**.
- Works: The Scene view shows the runner cycling its run frames while the editor is stopped, and the scene is not marked changed. **Auto Slice** outlines eight frames numbered left to right, top row first. After **Apply Frames** the Inspector shows the frame count, and one Ctrl+Z restores **Columns** and **Rows**. In Play the runner shows its idle frames standing and its run frames moving.
- Fault: The preview does not animate or marks the scene changed, the frames are numbered out of order or miss a figure, Ctrl+Z takes more than one step, or the runner keeps one clip whether it stands or runs.

### E5. 2D — No human walkthrough of the Tilemap Layers list or Polygon point editing; only injected ui_drive input and in-process tests (4 min)
- Open: the same copy. Needs an editor installed from main after P5B-218.
- Do: 1. Select **Level**. Under **Layers**, click **Decoration**, choose **Paint Tiles**, pick a tile and paint two cells above the ground. Untick the box beside **Decoration**, then tick it again. 2. Press Ctrl+Z until the painted cells are gone. 3. Select **Ramp**, choose **Edit Collider**, drag the top point a little, click the middle of the sloped edge, then choose **Remove Point**. 4. **Play**, run right up the ramp and on past the foreground tiles. **Stop**.
- Works: The painted cells vanish and return with the Decoration box while the ground stays, and each stroke is one Ctrl+Z. The ramp's outline follows the dragged point, a new point appears where you clicked the edge, and **Remove Point** takes it away. In Play the runner walks up the slope and passes behind the Foreground tiles.
- Fault: Painting changes another layer, hidden cells still show, the outline does not follow the point, a point cannot be added or removed, or the runner falls through the ramp or draws in front of the foreground.

### E6. 2D — Nobody has set up an animated tile by hand or watched one play; the Inspector path was driven by in-process clicks and ui_drive injected input only (5 min)
- Open: the copy; take a fresh one if yours is older than P5B-256, since the tile sheet gained a row. Needs an editor installed from main after P5B-256.
- Do: 1. Press **Play** and watch the two torches by the stone wall. Press **Stop**. 2. Select **Level**. In the **Tilemap** card's **Tile Palette**, click a plain tile, then **Add Animated Tile**. 3. Click another tile and **Add Frame**; do that once more with a third tile. Set **Speed** to 2. 4. Click the first tile again, choose **Paint Tiles** and paint a few cells. Press **Play**. 5. Stop, press Ctrl+Z until your animated tile is gone, and look at the cells you painted.
- Works: The torches flicker in step with each other. Stopped, each shows its first frame and nothing redraws. Your tile carries a small mark in the Palette; in Play its cells step through the three tiles twice a second, all together. Each step of setting it up undoes on its own.
- Fault: Tiles that flicker out of step, show a sliver of a neighbouring tile at their edges, or animate while stopped; a mark you cannot see; or steps for adding frames that you could not guess from the buttons. Picking a frame also arms **Paint Tiles**; that is a known flaw.

### E7. 2D — Nobody has resized a Pixel Size game window by hand, on a scaled display, or watched a Snap to Pixels camera scroll the platformer (5 min)
- Open: the copy; take a fresh one if yours is older than P5B-257. Needs an editor installed from main after P5B-257.
- Do: 1. Open the **Game** view and choose **Pixel Size (455 × 256)** in its size menu. Drag the editor window wider and narrower and watch the picture. 2. Press **Play** and run right and left while the camera follows; stand still for a few seconds. Press **Stop**. 3. **File → Build…** to `builds/platformer-2d`, start the built game, then resize and maximize its window and run again. 4. Open **Edit → Project Settings… → Player** and hover **Pixel Size**.
- Works: The picture grows and shrinks in whole steps, never in between, centred with black bars round it. Every game pixel is a clean square at every size. As the camera scrolls, tiles show no seams and nothing shimmers or swims; standing still, nothing wobbles. The built game looks the same as the Game view. The tip says what Pixel Size does.
- Fault: Blurred or uneven pixels, a picture off-centre, shimmer or a one-pixel wobble while the camera follows or when the player stands still, or a difference between the built game and the Game view. The runner's edges are soft because its sheet is not set to Pixel filtering; that is a known flaw.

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

### F4. Terrain, foliage, water — Nobody has watched the pond's waves move or the raft right itself; driven screenshots and tests only (2 min)
- Open: the same copy. Needs an editor installed from main after P5B-220.
- Do: 1. Select **Pond** and press F to frame it. 2. **Play** and watch the pond for 15 s: the shoreline, the **Raft**, the **Floating Crate** and the **Buoy**. 3. **Stop**.
- Works: The surface rises and falls, and the waterline moves up and down the shore and the floating objects. The raft starts tipped, rocks level within a few seconds and then leans with each wave without turning over. The crate and buoy bob and stay afloat.
- Fault: The surface stays flat, tears or flickers, the raft stays tipped, spins faster and faster or flips, or anything sinks or jumps out of the water.

### F5. Terrain, foliage, water — Nobody has judged the painted layers' normal maps by eye in the editor or a built game (3 min)
- Open: Terrain copy, after F4. Needs an editor installed from main after P5B-228. Use the **Game** tab; layers show in Scene HDR only.
- Do: 1. Look at the hill where rock meets dirt. 2. Select **Ground** and choose **Edit Material**. 3. On the rock layer's row set **Normal Strength** to `0`, look, then set it to `2`, and press Ctrl+Z twice. 4. Open that row's **Normal Map** and pick **Rock.png**, read the note, then press Ctrl+Z. 5. Hover **Tiling** on a layer row.
- Works: With strength above 0 the rock looks rough and the dirt rutted, and the roughness fades where the two blend; at 0 the layer is flat. Each change is one Ctrl+Z. Picking a colour texture shows a note that it is not a normal map. **Tiling** has its own label and tip.
- Fault: The bumps look inverted or do not follow the paint, strength changes nothing, a change needs more than one Ctrl+Z, or the note is missing. Say also whether the sample's small generated maps look good enough to show the feature.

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
- Also covers (P5B-152): "Nobody has opened a Dropdown or watched a panel slide in on screen". While here (2 min, needs an editor from main after P5B-152): in `ui-toggle/options.scene.json`, press **Play**, click **Game**, and watch the **Subtitle Panel**; then click the **Subtitle size** box, choose **Large**, open it again and press Escape. Works: the panel slides up and fades in once with its corners undistorted; the list opens over the panel, the line below reads "Subtitles are Large", and Escape closes the list without changing it. Fault: the panel pops in, corners stretch, the list is hidden behind other rows, or a click outside does not close it.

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
- Also covers (P5B-224): "Nobody has driven the buggy by hand with the new gearbox and handbrake or heard its engine sound; tests drove it with scripts". While here (2 min, needs an editor from main after P5B-224, and sound): hold W from rest on the flat and listen; then hold Left Shift at speed while steering. Works: the engine note rises, drops at each of three gear changes and rises again, and the buggy stops gaining speed in top gear; the handbrake locks the rear wheels and the buggy slows hard or slides while the front wheels still steer. Fault: no engine sound, a note that never drops, a stall between gears you can feel, or a handbrake that does nothing.

### G7. Networking — Editor Play with a live peer; Controlled By seen on screen (5 min)
- Open: `~/rot-hands-on/net-session`, `session.scene.json`. **File → Build…** to `builds/net-session`.
- Note: this sample can announce a hosted game to your local network so others find it. Agents were told never to run this sample for that reason; it is your network and your call.
- Do: 1. In a terminal, run `~/rot-hands-on/builds/net-session/application`. 2. In the editor, **Play**, click **Game** and press H to host. In the built window, press J. 3. Move with WASD in each, and press B. 4. In the editor, select each **Capsule** and read **Net Sync → Controlled By** in **Play Values**. Then close the built game.
- Works: Both windows show both capsules and the balls. Controlled By reads **This game** for the host's capsule and **Peer** 2 for the joiner's (the orange one), and it returns to the host when the built game closes. **Stats** in Game shows a Network row.
- Fault: The join fails, a capsule does not follow, Controlled By is missing or wrong, or the editor stutters.
- Also covers (P5B-154): "Sync Animator: the checkbox was seen and toggled by injected click only; the room and walker were never played by hand, nor editor Play with a live peer". While here (3 min, needs an editor and a build from main after P5B-154): 1. After step 3, before closing the built game, press N in the editor's **Game** view. 2. Watch the **Walker** in both windows for one pace each way. 3. Press G in the built window, then in the editor's **Game** view. 4. **Stop**, open `room.scene.json`, select **Walker** and untick and tick **Sync Animator** on its **Net Sync**, then press Ctrl+Z twice. Works: both games move to the room; the Walker walks and rests at the same moments with the same steps in both windows; each G makes it step aside once in both windows; the checkbox responds to the mouse and Undo restores it. Fault: the built game stays in the first room, its Walker stands still or walks out of step, a G press is lost or plays twice, or the checkbox needs a second click.

### G8. AI workflow — Physical keyboard and pointer walkthrough of a hosted turn (5 min)
- Open: Cart Course, as in G4. Choose **Window → AI Connection…**, tick **Allow AI Apps to Connect** and choose **Start Listening**.
- Do: **This starts Claude Code or Codex with your own sign-in; the turn counts against your plan.** 1. Choose **Window → Agent** and pick a provider in the **Agent provider** list, once with the mouse and once with the keyboard. 2. Select **Chase Camera** in the Hierarchy and tick **Attach selection**. 3. Click into **Describe a change…** and type "Keep the cart in view through the turn while keeping the field of view." Press Shift+Enter, type a second line, then press Enter. 4. When Rot asks for access, Tab to **Allow Once** and press Enter. 5. When the reply ends, select some reply text with the mouse. 6. Send a second request and click **Stop** while it works. 7. Use **Edit → Undo** and **Redo**, then **Play** the course.
- Works: Every key lands in the prompt (Shift+Enter adds a line, Enter sends), and nothing reaches the Scene or Hierarchy. The prompt can be answered by keyboard. Reply text can be selected. **Stop** ends the turn and the panel says **Stopped**. The agent's edits undo and redo as ordinary steps.
- Fault: Keys trigger editor shortcuts (W/E/R, Delete), Enter does nothing, the access prompt cannot be reached by keyboard, the agent keeps editing after Stop, or its edits are missing from Undo.

### G9. Physics — A Physics Material file has not been edited by hand in the Inspector (3 min)
- Open: `cp -r ~/Projects/rot_engine/examples/content/debug-draw ~/rot-hands-on/`, then open `scanner.scene.json`. Needs an editor installed from main after P5B-212.
- Do: 1. **Play** and watch the two balls for 5 s, then **Stop**. 2. In **Assets**, click **Bouncy.physmat.json**. In the Inspector, drag **Bounciness** down to about 0.1. 3. **Play** again for 5 s, then **Stop**. 4. Press Ctrl+Z once. 5. Set **Bounce Combine** to **Minimum**, then press Ctrl+Z. 6. Select **Bouncy Ball A** and look at its Collider.
- Works: Both balls bounce high at first and barely bounce after the change. One Ctrl+Z restores 0.80, and one more restores the combine rule. The Collider shows **Material** as Bouncy, with Friction and Bounciness greyed and a reason on hover.
- Fault: Only one ball changes, the drag takes several Undo steps, Undo leaves the file changed, or the Collider's greyed fields give no reason.

### G10. Game UI — Nobody has typed into an Input Field by hand: caret, selection, pointer, copy and paste were checked with injected events and in-process tests (4 min)
- Open: `ui-input/name-entry.scene.json`. Needs an editor installed from main after P5B-222. **Play** and click **Game**.
- Do: 1. Click the field and type `Marta Lopez`. 2. Click between the `r` and the `t`, press Backspace, then type `r`. 3. Press Home, then Shift+End, and type `Ana`. 4. Type ` Li Ruiz`, double-click `Li`, and press Delete. 5. Drag across `Ana`, press Ctrl+C, press End, then Ctrl+V. 6. Type one more letter (the field holds 12). Hold Left for a second. Press Enter.
- Works: A blinking bar shows where typing goes, and a click puts it at the nearest gap. Selected text has a tinted box, and typing replaces it. A double click selects one word. The copied word is pasted at the end, and a thirteenth letter is not added. A held key repeats. Enter shows the greeting with the text as edited. No editor shortcut fires.
- Fault: The bar stays at the end, a click or drag does nothing, an accented letter is split, Ctrl+C or Ctrl+V do nothing or reach the editor, or the text scrolls so the bar is out of sight.
- Also covers (P5B-222): "Input Field copy and paste were not tried against the real system clipboard in editor Play or a built game; tests read egui's copy command in-process". Step 5 is that check in editor Play. For a built game, build the sample and repeat step 5 in its window; also paste text copied from another program.

### G11. Profiling and debugging — Step Into, Step Out and watches were checked with tests and injected events, not by a person in the editor (4 min)
- Open: the debug-draw copy from G9 (`scanner.scene.json`). Needs an editor installed from main after P5B-219.
- Do: 1. Open **Window → Script Debugger**. Choose `Assets/scanner.lua`, enter line 76 and click **Add Breakpoint**. 2. Press **Play**. 3. Under **Watches**, type `angle` and click **Add Watch**, then add `hit.distance`. 4. Press **F11** (Step Into). 5. Add a watch for `inside`, then press **F10** twice. 6. Press **Shift+F11** (Step Out). 7. Untick the breakpoint, press **F5**, then **Stop**.
- Works: Play stops at `scanner.lua:76` and both watches show numbers, or "not found" for `hit.distance` when the ray misses. Step Into stops at line 22 inside `watch_zone`, and **Call Stack** shows two rows. `inside` reads "not found" until the line that sets it has run, then shows a table. Step Out returns to line 76. Continue runs on.
- Fault: A key does nothing or reaches the Game view, Step Into skips the function, a watch shows a stale value after a step, Step Out stops anywhere else, or the watch list is lost when Play restarts.

### G12. Networking — Nobody has pressed Play with Players at 2 and seen the extra window open, join and close on Stop; tests ran the extra player headless (4 min)
- Open: `~/rot-hands-on/net-session`, `session.scene.json`, after G7. Needs an editor installed from main after P5B-242.
- Note: as in G7, the host announces itself. With Address left at `127.0.0.1` only this computer can find it.
- Do: 1. Select **Session**, set **Start** to `auto` and save (Ctrl+S). 2. Open the menu to the right of Stop that reads **1 Player**, choose **2 Players**, and leave **Mute Extra Players** ticked. 3. Press **Play** and wait a few seconds. 4. Move with WASD in the editor's Game view, then click the **Player 2** window and move there. 5. Press **Stop**. 6. Press **Play** again, close the Player 2 window by hand, then press **Stop**. 7. Set the menu back to **1 Player**.
- Works: A second window titled with **Player 2** opens by itself and joins within a few seconds; each window shows both capsules following. The extra window makes no sound. **Stop** closes it. The second Play starts faster than the first. Closing the window by hand gives no error in the Console. With **1 Player**, Play opens no window.
- Fault: No window opens or it never joins, it opens on top of the editor and takes the keyboard from it in a way that stops you working, a window stays after Stop, an error appears when you close it by hand, or Play with 1 Player is slower than before.

### G13. Networking — Nobody has played a session under the Connection presets to judge how they feel, and the server was never run on a second machine (6 min)
- Open: `~/rot-hands-on/net-session`, `session.scene.json`, after G12. Needs an editor installed from main after P5B-251.
- Do: **This opens a second game window and starts a program in a terminal.** 1. Choose **2 Players** in the menu to the right of Stop, and **Slow** in the **Connection** menu beside it. 2. Press **Play** and move in each window in turn; watch how the other window follows. Press **Stop**. 3. Repeat with **Poor**, then set **Connection** back to **Good** and the menu to **1 Player**. 4. In a terminal run `~/rot-hands-on/builds/net-session/application --server`, wait for the hosting line, type `stop` and press Enter.
- Works: Under **Slow** the other player's capsule trails behind and catches up; under **Poor** it also freezes now and then and jumps forward. Nobody is dropped from the session. With **Good** it is as before. The server prints that it is hosting, opens no window and makes no sound, and ends with a line that says how many ticks it ran.
- Fault: A player dropped under a preset, a preset you cannot tell from **Good**, a game that ends in a different state in the two windows, a server that opens a window, or one that does not stop when asked.

### G14. Profiling and debugging — Nobody has typed a command into a running game by hand or read a marker row in the Profiler to judge whether either is useful (5 min)
- Open: the debug-draw copy from G9 (`scanner.scene.json`). Needs an editor installed from main after P5B-254.
- Do: 1. Press **Play** and open the **Console**. In the line at its foot that reads **Type a command, such as help**, type `help` and press Enter. 2. Type `range 4` and press Enter, then `zone`. Press the Up arrow twice and Enter. 3. Type a word that is not a command. 4. Press **Stop**. Open the **Profiler**, press **Record**, press **Play**, wait a few seconds and press **Pause**. Open its **Scripts** tab.
- Works: `help` lists the sample's two commands with a line about each. `range 4` shortens the red ray in the Game view and the Console says so. Up brings back earlier lines. The unknown word gets one plain refusal. Typing in the line does not move anything in the game. In **Scripts**, a row named **Outline box contents** sits under `on_update` with its time and calls. The command line is gone when Play stops.
- Fault: A command that runs twice or late, keys that reach the game while you type, a reply you cannot tell from other Console lines, a marker row that is missing or whose time is larger than its callback's, or a command line that shows outside Play.

### G15. Localization — Nobody looked at a menu in Test: Long Text, read the formatted numbers as a native reader or used the Check list by hand; the number marks are a helper's table needing a native check (5 min)
- Open: copy `examples/content/localization` to `~/rot-hands-on/localization` and open `menu.scene.json`. Needs an editor installed from main after P5B-261.
- Do: 1. Open the **Game** view and choose **Test: Long Text** in the Language menu beside the size menu. Look at each line, then press **Play** and **Stop**. 2. Choose **fr** and then **ja** in the same menu and read the coin count in each. Choose **Project Start**. 3. Open **Edit → Project Settings… → Localization** and press **Check**, then **Check Scenes in Build**. Click a row that names an object, and a row that reads **Untranslated**. 4. Close the editor without saving and look at `strings.csv` in a text editor.
- Works: In Test: Long Text every line with a key is longer, in square brackets, with accented letters you can still read, and the coin count and the name are still filled in. A line with no key is unchanged, which shows it was missed. The coin count reads 1,250 in English and is grouped the way a French reader expects in French. The Check list names each Text with no key and each empty cell; clicking a row selects the object or shows the key. `strings.csv` is unchanged and has no extra language.
- Fault: A line cut off or overlapping its neighbours (that is a layout to fix, and the point of the test), boxes in place of letters, a place such as `{name}` shown unfilled, a number grouped wrongly for a language you read, a Check row that leads nowhere, or any change to `strings.csv`.

### G16. Localization — Nobody has changed the language by hand and watched a picture and a sound follow (4 min)
- Open: copy `examples/content/localization` again from main after P5B-278 to `~/rot-hands-on/localization` and open `sign.scene.json`, with an editor installed from that main. Turn the computer's sound down first.
- Do: 1. Press **Play** in the **Game** view and turn **Mute Audio** off. Press the greeting button. 2. Tick **French** and press the button again. Untick it. **Stop**. 3. Choose **Edit > Project Settings… > Localization > Pictures and Sounds**. Select **Sign.png**, set `fr` to **None**, then play and tick **French** once more. **Stop** and press Ctrl+Z.
- Works: Ticking French changes the sign, the date, the price and the button at once, and the button plays another tune. With `fr` at None the sign stays in English while the text is French, and one Ctrl+Z brings the French sign back.
- Fault: The sign flashes white or changes late, the old tune plays, a sound restarts by itself, or the page does not make clear which picture a language uses.

### G17. Localization — Nobody who reads the 22 languages has checked their dates and money (4 min for each language you read)
- Open: the same copy, and [the localization guide](guide/localization.md).
- Do: 1. In `strings.csv` change the date's style in the opened line to `short`, `long`, `time` and `date and time` in turn, as the guide shows. Play in a language you read well and look at each. 2. Do the same for a price of 1,234.50 and one below zero.
- Works: Each looks as a shop or a newspaper in that language writes it.
- Fault: A wrong order, month form, sign, side or space. Write down the language, the style, what it shows and what is right.

### G18. Game UI — Hand typing and the system clipboard in Notes and Password (P5B-309, 5 min)
- Open: `ui-input/notes-and-password.scene.json`. Press **Play** and click **Game**.
- Do: 1. Type a note by hand and press Shift+Enter. Paste two lines copied from a text editor. Select across the break, copy, and paste back into the text editor. 2. Press Tab, type a sample password, and try Ctrl+C and Ctrl+X with part of it selected. Paste into the text editor again. 3. Build the scene and repeat in the game window.
- Works: The note preserves line breaks in both directions. The password shows dots, and copying or cutting it leaves the clipboard and password unchanged.
- Fault: Keys reach the editor, pasted lines join, or any password text reaches the clipboard.

### G19. Game UI — Edit an Input Field through a connected MCP client (P5B-309, 3 min)
- Open: the Notes and Password scene from G18 with Play stopped. Connect an MCP client as in A7.
- Do: 1. Ask the client to set the Note's **Text** to `first` and `second` on separate lines. Check the Inspector, then Undo and Redo once. Save and reopen. 2. Ask it to try setting **Content Type** to **Password** while keeping the note's **Line Type** and **Text**.
- Works: Both lines appear, Undo and Redo move the edit as one step, and the lines survive reopening. The invalid type change is refused with a reason and the note stays as it was.
- Fault: The client cannot edit the field, the break is lost, or the invalid change alters the scene.

### G20. Build and platforms — Nobody has checked a Development Build and Run game by hand (5 min)
- Open: `~/rot-hands-on/vehicle`, `buggy-course.scene.json`, as in G6. Needs an editor installed from main after P5B-323.
- Do: **This starts the built game in a window of its own.** 1. Choose **File → Build and Run**, tick **Development Build** and build to `~/rot-hands-on/builds/buggy-dev`. 2. In the game, use **Pause**, **Step**, **Reset** and **Stats**, then drive. Close it. 3. In a terminal run `rot-editor --build ~/rot-hands-on/vehicle --out ~/rot-hands-on/builds/buggy-archive --format archive --development`. 4. Unpack the `.tar.gz` in another folder and start `application` there.
- Works: The game opens by itself after the build, with the development toolbar and " (Development)" after the window title. The terminal build finds `buggy-course.scene.json` without being told. The unpacked game opens in the same way and drives the same.
- Fault: The game does not open or opens without the toolbar, the terminal build asks for a scene or stops, or the unpacked game misses models, sounds or the toolbar.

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

### H5. Build and platforms — Nobody has made two build configurations or run an editor script from a terminal by hand; checks were tests and injected events (7 min)
- Open: the Rot Yard copy from section C, `lift.scene.json`. Needs an editor installed from main after P5B-276.
- Do: 1. **Edit → Project Settings… → Build**. Click **Add Configuration**, then **Rename** it to Demo. Untick or tick **Development Build**, and remove one scene from **Scenes in Build**. Click **Default**, then **Demo**, and compare. 2. Close the editor. In a terminal run `rot-editor --build ~/rot-hands-on/rot-yard --config Demo --out ~/rot-hands-on/builds/yard-demo`, then the same with `--config Default` and `yard-full`. 3. Save this as `~/rot-hands-on/rot-yard/Editor/rename_first.lua`:
  `return { name = "Rename First", run = function(editor) local first = editor.call("scene_inspect").objects[1] editor.call("scene_rename", { object_id = first.id, name = "From Terminal" }) end }`
  Run `rot-editor --run ~/rot-hands-on/rot-yard --script rename_first --scene lift.scene.json`, then again with `--save`, and open the project.
- Works: Each configuration keeps its own scenes and Development choice. The two builds hold different scenes. The first run says one object changed and nothing was saved; after `--save` the first object is called From Terminal. No window opens for any command.
- Fault: A setting that leaks from one configuration to the other, a scene changed without `--save`, a message you cannot act on, or a window that flashes up.

## I. Input Modes copy (`~/rot-hands-on/input-modes`, open `walk.scene.json`)

The sample's script walks the orange **Walker** with W A S D, the arrow
keys or the left stick. Space jumps, which raises the cube one step for
each jump. M opens a menu, which narrows the cube to half width. In the
menu, Space closes it.

### I1. Input — 2D Axis, raw keys and control sets were proved with supplied frames, not a real keyboard or stick; a Control Set name was never typed into its field (5 min)
- Do: 1. **Play** and click **Game**. Hold W, then W+D, then the arrow keys. Push the left stick if a controller is plugged in. 2. Press Space twice. Press M, hold W, then press Space. Press Space again. 3. **Stop**. In **Edit → Project Settings… → Input Actions**, choose **Edit** on **Jump**, click **Control Set (optional)**, replace `walk` with `other` and choose **Apply Action**. 4. **Play**, click **Game** and press Space. **Stop**, set the field back to `walk` and **Apply Action**.
- Works: The cube moves only while a key or the stick is held, and is not faster on a diagonal. Each Space outside the menu raises it a step. With the menu open the cube is narrow and does not move; the Space that closes it does not raise it, and the next one does. The typed name lands in the field, Jump's row then reads **Set: other**, and Space no longer jumps (the script turns on only `walk`).
- Fault: Movement sticks after release, a diagonal is faster, the cube moves or jumps in the menu, the closing Space also jumps, typing triggers editor shortcuts, or Space still jumps with Jump in `other`.

### I2. Input — Rumble has never run on a real controller; check a short buzz on Space, and that it stops on pause, focus loss and unplug (5 min)
- Note: rumble plays only in built games; the editor's Play view does not rumble.
- Do: **This makes your controller vibrate.** 1. Plug in the controller. **File → Build…** to `~/rot-hands-on/builds/input-modes` and run its `application`. Press Space, then South. 2. The sample's buzz lasts 0.15 s, too short for the stop checks. In the copy's `Assets/walker.lua`, change `h.gamepad_rumble(0.2, 0.6, 0.15)` to `h.gamepad_rumble(0.2, 0.6, 5)` (5 s is the longest allowed) and build again. 3. Run it, press South, and click another window within 5 s. 4. Press South and unplug the controller within 5 s. Plug it back in. 5. Run `./application --development` in the build folder, press South and choose **Pause** on the development toolbar. **UNCONFIRMED:** how to reach **Pause** while the game has control; you may need Escape first, and Space is also the toolbar's Run/Pause key.
- Works: Each jump gives one short buzz. The long buzz stops at once when the window loses focus, when the controller is unplugged (the game keeps running) and at **Pause**.
- Fault: No buzz, a buzz that does not stop, a buzz that continues after the game closes, or the game stops or crashes on unplug.

### I3. Input — Hold, Tap, Double Tap and processors were proved with supplied frames and the native accumulator in tests, not a real keyboard, stick or a human walkthrough (3 min)
- Do: 1. **Play** and click **Game**. Press E briefly and let go. Then hold E for a full second. With a controller plugged in, hold West. 2. **Stop**. In **Edit → Project Settings… → Input Actions**, choose **Edit** on **Dash** and read **Interaction** and **Hold Time**. 3. Change **Interaction** to **Tap**, choose **Apply Action**, **Play**, click **Game**, press E briefly, then hold it for a second. **Stop**, set **Interaction** back to **Hold** with **Hold Time** 0.50 and **Apply Action**.
- Works: While E is held the cube grows taller, and at half a second it moves one unit to the right once; holding on does not move it again, and it returns to its height on release. A brief press grows it slightly and does not move it. The action reads **Hold** and 0.50. As a **Tap**, the brief press moves the cube and the long hold does not.
- Fault: A brief press dashes under **Hold**, the dash repeats while the key stays down, nothing happens at half a second, the cube stays tall after release, or **Tap** fires on a long hold.

### I4. Documentation — Steps on the input and localization pages were checked against editor source and strings, not driven in the editor (3 min)
- Do: 1. Open [Set up input](guide/input.md) and follow "Add an action and bind controls" in this project: add a Button, press **Add Key**, use **Capture** and press a key, then **Apply Action**. Undo it with Ctrl+Z. 2. Open [Translate the game](guide/localization.md) and follow "Add languages and keys" in a copy of `examples/content/localization`: **Add Language**, **Add Key**, type one translation.
- Works: Every bold name in the steps is on screen where the page says, in that order, and each step does what the page says.
- Fault: A control named in a step is missing, named differently or somewhere else, or a step does something other than the page says. Say which step.

### I5. Input — Nobody has switched between a real keyboard and a real gamepad and watched a prompt change; tests inject the input (4 min)
- Open: Input Modes copy; take a fresh copy if yours is older than P5B-265. Needs a gamepad and an editor installed from main after P5B-265.
- Do: 1. Press **Play**, click the **Game** view and read the line at the bottom. 2. Press the lowest face button on the gamepad, then walk with the left stick. Press a key. Nudge the desk so the mouse barely moves, then move the mouse properly. 3. Leave the gamepad on the desk for a minute without touching it. Press **Stop**. 4. Open **Project Settings**, **Input Actions**, set **Gamepad Labels** to match your gamepad and repeat step 2. Undo.
- Works: It reads W/A/S/D, Space and E for the keyboard, and changes to Left Stick, South and West at the first use of the gamepad, then back at the first key or real mouse movement. A small nudge or a resting gamepad changes nothing. With your gamepad's labels the names match what is printed on it.
- Fault: The line flickers between the two, changes with nobody touching anything, needs a second press, or names the wrong button.

## J. Graded Look copy (`~/rot-hands-on/graded-look`, open `graded.scene.json`)

### J1. Post-processing — Post-processing fields were set through MCP, not typed; the Inspector's Camera Preview was not checked (5 min)
- Do: 1. Choose **Edit → Scene Display → Post-Processing**. Click into **Film Grain** and type `0.8`, Tab to **Grain Size** and type `3`, then type `1` in **Chromatic Aberration** and `0.5` in **Lookup Strength**. Pick `neutral-grade` as **Lookup Table**, then `warm-grade` again. Choose **Done**. 2. Select **Lens Camera** and look at **Camera Preview** in the Inspector. 3. **Play** for 6 s, then **Stop**. 4. Use **Edit → Undo** until the sample's values return.
- Works: Each value lands as typed. Game shows coarse grain, strong red and blue fringes towards the edges and half the warm grade; `neutral-grade` removes the warm tint. Grain holds still while stopped and moves in Play. Two seconds into Play the colour drains to grey over three seconds, and the HUD text keeps its colour. **UNCONFIRMED:** whether **Camera Preview** should show the grain, fringe and grade (the guide names it only for depth of field and auto exposure); note what it shows.
- Fault: Typing triggers editor shortcuts, an in-range value is refused, Game does not change, the HUD text turns grey, or Undo leaves a changed value.
- Not here: the row's third part, an older editor refusing a scene with these fields, needs an older editor build; leave it to an agent.

### J2. Post-processing — Motion blur judged by eye in a running game: the fixed per-pixel sample offset at blur edges, and judder below 60 frames a second (3 min)
- Open: the same copy, but `turn.scene.json`. Needs an editor installed from main after P5B-197.
- Do: 1. **Play** and watch the camera swing across the hall for 20 s. 2. Choose **Edit → Scene Display → Post-Processing**, set **Motion Blur Quality** to Low, then High, and watch a swing with each. 3. Set **Motion Blur** to `0`, watch one swing, then **Stop** and **Edit → Undo** until the sample's values return.
- Works: Pillars smear sideways as the camera passes the middle and are sharp at each end. High is smoother than Low with no visible bands or speckle at the edges of a smear, and Motion Blur `0` is sharp throughout. The swing does not judder.
- Fault: Smears show steps, a speckled pattern or a fixed grain at their edges, a pillar stays blurred while the camera is still, or the motion stutters.

### J3. Post-processing — Object motion blur and TAA judged by eye in a running game: the graded-look Moving scene and an animated character (3 min)
- Open: the same copy, but `moving.scene.json`. Needs an editor installed from main after P5B-203.
- Do: 1. **Play** and watch the block slide across the hall for 20 s. 2. Choose **Edit → Scene Display → Post-Processing**, set **Anti-Aliasing** to TAA and **Motion Blur** to `0`, and watch the block for 10 s. 3. **Stop** and **Edit → Undo** until the sample's values return. 4. If you have a project with an animated character, set Motion Blur to `1` there, **Play** and watch its arms and legs.
- Works: The block smears sideways as it passes the middle and is sharp at each end, while the pillars and walls stay sharp. Under TAA with no blur the block leaves no trail or ghost copy behind it. A moving arm or leg blurs along its own path.
- Fault: The pillars blur while the camera is still, the block trails a smear or a double edge under TAA, the block is sharp in the middle of its slide, or the first frames after Play flash blurred.

## K. Timeline copy (`~/rot-hands-on/timeline`, open `lift-and-door.scene.json`)

### K1. Timeline and cinematics — A property key's Value was set by an injected set-value event, not typed; the built-game captures are not tied to a known timeline time (5 min)
- Do: **The sample plays a chime in Play and in the build.** 1. Select **Director**. Under **Property Tracks**, find the track named `Sun · … · intensity` and open **Key at 2.50 s**. Click its **Value**, type `0.05` and press Enter. 2. Click the ruler near 3 s, then choose **Exit Preview**. 3. Press Ctrl+Z. 4. **Play** and watch for 6 s, then **Stop**. 5. **File → Build…** to `~/rot-hands-on/builds/timeline` and run its `application`.
- Works: The typed value is kept. At 3 s in the preview the Scene is much darker, and **Exit Preview** restores the saved light. Ctrl+Z puts the key back to 0.3. In Play and in the build the title fades in over the first second, and the sun dims by 2.5 s while the lift is up and is bright again at 6 s.
- Fault: The field ignores typing or changes another key, the preview does not darken, Undo misses the change, or the build shows no dimming or no title.

### K2. Timeline and cinematics — Record in the Timeline pane with a real pointer: gizmo drag, ground and paste (3 min)
- Open: Timeline copy, after K1 (close the build first). Needs an editor installed from main after P5B-161.
- Do: 1. Select **Director** and choose **Open in Timeline** in its Inspector. In the **Timeline** pane, click **Playhead**, type `4` and press Enter, then choose **Record**. 2. Select **Lift** and drag the gizmo's up arrow a short way. Press Ctrl+Z, then drag again. 3. Select **Door** and choose **Object → Place Selection on Ground**. 4. Select **Lift**, open **Local Transform** under its Transform in the Inspector and choose **Copy Local Transform**. Select **Door** and choose **Local Transform → Paste Position**, then Ctrl+Z. 5. Select **Ball** (it has no track) and move it with the gizmo, then Ctrl+Z. 6. Press **Play**, then **Stop**.
- Works: **Record** is filled red while on. Each move of Lift or Door adds a key at 4 s on its row, or updates the key there, and one Ctrl+Z removes both the move and the key. Ball moves without any new key. **Record** is off after **Play**.
- Fault: A move of a tracked object adds no key or keys the wrong time, one Ctrl+Z leaves the key or the move, Ball gains a key, or **Record** stays on after **Play**.

### K3. Timeline and cinematics — Sound clip trim and fades, and a clip's pose, have not been heard or watched by a person (3 min)
- Open: Timeline copy, after K2. Needs an editor installed from main after P5B-210.
- Do: **Step 3 plays a short chime.** 1. Select **Director** and choose **Open in Timeline**. In the **Timeline** pane, find the **Clips** row and its **Walker** bar. 2. Click the ruler near 5 s, in the middle of that bar. 3. Choose **Exit Preview**, then **Play**. Watch and listen for 6 s, then **Stop**. 4. In the **Timeline** pane, drag the right end of the **Walker** bar a little to the left, then press Ctrl+Z.
- Works: At 5 s the Walker in the Scene view is in a jump pose, and **Exit Preview** puts it back. In Play the chime near 2.5 s is short, starts softly and fades out with no click. The Walker jumps once between 4.5 s and 5.5 s, then stands as before. The drag shortens the bar and one Ctrl+Z restores it.
- Fault: The Walker does not change pose at 5 s or stays posed after **Exit Preview**, the chime plays at full length or clicks, the Walker never jumps or stays in the jump pose, or Ctrl+Z does not restore the bar.

### K4. Timeline and cinematics — The Curves view and a key's curve plot have not been dragged by a person (3 min)
- Open: Timeline copy, after K3. Needs an editor installed from main after P5B-211.
- Do: 1. Select **Director** and choose **Open in Timeline**. In the **Timeline** pane choose **Curves**, then pick **Door** from the track menu beside the channel names. 2. Drag the point at 2.5 s up a little, then press Ctrl+Z. 3. Drag one of the two small square handles on the rising stretch, then press Ctrl+Z. 4. Click **Position X** above the plot twice. 5. Choose **Curves** again. In the Inspector, open the Door track's **Key at 1.00 s** and pick **Ease In Out** from **Preset** under its curve plot. Press Ctrl+Z. 6. **Play**, watch the door for 6 s, then **Stop**.
- Works: The plot shows the door's height over time, rising a little past its open height and settling back. Each drag redraws the line, the door in the Scene view follows, and one Ctrl+Z undoes it. **Position X** hides its line and brings it back. The preset changes the plot's shape. In Play the door rises just past open and settles.
- Fault: A drag moves the wrong point or more than one line, Ctrl+Z takes more than one step, a hidden line does not return, the preset leaves the plot unchanged, or the door stops dead with no settle.

### K5. Timeline and cinematics — Nobody has keyed or recorded the new light and camera fields or a UI rect number by hand; the editor checks were tests and injected ui_drive events (4 min)
- Open: Timeline copy, after K4. Needs an editor installed from main after P5B-233.
- Do: 1. Select **Director** and choose **Open in Timeline**. Press **Next Key** twice (2.50 s). 2. Choose **New Track**, type `range`, and pick **Range** under **Lamp · Light**; hover the dimmed **Range** under **Sun · Light**. 3. Press Ctrl+Z, then Ctrl+Y. 4. Choose **Record**, select **Lamp** and set its Light's **Range** to `2`. 5. Select **Director** again and drag the Playhead between 0 s and 2.5 s, watching the Scene view near the lamp.
- Works: The menu lists fields under each object and component, and typing narrows it. The dimmed row says why it cannot be keyed. A **Lamp · range** row appears with a key at 2.50 s and its value beside the name; one Ctrl+Z removes the track. While recording, the Range change adds or updates the key at the Playhead in the same Undo step. Dragging the Playhead changes how far the lamp's light reaches.
- Fault: The menu misses the field or picks another, the dimmed row gives no reason, Record adds no key or needs two Ctrl+Z, or the light does not change as the Playhead moves.

### K6. Timeline and cinematics — Nobody has watched or scrubbed a fade, an effect start or a nested Timeline by hand; tests and injected editor events only (5 min)
- Open: Timeline copy; take a fresh copy if yours is older than P5B-263. Needs an editor installed from main after P5B-263.
- Do: 1. Press **Play** in the **Game** view and watch the first two seconds. Press **Stop**. 2. Select **Director**, choose **Open in Timeline**, then **Show Game**. Drag the Playhead slowly from 0 s to 1 s and back. 3. Scroll the pane down to **Fades** and drag the right end of the **In** bar to about 2 s. Press Ctrl+Z. 4. Add an empty object with a **Timeline** component and a track that moves **Post A**. On **Director**, open **Timelines**, choose **Add Timeline** and pick the new object. Play, then undo your changes.
- Works: The whole picture, title included, comes up from black in one second, then sparks fly from the front post for a second and die out on their own. The Playhead shows the same fade while stopped, without sparks. A dragged bar changes the length in one Undo step. The added Timeline moves the post in time with **Director**.
- Fault: A flash of the full picture before the fade, a title that stays bright, sparks that never stop or start at the wrong time, a bar that needs two undos, or the added Timeline playing out of step.

## L. Particle copy (`~/rot-hands-on/particle-collision`, open `brazier.scene.json`)

### L1. Particles and effects — Sheet, spin and trail number fields were set through files and MCP, not typed (2 min)
- Do: 1. Select **Sparks**. In **Renderer**, type `1` in **Trail Time** (now 0.35) and press Enter, then drag **Trail Width** left and right. In **Main**, type `0` in both **Spin** fields. 2. Select **Flame**. In **Renderer**, set **Sheet Mode** to **Loop** and type `4` in **Frame Rate**. 3. Press Ctrl+Z until the sample's values return.
- Works: The Scene preview follows each change: longer trails, wider and narrower trails, stars that stop turning, and a flame that cycles its frames slowly. Each Ctrl+Z restores one change.
- Fault: A field ignores typing, jumps while dragging, shows no change in the preview, or Undo misses a change.
- Not here: the row's second part, timing the trail cost on a quiet machine, is a measurement for an agent at an agreed quiet time.

### L2. Particles and effects — The Size Curve editor and preview collision have not been tried by a person (2 min)
- Open: the same copy, `fountain.scene.json`. Needs an editor installed from main after P5B-214.
- Do: 1. Select **Fountain** and watch the Scene view for 5 s. 2. In the Inspector open **Size over Lifetime**. Drag the curve's highest point down, then press Ctrl+Z. 3. Untick **Size Curve**, then tick it again. 4. Open **Collision** and untick it, watch for 3 s, then press Ctrl+Z. 5. **Play** for 5 s and watch **Floor Hits**, then **Stop**.
- Works: Drops land on the floor in the Scene view without Play. Dragging the point changes how the drops swell, and one Ctrl+Z restores it. With Size Curve off, **Start** and **End** can be typed; with it on they are greyed with a reason. With Collision off the drops fall through the floor. In Play the Floor Hits count rises.
- Fault: Drops pass through the floor with Collision on, the curve point is hard to grab, the drag takes several Undo steps, or Floor Hits stays at 0.

## M. Material shader copy (`~/rot-hands-on/material-shader`, open `crates.scene.json`)

### M1. Shaders — Material shaders with a real AI client and typed by hand in the source field; rim and dissolve seen only in a driven window and a headless built game (5 min)
- Do: **Step 1 uses your MCP app.** 1. Approve the app for this project as in A7 and ask: "Using only the Rot tools, give Plain Crate a rim light as in step 15 of 'Give a material its own shader' in docs/guide/look.md." Look at the crate, then Ctrl+Z. 2. Select **Plain Crate**, choose **Edit Material…** and open **Surface Shader**. Below the existing function, type by hand: `fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, rim: vec3<f32>) -> vec3<f32> {`, then `return base + rim * fresnel(world, 3.0);` and `}`. Press Ctrl+Enter and pick a bright colour for `rim` under **Shader Parameters**. 3. On **Rim Ball**'s material, type `8` in `sharpness`. On **Dissolving Crate**'s, type `0.7` in `amount`. 4. **Play** for 10 s, **Stop**, then **File → Build…** to `~/rot-hands-on/builds/material-shader` and run its `application`.
- Works: The app's edit gives the crate a glowing edge and one Ctrl+Z removes it. Your typed shader compiles and the crate's edges glow in your colour. `sharpness` 8 thins the ball's rim. `amount` 0.7 burns more holes, and the holes show in the crate's shadow. In Play and in the build the crate burns and heals, and the ball's rim glows.
- Fault: The app cannot set the shader, typing triggers shortcuts, a correct shader shows an error, the holes have no matching shadow, or the build draws plain materials.

### M2. Shaders — Nobody has written a material shader with a branch, a loop and a helper by hand in the editor (5 min)
- Open: the same copy, copied again from main after P5B-237 (it gained **Worn Crate**), with an editor installed from that main.
- Do: 1. Select **Worn Crate**, choose **Edit Material…** and open **Surface Shader**. Read the source: it has an `if`, a `for` loop and a helper function. 2. Change the material's `wear` value and watch the crate. 3. In the source, change the loop's bound to `100` and read the message under the field. Put it back. 4. Replace `for` with a `while` loop and read the message. Press Ctrl+Z until the source is as it was. 5. Add a small helper of your own, call it from `surface`, and apply.
- Works: The crate shows patches of rust and paint, and `wear` moves the edge between them. A loop past 64 turns and a `while` are each refused with a line and column and a message that says what is allowed. Your own helper compiles and changes the crate.
- Fault: A correct shader shows an error, a refusal gives no place or an unclear reason, the editor stalls while you type, or the crate draws plain. Say also whether the rules (counted `for` loops only, no `const` inside a function, at most 8 helpers) got in your way.

### M3. Shaders — Nobody has set a shared Shader Value or a material's Shader Switches by hand (5 min)
- Open: the same copy, copied again from main after P5B-272 (it gained **Mossy Rock**, **Clean Rock** and **Rain**), with an editor installed from that main.
- Do: 1. Choose **Edit > Project Settings…** and open **Shader Values**. Drag the default of `wetness` to 1 and back to 0 while you watch the two rocks. Close the window. 2. Open the **Game** tab and press **Play** for 20 s, then **Stop**. 3. Select **Mossy Rock**, choose **Edit Material** and open **Surface Shader**. Under **Shader Switches** untick `moss`, look at the rock, then press Ctrl+Z. 4. Choose **Edit Graph…** on **Plain Crate**'s material and add a **Shared Value** and a **Switch** from **Add Node…**. Join them to the output so the crate darkens with `wetness`, then **Apply Graph**.
- Works: Both rocks darken and shine as `wetness` rises, and no other object changes. In Play they get wet and dry about every 8 s, and Stop restores them. Without `moss` only Mossy Rock turns grey, and Clean Rock stays as it was. The graph's crate follows `wetness` too.
- Fault: Only one rock changes, the rocks stay wet after Stop, the switch changes both rocks, the rock flashes plain while it compiles, or a graph message does not say which node is wrong.

## N. Belt Crossing copy (`~/rot-hands-on/belt-crossing`, open `loading-bay.scene.json`)

### N1. Shaders — Material Graph with a real AI client and in a built game (5 min)
- Do: **Step 1 uses your MCP app.** 1. Approve the app for this project as in A7 and ask: "Using only the Rot tools, follow 'Pulse and fade' in docs/guide/look.md: give Receiving Pad a material graph whose emission pulses once a second." 2. Select **Receiving Pad**, choose **Edit Material…**, expand **Surface Shader** and choose **Edit Graph…**. Look at the nodes, then press Escape. 3. **Play** and drive the courier (WASD) across both belts to the pad, then **Stop**. 4. **File → Save**, then **File → Build…** to `~/rot-hands-on/builds/belt-crossing` and run its `application`.
- Works: The app builds a graph that drives **Output** **Emission**, and its edits are in Undo. In Play the pad pulses once a second, the westbound stripes scroll and the eastbound arrows glow. The build looks and moves the same.
- Fault: The app cannot make or apply the graph, the pad does not pulse in Play, or the build shows plain or still materials.

### N2. Shaders — No human walkthrough of Node Preview; only injected ui_drive input and in-process tests (3 min)
- Open: Belt Crossing, after N1. Needs an editor installed from main after P5B-191.
- Do: 1. Select **Eastbound Conveyor**, choose **Edit Material…**, expand **Surface Shader** and choose **Edit Graph…**. 2. Click the **Sample Texture** card that reads the color and look at **Node Preview** under the material preview. 3. Click the **Mix** card, then the **UV U** card, and read **Min** and **Max** each time. 4. Disconnect one input of **Mix** with its input picker, read Node Preview, then connect it again with the same picker. 5. Turn on **Animate Materials**, click the **Time** card and watch for a few seconds. 6. Press Escape.
- Works: The Sample Texture square shows the arrow the same way up as on the belt; Mix shows the dark belt with the arrow over it; UV U is a dark-to-light ramp from left to right with **Min** near 0 and **Max** near 1. With an input disconnected, Node Preview names **Mix** and that input, and reconnecting brings the image back. With Animate Materials on, the Time square and its **Min** and **Max** keep changing.
- Fault: A square is blank, upside down or does not match what the belt shows in the Scene view, Min and Max do not match the image, the message names the wrong node, or the editor stalls while the preview updates.

### N3. Shaders — No human walkthrough of the Function card or Edit Function; only injected ui_drive input and in-process tests (3 min)
- Open: Belt Crossing, after N2. Needs an editor installed from main after P5B-199.
- Do: 1. Select **Westbound Conveyor**, choose **Edit Material…**, expand **Surface Shader** and choose **Edit Graph…**. Click the **Belt Scroll** card. 2. Choose **Edit Function…**. In the function, click the **Float** that multiplies **UV U** and type `6` in its value. Choose **Apply Function**. 3. Look at both conveyors in the Scene view. 4. Choose **Edit → Undo** once.
- Works: The card shows **File Belt Scroll** and a **Speed** input; Edit Function opens **Material Function · Belt Scroll** with its Inputs and Output beside the nodes. After Apply both belts show six stripes or arrows instead of four, and one Undo returns both belts and the file.
- Fault: Only one belt changes, Apply is refused without a reason, Undo restores one belt but not the other, or the editor stalls.

### N4. Shaders — No human walkthrough of the puddle, the cobbles or the Normals group; only injected ui_drive input and in-process tests (3 min)
- Open: Belt Crossing, after N3. Needs an editor installed from main after P5B-204.
- Do: 1. Look at **Puddle** on the Dispatch deck and **Cobbled Patch** on the island in the Scene view, from a low angle and from above. 2. Tick **Animate Materials** in **View Presets** and watch the puddle for 10 s. 3. Select **Puddle**, choose **Edit Material…**, expand **Surface Shader**, choose **Edit Graph…** and choose **Add Node…**. Find **Gradient Noise**, **Voronoi** and **Normal From Height** in the list, then press Escape twice.
- Works: The puddle shows soft ripples that catch the light and drift slowly; the cobbles look like rounded raised stones with darker mortar between them. The three nodes are listed with plain descriptions.
- Fault: The surfaces look flat, speckled, striped in a repeating grid or lit from the wrong side, the ripples jump instead of drifting, or a node is missing from the list.

### N5. Shaders — No human walkthrough of the Color parameter, nested functions or the outline scene (4 min)
- Open: Belt Crossing, after N4. Needs an editor installed from main after P5B-215.
- Do: 1. Select a **Freight Crate** at Receiving and choose **Edit Material…**. Under **Shader Parameters**, click the **paint** colour and pick another. Choose **Done**. 2. Look at the three crates, then press Ctrl+Z. 3. In **Assets**, open **Stripe Mask** and look at its nodes. 4. In a terminal: `cp -r ~/Projects/rot_engine/examples/content/screen-color ~/rot-hands-on/`. Open `outline.scene.json` from that copy, **Play**, watch for 5 s, then **Stop**.
- Works: The two Receiving crates change colour together and the Dispatch crate keeps its own; one Ctrl+Z restores them. Stripe Mask shows a **Belt Scroll** card inside it. In Play each object has a coloured outline that slowly brightens and dims, and the Next View button stays sharp and readable.
- Fault: All three crates change, the colour does not apply until reopening, the function file will not open, or the outline is missing, flickers or covers the button.

---

## Rows the owner cannot fully finish alone on this laptop

None is strictly impossible here, with these limits:

- **D2 (Harbor Bell looks)** asks for *creators* (plural) to judge. Your judgement
  is one creator's. A wider read needs other people.
- **B5 (the walk tutorial)** needs someone who has not used Rot before; you only watch.
- **G4 (framings 3 and 6)** is likewise a creator-taste call. One person's view
  is a first data point.
- **G7 (Networking)** can be done with the editor and a build on one machine.
  Joining from another computer (Address `0.0.0.0`, **F** to find over the LAN)
  needs a second machine, but the row does not ask for it.
- **G5, G6** gamepad halves need a physical controller; without one, only the
  keyboard and mouse halves are covered.
- **A7, A8** need an MCP-capable AI app installed and registered with `rot-mcp`.
- **D1, D3, D4, D5** need working audio output.
- **Two gamepads at once** (P5B-182; a `hardware` row, not counted above): with two
  controllers, open a copy of `examples/content/two-players`, press **Play** and check
  that each pad moves its own player and that unplugging one leaves the other in its slot.
- **I2 (rumble)** needs a controller that rumbles. Without one the row stays open;
  I1 can be done with the keyboard alone.
- **G8** needs Claude Code or Codex installed and signed in; **M1, N1** need an
  MCP app, as A7 does.
- **J1, L1** each leave one part of their row to an agent: an older editor
  refusing the new fields (J1) and timing the trail cost on a quiet machine (L1).

These five rows need another machine or other people, so they have no steps here:

- **Editor shell — "Popped-out Scene and Game views on Windows and X11, including the pointer lock"** (P5B-248). Needs a Windows PC or an X11 session: do T2 there.
- **Editor shell — "Pop Out on Windows and on X11, where the saved window position should be restored"** (P5B-200). Needs a Windows PC or an X11 session: do T1 there and check the window reopens at the same place.
- **Build and platforms — "Try the private editor on a second Ubuntu desktop with physical input and audio"** (P5A-LINUX-EDITOR). Needs a second Ubuntu machine.
- **AI workflow — "Signed-in native Windows Codex turn in the Agent dock with one-time approval and Undo"** (P5B-AGENT-WINDOWS-DOCK). Needs a Windows PC with Codex signed in.
- **AI workflow — "Have a creator take Basic 3D and Canopy through both workflows"** (P5B-AI-EXIT). Needs creators other than you; see the [creator trials](DIRECTION.md#what-to-try-with-creators).

## O. Camera Tools copy (`~/rot-hands-on/camera-tools`, open `click-and-track.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/camera-tools ~/rot-hands-on/`.

### O1. Cameras — Camera shake has not been felt by a person: strength units, quadratic decay and the comfort setting are the helper's choices (2 min)
- Open: the copy above. Press **Play** and click in the Game view.
- Do: **The picture shakes.** Left-click the ground, watch the "Cart" label, press Space several times, then press C and press Space again.
- Works: The marker lands under the pointer; the label stays over the cart; Space shakes the main picture briefly and it settles; after C, Space moves nothing.
- Fault: The marker lands elsewhere, the label drifts off the cart, the shake is too strong or too weak to be useful, it does not settle, or C does not turn it off.

### O2. Cameras — Nobody has laid out a Path by hand in the editor or watched a camera ride one in a running game; tests checked poses tick by tick and the sample's dolly camera (5 min)
- Open: the copy. Needs an editor installed from main after P5B-255.
- Do: 1. Select **Camera Rail** in the Hierarchy and find its red line through five points in the Scene view. 2. Select **Rail Point 3** and move it with the Move tool. 3. Duplicate **Rail Point 5** and move the copy further along; then drag it above **Rail Point 1** in the Hierarchy. Undo both. 4. On **Camera Rail**, untick **Smooth**, then tick **Closed**; set them back. 5. Press **Play** and watch the small view at the top left of the Game view as the cart moves. Press **Stop**.
- Works: The line follows a moved point at once and passes through every point. A new point lengthens the line; reordering a point reroutes it. Without **Smooth** the line is straight between points; **Closed** joins the ends. In Play the small view slides along the rail beside the cart, eases to a stop when the cart stops, and keeps looking at the cart.
- Fault: A line that lags behind its points or is hard to see against the ground, a camera that jumps along the rail, overshoots, jitters or leaves the line, or rows on the **Dolly** camera's card that do not make clear which is the path and which the target.

### O3. Cameras — Nobody has watched a camera frame a moving group or stop at a box by hand; checks are tests and captures (4 min)
- Open: the copy, `group-and-box.scene.json`; take a fresh copy if yours is older than P5B-262. Needs an editor installed from main after P5B-262.
- Do: 1. Select **Main Camera** and look at the box in the Scene view and at **Fit Group** and **Confine To** in its **Camera** card. Select **Pair** and look at its **Target Group** card. 2. Press **Play**, open the **Game** view and watch one whole walk, about 24 seconds, in the main view and in the small top view. Press **Stop**. 3. Clear **Fit Group** on **Main Camera** and play again. Undo. 4. Set **Confine To** to None and play again. Undo.
- Works: The view widens smoothly as the characters part and narrows as they meet, with Red, Blue and, while it is in the group, Green all in sight. The camera stops at the back of the box while they walk on, keeps looking at them, and leaves the face smoothly on the way back. The small view resizes to fit them too. Without **Fit Group** the characters leave the sides of the view; without **Confine To** the camera follows them past the box. After Stop, **Pair** is where it was.
- Fault: A view that pumps in and out or jumps when Green joins or leaves, a character cut off for more than a moment, a camera outside the box, a jerk where it meets or leaves the face, or the scene marked changed by playing.

### O4. Game UI — Nobody has looked at a clipped panel, or watched a bar or name follow a moving object, by hand: only tests, injected events and captures (5 min)
- Open: the copy, `click-and-track.scene.json`; take a fresh copy if yours is older than P5B-264. For step 3 also copy `examples/content/ui-layout` afresh. Needs an editor installed from main after P5B-264.
- Do: 1. Press **Play**, open the **Game** view and watch the word **Cart** as the cart and the camera move. Press **Stop**. 2. Select **Cart Label**. In its **Rect Transform** change the **Y** of **Follow Offset** to 3 and play again. Undo. Turn on **Edit Canvas** and look at the note beside the label. Turn it off. 3. Open the ui-layout copy's `window.scene.json` and look at the **Game** view. Press **Play** and click **More** on its visible part, then just outside the window where the rest of it would be. Press **Stop**, select **Window** and untick **Clip Children**. Undo.
- Works: The word stays over the cart with no lag or jitter, keeps its size, and goes when the cart is behind the camera. A larger **Y** lifts it. Edit Canvas shows it at its own place and says what it follows. The window cuts its heading, button and badge at its edge; only the visible part of the button answers. Without **Clip Children** they stick out.
- Fault: A label that trails or shakes, sits off to one side, or stays when the cart is behind you; anything drawn or clickable outside the window's edge; or the scene marked changed by playing.

## P. Nested Prefabs copy (`~/rot-hands-on/nested-prefabs`, open `market.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/nested-prefabs ~/rot-hands-on/`. Needs an editor installed from main after P5B-145.

### P1. Prefabs — Nobody has changed a value by hand and used Apply or Revert from the Overrides list (3 min)
- Open: the copy above. In the Hierarchy, expand the lone **Lantern** and select its **Flame**.
- Do: 1. Type a new **Scale** in the Inspector. 2. Look at the Flame's row in the Hierarchy and at **Overrides** in the Inspector. 3. Click **Revert**. 4. Change the Scale again, click **Apply All** and read the dialog, then **Cancel**.
- Works: The row gains **Changed** and the list shows "Flame · Scale"; **Revert** restores the value and the list reads **No overrides**; the dialog names the files that use the prefab; Undo steps back one action at a time.
- Fault: No mark or row appears, **Revert** leaves the value, the dialog lists no files, or one Undo steps back more or less than one action.
- Also covers (P5B-153): "Nobody has dragged an asset into the Scene view by hand or used Isolate Selection". While here (2 min, needs an editor from main after P5B-153): 1. Drag **Lantern.prefab** from Assets onto the stall's counter, then onto the ground, then into empty sky. 2. Select one **Market Stall** and choose **View Presets → Isolate Selection**, then **Exit Isolation**. Works: the lantern rests on whatever is under the pointer and each drop is one Undo step; only the stall is drawn while the **Isolation View** notice shows, and everything returns. Fault: a drop lands at the origin or sinks into a surface, or objects stay hidden after leaving.

### P2. Scene view — Nobody has dragged a vertex onto a vertex by hand; the drag is covered by in-process injected-event tests only (2 min)
- Open: the copy above. Needs an editor installed from main after P5B-187. Select one **Market Stall** in the Scene view.
- Do: 1. Choose **Tools → Snap Vertex to Vertex** in the viewport, or press **Shift+V**. 2. Move the pointer over the stall and watch for a handle on its nearest corner. 3. Drag that handle onto a corner of another object and release. 4. Press **Ctrl+Z**. 5. Arm it again and press **Escape**.
- Works: The handle follows the nearest vertex of the selection; on release the stall moves so the two corners meet exactly; one Undo puts it back; Escape leaves the mode. **V** alone still arms Snap Selection to Surface.
- Fault: No handle shows, the drag moves the camera or selects something else, the corners end apart, Undo takes more than one step, or the mode stays armed after Escape.

### P3. Prefabs — Nobody has changed a field or added or removed a component by hand in a variant or on a placed prefab, or used the new Overrides rows; checks were tests and injected events (4 min)
- Open: the copy above. Needs an editor installed from main after P5B-231. In the Hierarchy, select **Fire Brazier** and choose **Open Prefab** in the Inspector, then select **Fire**.
- Do: 1. Read **Overrides**. 2. Type `5` in the Point Light's **Range** and read the first row. 3. Click **Revert** on the *Particle System · Added* row, then press Ctrl+Z once. 4. Click **Revert** on the *Mesh Renderer · Removed* row, then Ctrl+Z once. 5. With **Fire** selected choose **Create** in the Hierarchy and try to add a child object. 6. Choose **Back to Scene** without saving. Select a **Market Stall**'s part in the scene, add any component from the **Component** menu and read **Overrides**.
- Works: The list reads *Fire · Point Light Range 3 → 8*, *Fire · Particle System · Added* and *Fire · Mesh Renderer · Removed*. After step 2 the first row ends in *→ 5*. Each Revert removes its row and the component goes or returns; one Ctrl+Z undoes each. The child object is refused with a message saying a Prefab Variant cannot add or remove child objects. On the placed stall the new component shows as an *Added* row.
- Fault: A row is missing or shows the wrong values, a Revert needs more than one Ctrl+Z, the child object is added, or the placed stall refuses the component.

### P4. Prefabs — Nobody has changed an instance's prefab, or applied a value to a chosen prefab, by hand; checks were tests and injected events (5 min)
- Open: the copy above; take a fresh copy if you have changed yours. Needs an editor installed from main after P5B-270.
- Do: 1. Expand the lone **Lantern**, select its **Flame** and type a new **Scale**. Select that **Lantern** again. 2. On its **Prefab** row open the arrow and pick **Assets/Brazier.prefab**. Read the dialog, then click **Change Prefab**. Press Ctrl+Z once. 3. Under **Blue Stall** expand **Lantern**, select **Flame** and type a new Scale. Click **Apply Scale** and read the menu, then choose **Market Stall**. Look at the other stalls. Press Ctrl+Z once.
- Works: The dialog says Lantern becomes Brazier and that the Flame's Scale is dropped. The brazier stands where the lantern stood, and one Undo brings the lantern back with your Scale. The menu offers Lantern, Market Stall and Blue Stall with how many prefabs and copies each reaches. Choosing Market Stall changes the flame in every stall but not in the lone Lantern, and one Undo restores them all.
- Fault: Something lost that the dialog did not name, an instance that moves or turns, a stall that does not follow, or an Undo that takes more than one step or leaves a file changed.

### P5. Prefabs — Nobody has added or removed a child object on a placed prefab by hand (6 min)
- Open: the copy, copied again, with an editor installed from main after P5B-281.
- Do: 1. Drag **Lantern.prefab** from Assets onto **Bowl** under **Brazier** in the Hierarchy. Select **Brazier** and read **Overrides**. 2. Delete **Counter** under the first **Market Stall**. Select that stall, press **Revert** beside **Counter · Removed**, then press Ctrl+Z. 3. Select **Brazier** and press **Apply** beside **Lantern · Added**. Look at **Fire Brazier**, then press Ctrl+Z. 4. Delete **Bowl** and read the Console. Press Ctrl+Z. 5. Try to drag **Awning** out of a stall and read the message. 6. Save, close and open the scene again.
- Works: The new Lantern's row says *Prefab · Added*, and the stall's says *Prefab · Changed*. Each delete, Revert and Apply is one step. After Apply the Fire Brazier has a lantern too, and one Ctrl+Z takes both back. The Console says which added object went with the Bowl. After opening again the changes are still there and still listed.
- Fault: A lantern you added is gone without a word, you cannot tell an added object from the prefab's own, Apply changes something you did not expect, or the message about moving a part does not say what to do instead.

## Q. Graphics Settings copy (`~/rot-hands-on/graphics-settings`, open `settings.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/graphics-settings ~/rot-hands-on/`. Needs an editor installed from main after P5B-148.

### Q1. Build and platforms — Nobody has switched window mode, size or vertical sync on a real desktop (4 min)
- Open: the copy above. Choose **File → Build and Run**.
- Do: **The game's window changes size and fills the screen; your display mode is not changed.** 1. Click **Smaller**, then **Larger**. 2. Click the window mode button to go Borderless, then back. 3. Toggle vertical sync. 4. Close the game and run the build again.
- Works: The window takes each size; Borderless fills the screen and the status line says Borderless; the second start comes up with the mode, size and vertical sync you left.
- Fault: A size is not applied, the status line still says Windowed while the window fills the screen, the game state resets on a switch, or the second start ignores the choice.

### Q2. Post-processing — TAA judged by eye in a running game: ghosting on fast turns, sub-pixel detail fading while panning, and the softness of moving edges (3 min)
- Open: the copy above. Needs an editor installed from main after P5B-201.
- Do: 1. **Play** and click **Anti-Aliasing** until its label reads TAA, then wait two seconds. 2. Click it to FXAA, then back to TAA, comparing the thin fence posts each time. 3. **Stop**. In the Chase Camera copy (`chase-camera`), choose **Edit → Scene Display → Post-Processing**, set **Anti-Aliasing** to TAA, **Play** and drive with fast turns for 20 s, then **Stop** and **Edit → Undo**.
- Works: Still, TAA's post edges are smoother than FXAA's and settle within a second. On fast turns the image stays clear: no double edges or smears trailing behind posts and walls, and thin details do not vanish while the view pans. An object moving past a still camera may leave a short trail; that is a known gap (P5B-203 works on it).
- Fault: Edges shimmer or crawl after the image settles, turns leave ghost copies, the picture looks blurred overall, or thin details disappear while moving.

## R. Button Counter copy (`~/rot-hands-on/button-counter`, open `counter.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/button-counter ~/rot-hands-on/`. Needs an editor installed from main after P5B-189.

### R1. Visual scripting — Whether Function Input, Inputs and Add Input read clearly beside Input Action in the Visual Script dialog; a wording judgement for a person (2 min)
- Open: the copy above. In Assets, select **Counter.vscript** and choose **Edit Visual Script…** in the Inspector.
- Do: 1. Open **Functions** and read `show_presses`: its **Inputs** row, **Add Input**, and the `count` value in **Set Scale**. 2. Open a value's **⌄** menu inside the function and find **Function Input**. 3. Open **Events → On Button Pressed** and compare its **Input Action** field with the **Run Function** rows. 4. **Cancel**.
- Works: You can tell at a glance that an input of a function is not an Input Action, and which value each **Run Function** row sets.
- Fault: The two uses of "input" read as the same thing, or a row leaves you unsure what it sets. Say which wording you would rather see.

### R2. Scenes and game flow — The group foldout and on_carry were checked with injected events and tests, not by a person in the editor (3 min)
- Open: the copy above, `counter.scene.json`. Needs an editor installed from main after P5B-217.
- Do: 1. Select **Marker**. Under **Script**, open the **rise** foldout and drag **step** from 0.5 to 1. 2. Press Ctrl+Z once, then Ctrl+Shift+Z. 3. **Play**, open the **Console**, and press Space three times, a second apart. Wait for the Tally scene. 4. **Stop**.
- Works: **rise** opens to two sliders, **step** and **most**. One Ctrl+Z puts **step** back to 0.5 and redo returns it to 1. In Play the Marker rises a whole unit a press, and after Tally loads the Console says `Marker kept at` its height `after 3 rises`.
- Fault: The foldout shows no fields or will not open, one drag takes several undos, or the Console line is missing or says 0 rises.

## S. Script Layout copy (`~/rot-hands-on/script-layout`, open `drones.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/script-layout ~/rot-hands-on/`. Needs an editor installed from main after P5B-190.

### S1. Inspector — Script layout groups and conditions not tried by a human or with a real AI client; unit-rig events and one ui_drive run only (3 min)
- Open: the copy above. Select **Walker** and find its **Script** section in the Inspector.
- Do: 1. Rest the pointer on `speed` under **Motion** and read the tip. 2. Click the **Debug** heading to open it, then Tab to it and press Space to fold it. 3. Set `mode` to **fly**. 4. Press **Ctrl+Z**. 5. Select **Flyer**.
- Works: The tip reads "Metres per second."; **Debug** opens and folds without marking the scene changed; **Flying** appears as soon as `mode` is fly and goes again on Undo; **Flyer** shows **Flying** with three sliders.
- Fault: No tip shows, folding a heading marks the scene changed, **Flying** stays hidden or shows a frame late in a way you notice, or Undo takes more than one step.
- Also covers (P5B-190): "Script layout tooltips shown only to a pointer hover in a unit rig; not seen in a window and not shown on keyboard focus". Step 1 is that check; a tip does not show on keyboard focus, which is recorded.

### S2. Inspector — Shared script and Camera fields were checked with tests and ui_drive.py screenshots, not by a person in the editor (3 min)
- Open: the same copy. Needs an editor installed from main after P5B-221.
- Do: 1. Click **Walker**, then Ctrl+click **Flyer**. Read the **Script** section. 2. Type 3 into `speed` and press Enter. 3. Click **Walker** alone, then **Flyer** alone, and read `speed` on each. 4. Press **Ctrl+Z** once and check both again. 5. Select both again, type 500 into `speed` and press Enter.
- Works: With both selected the Script section lists the script's values once; `mode` and `label` read **Mixed** and `speed` shows the value both share. After step 2 each drone shows `speed` 3 and keeps its own `mode` and `label`. One Ctrl+Z puts both back. A number outside the field's range is refused with a note that names the range.
- Fault: Only **Enable Script** shows, an edit changes one drone or changes `mode` or `label`, Undo takes two steps, or an out-of-range number is accepted or refused without saying why.

### S3. Extensibility — Nobody has written a draw function by hand or judged whether lines, rectangles, circles and text are enough for a real tool (5 min)
- Open: the same copy, copied again from main after P5B-241 (it gained `Editor/drone_path.lua`), with an editor installed from that main.
- Do: 1. Select **Walker**. Under **Motion** read the note, find `speed` and `distance` on one line, and look at the **Drone Path** box under the fields. 2. Change `distance` and watch the box. 3. Select **Flyer**, open **Debug** and try to type in `label`. 4. Open `Editor/drone_path.lua` in a text editor and read its `draw` function. 5. In the Rot Yard copy (section C) choose **Window → Script Panels**, pick **Scene Report** and press **Refresh**.
- Works: The note reads as plain text above the two fields. The path in the box grows and shrinks with `distance`, and Flyer's path is drawn raised. `label` is greyed and takes no typing. In Rot Yard two bars appear above the report after **Refresh**.
- Fault: The box is empty or does not follow the value, `label` can be edited, the two fields on one line are too narrow to use, or the bars are missing. Say also whether lines, rectangles, circles and text would be enough for a tool you would want to write, and whether a drawing needs to take clicks.

## T. Pop Out (any copy, for example `~/rot-hands-on/belt-crossing`)

### T1. Editor shell — A person must try Pop Out in a real window: move it to another monitor, edit, Ctrl+Z, close it to dock back, and restart to see it reopen (5 min)
- Open: any copy. Needs an editor installed from main after P5B-200.
- Do: **This opens a second editor window on your desktop.** 1. Right-click the **Inspector** tab and choose **Pop Out**. 2. Move the new window, to another monitor if you have one. 3. Select an object in **Hierarchy**, then in the popped-out Inspector change **Position X** and press Ctrl+Z with that window focused. 4. Close the popped-out window. 5. Pop the Inspector out again, quit the editor and start it again on the same project. 6. Right-click the **Agent** tab.
- Works: The window is titled with Inspector and the project; edits there change the scene and Ctrl+Z undoes them; closing it puts the Inspector back where it was; after a restart it opens in its own window again. On Agent, **Pop Out** is greyed out. On Wayland the window opens where the desktop places it.
- Fault: The window is blank or does not respond, keys go to the main window, closing it loses the Inspector or an edit, or it does not come back after a restart.

### T2. Editor shell — Nobody has worked in a popped-out Scene or Game view in a real window or on a second monitor (6 min)
- Open: any copy with something to play, for example `~/rot-hands-on/belt-crossing`. Needs an editor installed from main after P5B-248.
- Do: **This opens two more editor windows on your desktop.** 1. Right-click the **Scene** tab and choose **Pop Out**; move the window, to another monitor if you have one. 2. In it, orbit and fly, click an object, drag its gizmo and press Ctrl+Z, then drag a model from **Assets** in the main window onto it. 3. Pop the **Game** tab out the same way and press **Play**. Play with the keyboard and mouse in the Game window; if the game locks the pointer, check it is held there. 4. Press **Stop**, close both windows, then pop both out again, quit and restart the editor.
- Works: Both views draw sharply at their window's size and respond as they do docked. Shortcuts act on the window you are in. The dropped model lands in the scene. The pointer is released on Stop. Closing a window docks the view where it was, and after a restart both open in their own windows.
- Fault: A blank, stretched or blurred view; a flicker when popping out that lasts more than a moment; keys or the pointer going to the wrong window; a drop that lands somewhere else or not at all; a pointer that stays locked; or a view lost on close or restart.

## U. Beacon Workshop copy (`~/rot-hands-on/beacon-workshop`, open `workshop.scene.json`)

### U1. Lighting and shadows — Nobody has judged a per-texel bake of a room by eye for seams, light leaks under walls or blockiness; the probes compare pixels only (6 min)
- Open: the copy. Needs an editor installed from main after P5B-247.
- Do: 1. Look at the room in the Scene view from close up: the corners, where each wall meets the floor, the underside of the window divider, the shadow edges on the floor and the floor beside the furnace window. Under **Tools**, read **Texels per Metre** and the size line beside it. 2. Enable **Panel Shutter** and read the Scene view. 3. Choose **Tools → Bake Lighting** and wait for it to finish, then **Tools → Bake All Light Probes**. 4. Compare the room, then choose **Edit → Undo** until the shutter is disabled and the stored lighting is back. 5. **Play** and roll the cart into the kiln room.
- Works: Corners and the faces against the floor are darker than open faces, and fittings near the furnace window pick up its amber. With the shutter enabled the Scene view says *Baked lighting: Out of date*; after baking the amber is gone. Undo brings the stored lighting back. In Play the room looks as it did in the Scene view and the cart's light matches the room around it.
- Fault: A dark or bright line where two pieces meet or along the edge of a face, light showing under a wall, shadow edges that look like stair steps at the default density, the room looks blotchy or striped, a wall is black or glows, the out-of-date notice does not appear or does not clear, Undo does not restore the lighting, or Play looks different from the Scene view.

### U2. Lighting and shadows — Nobody has watched the cart warm and dim across the Beacon Workshop kiln room by eye (4 min)
- Open: the copy, copied again from main after P5B-229 (the sample gained **Kiln Light Probe Volume**), with an editor installed from that main. Use the **Game** tab.
- Do: 1. Select **Beacon Cart** and set Position X to `-3.8`, `1.2`, `3.6` and `5.4` in turn (yard, doorway, furnace, east wall), looking at the cart each time. 2. Press **Play** and drive the cart from the yard to the east wall with A and D, then stop. 3. Select **Kiln Light Probe Volume**, read its card, hover its controls, and choose **Bake from Scene**. 4. Press Ctrl+Z.
- Works: The cart's shaded side picks up the room's warm colour near the furnace and loses it toward the yard, changing smoothly with no jump as it moves. The card reads **Baked** before and after; the bake shows progress with **Cancel** and is one Ctrl+Z. Every control has a tip.
- Fault: The light on the cart jumps at a position, the cart goes black or glows, the card says the file is missing or damaged, or the bake needs more than one Ctrl+Z. The driven screenshots showed only a slight change, because the sun lights the cart directly: say whether you can see the change at all, and whether the sample needs a darker room to show it.

### U3. Lighting and shadows — Nobody has limited a light to a layer and looked at the result by hand (3 min)
- Open: in a terminal `cp -r ~/Projects/rot_engine/examples/content/camera-looks ~/rot-hands-on/`, then open `split.scene.json`. Needs an editor installed from main after P5B-269.
- Do: 1. Press **Play** and look at the left side of the green block, then at the floor beside it. Press **Stop**. 2. Select **Rim Light** and tick **Default** under **Affects Layers**. Look at the floor between the red and green blocks. 3. Undo. 4. Select **Sun** and untick **Marker**. Undo.
- Works: At first the pale light reaches only the green block. With Default ticked a pool of light appears on the floor, and Undo takes it away. With Marker off for the Sun, the green block goes dark and its shadow leaves the floor.
- Fault: Light on the floor before you tick Default, a green block that stays sunlit or keeps its shadow in step 4, or a change that shows only after something else moves. Thin dark stripes on the blocks' sides are known.

## V. Retarget copy (`~/rot-hands-on/retarget`, open `retarget.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/retarget ~/Projects/rot_engine/examples/content/root-motion ~/rot-hands-on/`.

### V1. Animation — Nobody has picked a Humanoid bone by hand, used Reset to Automatic or watched the climb sample; driven screenshots and in-process tests only (4 min)
- Open: the copy. Needs an editor installed from main after P5B-216.
- Do: 1. In **Assets**, select **Mannequin.glb**. In the Inspector open **Humanoid** and, beside **Neck**, pick **None**. 2. Read the **Neck** row and the **Copies** line, then **Play** for 3 s and **Stop**. 3. Press Ctrl+Z once and read the **Neck** row again. 4. Open **Left Fingers** and read the rows. 5. Open `climb.scene.json` from the `root-motion` copy, **Play**, watch for 5 s, then **Stop**.
- Works: After the pick the row reads **None**, **Reset to Automatic** can be chosen, **Copies** still lists Run and Wave, and the Mannequin still runs in Play. One Ctrl+Z puts **neck_01** back. The finger rows name a node for the thumb and index bones and **None** for the others. In the climb scene the walker rises onto the ledge and stands on it.
- Fault: The pick does not show, the copies vanish, Ctrl+Z needs more than one press, a finger row names the wrong hand, or the walker sinks through the ledge, floats above it or keeps climbing.

## W. Save Objects copy (`~/rot-hands-on/save-objects`, open `crates.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/save-objects ~/rot-hands-on/`.

### W1. Save data — The Save Objects sample was checked with tests and injected input screenshots, not played by a person (3 min)
- Open: the copy. Needs an editor installed from main after P5B-225.
- Do: 1. **Play**, click **Game**, and choose **Load**. 2. Choose **Throw**, wait for the crates to settle, then choose **Save**. 3. Choose **Throw** again, wait, then choose **Load**. 4. **Stop**, **Play** again and choose **Load**.
- Works: The first Load reads *Nothing saved yet*. Save reads *Saved 8 objects*. After the second Throw, Load puts every crate back where it lay at the save, and the ball returns to where it lay. One yellow Marker stays at the bottom left (partly behind **Throw**). After the restart the stack stands, and Load knocks it over as it was saved, with the ball among the crates.
- Fault: A crate comes back somewhere else or jumps after the Load, a Marker is left over or missing, the first Load changes something, or nothing is restored after the restart. If the first Load reads *Loaded the save*, an earlier run's save is still there: choose **Edit → Clear Play Save Data** and start again.

### W2. Save data — Nobody has upgraded an old save, edited one, or played with a large save by hand (6 min)
- Open: Save Objects copy, after W1. Needs an editor installed from main after P5B-266.
- Do: 1. In the **Assets** pane create a Lua script, put this in it and attach it to **Ground**:
  `return { on_start = function(t, p, host) host.save.on_upgrade(function(slot, from) host.log("upgrade " .. slot .. " from " .. from) end) host.log("runs " .. host.save.get("runs", 0)) host.save.set("runs", host.save.get("runs", 0) + 1) end, on_save_edited = function(slot, host) host.log("edited " .. slot) end }`
  2. **Play**, then **Stop**, twice. 3. In **Edit → Project Settings… → Player** set **Save Version** to 2 and tick **Notice Edited Saves**. Play and stop twice more. 4. In a text editor open `.rot-cache/play-saves/default.json` in the copy, change the number after `runs` and save. Play and stop twice.
- Works: The Console counts runs up from 0. After step 3 the first Play logs *upgrade default from 1* once and keeps counting; the second does not. After step 4 the first Play logs *edited default* once and counts from your number; the second does not.
- Fault: The count starts again at 0, the upgrade runs twice or never, an edit goes unnoticed or is reported without one, or Stop hangs.

## X. Additive Scenes copy (`~/rot-hands-on/additive-scenes`, open `hub.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/additive-scenes ~/rot-hands-on/`.

### X1. Hierarchy — Nobody has watched runtime rows appear, select and go by hand; tests and ui_drive.py used injected events (3 min)
- Open: the copy. Needs an editor installed from main after P5B-226.
- Do: 1. **Play** and watch the Hierarchy while the Courier reaches the green **Garden Door**. 2. Click **Garden Lawn** in the Hierarchy and read the Inspector; press F2, then Delete. 3. Type `Planter` in **Search Hierarchy**, then clear it. 4. Keep watching until the Courier reaches the **Workshop Door**, then **Stop**.
- Works: At the Garden Door a **garden** row appears at the end of the list with its objects beneath it, in italics with **Runtime** beside each. The Inspector shows the lawn's components greyed out, with **Runtime** beside the name. F2 and Delete change nothing and the status bar says *The game created this object. Stop Play to change the scene.* Search finds **Planter**. At the Workshop Door the garden rows go, the selection clears and workshop rows appear. After Stop only the hub's own objects are listed, and Console lines name objects such as *[Planter]*.
- Fault: No rows appear, a row stays after its object is gone, a runtime object can be renamed or deleted, the Inspector is empty or shows an error, or a Console line shows an id such as `prefab-…` where a name should be.

## Y. Visual Script copy (`~/rot-hands-on/visual-script`, open `gate-and-fan.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/visual-script ~/rot-hands-on/`.

### Y1. Visual scripting — Nobody has picked the new Set Component Property and Component Property fields by hand in the editor; only tests and injected input (3 min)
- Open: the copy. Needs an editor installed from main after P5B-232. In Assets, select **Lantern.vscript** and choose **Edit Visual Script…** in the Inspector.
- Do: 1. Under **Events → On Start**, open **Component** on the second **Set Component Property** card, type `cam` in its search box and pick **Camera**. 2. Open **Property** and read the list; hover one entry. 3. Set **Component** back to **Light** and **Property** to **Intensity**, type `20` as the value and choose **Save**. 4. Change the value to `2`, **Save**, then **Play** for 3 s and **Stop**.
- Works: The Component list narrows as you type and closes on a choice. The Property list shows each field with its range (for example *Intensity 0..16*) and a hover tip naming its value kind. Saving `20` is refused with a message that says *Light Intensity takes 0..16; 20 is outside it*. With `2` it saves, and in Play the Lantern's light changes after about 1.5 s while the Level slider fills.
- Fault: A list stays open or shows fields of the wrong component, the range is missing, `20` saves, the refusal does not name the property, or nothing changes in Play.

### Y2. Visual scripting — Nobody has called a Lua function from a Visual Script or stopped on an action by hand (6 min)
- Open: the copy, copied again from main after P5B-279 (its Lantern gained **Lantern Oil.lua**), with an editor installed from that main. In Assets, select **Lantern.vscript** and choose **Edit Visual Script…** in the Inspector.
- Do: 1. Find **Call Script Function** under **On Start**. Read its Target, Function, Argument 1 and Result. Click the circle left of its name, then **Cancel**. 2. Press **Play** and wait 2 s. 3. When it stops, read **Variables** and **Event Values** at the top. Press F11, then Shift+F11, then F10 twice, then F5. **Stop**. 4. Open the dialog again. Move the action up by one from its menu, press **Save** and look where the circle is. Click the circle to clear it. 5. Type a function name that does not exist, **Save**, **Play** for 3 s and read the Console. **Stop**, then put `burn_oil` back and **Save**.
- Works: Play stops with the action outlined and `oil` at 0. F11 shows the line of the Lua function, Shift+F11 comes back, and F10 goes to the next action with `oil` at 90. The circle moves with its action. A wrong name gives one warning that names the action, and the rest of the event still runs.
- Fault: The stop is easy to miss, a step lands somewhere you did not expect, the keys act on the scene behind the dialog, or you cannot tell which object the stop is on.

## Z. Decals copy (`~/rot-hands-on/decals`, open `crack-and-puddle.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/decals ~/rot-hands-on/`.

### Z1. Materials — Nobody has judged the dented crack and wet patch decals in the decals sample by eye; only probes and screenshots were read (3 min)
- Open: the copy. Needs an editor installed from main after P5B-227. Open the **Game** tab.
- Do: 1. Look at the crack and the wet patch. 2. Select **Dented Crack** and set **Normal Strength** to `0`, then back to `1.5`. 3. Select **Wet Patch** and set **Roughness** to `0.9`, then back to `0.1`. 4. Open **Normal Map** on the crack and pick **crack.png**, read the note, then press Ctrl+Z.
- Works (look): With strength 1.5 the crack reads as a groove, lit on one wall and shaded on the other; at 0 it looks printed on. At roughness 0.1 the patch shows the sun as a bright highlight and looks wet; at 0.9 the highlight goes. Picking a colour texture shows *Import this texture as Linear data to use it as a normal map.* Each change is one Ctrl+Z.
- Fault: The groove looks raised or lit from the wrong side, the highlight does not move with the value, the note is missing, or a change needs more than one Ctrl+Z. Say also whether the faint blue rim on the crack's walls bothers you: it is a known flaw.

### Z2. Assets and import — Nobody has labelled assets or changed the settings of several at once by hand; the tests and screenshots use injected events (4 min)
- Open: the copy above. Needs an editor installed from main after P5B-271.
- Do: 1. In **Assets** click one texture. In the Inspector type `wall` in **Add Label** and press Enter. 2. Type `label:wall` in **Search Assets**, clear it, then pick **wall** in the **Label** filter and set it back to **All Labels**. 3. Click one texture, then hold Ctrl and click two more. Choose a **Max Size** and watch the status bar. Press Ctrl+Z. 4. With the three still selected press Delete.
- Works: Both searches show only the labelled texture. The Inspector says how many are selected and shows **Mixed** where they differ. The new size reaches all three, and one Undo puts each back to its own value. Delete removes nothing and says to select one.
- Fault: A click that loses the selection when it should not, a file left out of the change, an Undo that needs several steps, or anything deleted.

### Z3. Assets and import — Nobody has used the asset keys, the dialogs or the Build chords with a real keyboard in a window (5 min)
- Open: the same copy, with an editor installed from main after P5B-322.
- Do: 1. Select an object in the **Hierarchy**, then click **arrow.png** in **Assets**. Press F2, then Escape. Press F2 again, type `pointer` and press Enter. 2. Press Ctrl+D. 3. Press Tab until another file is outlined and press Delete. Read the file name, press Escape, and press Delete again. Press Tab to **Move to Trash** and Enter. 4. Click the object in the **Hierarchy**, press Ctrl+D, then Ctrl+Z. 5. Press Tab to a checkbox in the **Inspector** and press Ctrl+Shift+E, then Escape. Bind a key to Build and Run in **Help → Keyboard Shortcuts…** and try it from the same checkbox.
- Works: Steps 1 to 3 change only the files, and the object stays as it was. Each dialog names the file you meant, and the outline comes back after Escape. The object keys work again in step 4. Each build key opens its dialog once, or first asks to save.
- Fault: An object is renamed, copied or deleted in steps 1 to 3, a dialog names another file, the outline is lost or hard to see, or a key does nothing.

## AA. Kept Music copy (`~/rot-hands-on/kept-music`, open `first.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/kept-music ~/rot-hands-on/`.

### AA1. Audio — Nobody has listened to the kept music across a scene change; the Kept Music sample was checked by offline renders and voice positions only (3 min)
- Open: the copy. Needs an editor installed from main after P5B-236, and speakers or headphones.
- Do: 1. In the **Game** tab switch **Mute Audio** off. 2. Press **Play** and listen for a few seconds: a low tone and a higher hum. 3. Click **Next Scene** (or press N). 4. Listen, then click **Back**. 5. Go back and forth a few more times, then press Stop.
- Works (listen): The low tone goes on unbroken through each change: no click, gap or restart. The higher hum stops in the Second Room and starts again in the First Room. Stop silences everything.
- Fault: The tone clicks, drops out, restarts or doubles at a change, the hum carries into the Second Room, or sound goes on after Stop.

## AB. Runner Wave copy (`~/rot-hands-on/runner-wave`, open `run-and-wave.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/runner-wave ~/rot-hands-on/`.

### AB1. Animation — Nobody has dragged states or transitions by hand in the Animator graph; tests and ui_drive sent injected pointer events (4 min)
- Open: the copy. Needs an editor installed from main after P5B-234.
- Do: 1. Select **Runner** and click **Edit Graph…** beside Entry State in the Animator. 2. Drag the **Wave** box somewhere else. 3. Right-click empty graph space and choose **Add State**. 4. Drag from the edge of **Run** to the new box. 5. Click the new arrow and press Delete, then click the new box and press Delete. 6. Press Ctrl+Z four times. 7. Press **Play** and click **Wave** in the Game view.
- Works: The box follows the pointer and stays where dropped. The drag from Run's edge draws an arrow to the new box, and the Inspector's transition list gains the same row. Each Ctrl+Z undoes one whole edit: the box returns, the arrow returns, the arrow goes, the state goes. In Play the running state is lit and the arrow fills while it cross-fades; the graph cannot be edited.
- Fault: A drag moves the view instead of the box, an arrow lands on the wrong box, one edit needs more than one Ctrl+Z, the Inspector list and the graph disagree, or nothing lights in Play. Say also whether boxes and arrows are easy to hit and whether the layout reads well.

## AC. Timeline Files copy (`~/rot-hands-on/timeline-files`, open `yard.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/timeline-files ~/rot-hands-on/`.

### AC1. Timeline and cinematics — Nobody has dragged a Timeline file's keys in the Timeline pane by hand or watched a second open scene pick up the change (4 min)
- Open: the copy. Needs an editor installed from main after P5B-230.
- Do: 1. Select **Director** and choose **Open in Timeline** on its Timeline card; read the pane's header. 2. Drag the **Gate** row's key at 2.5 s to about 3 s and release. 3. Press Ctrl+Z, then Ctrl+Shift+Z. 4. Press **Record**, move **Gate** with the gizmo, and press Ctrl+Z once. 5. Open `dock.scene.json` (File → Open Scene), select its **Director** and choose **Open in Timeline**.
- Works: The header reads **Timeline File Gate · 2 scenes play it** with a Duration. The key follows the pointer and stays where dropped; the scene is not marked changed. One Ctrl+Z puts the key back and the redo moves it again. One Ctrl+Z after the recorded move undoes both the move and its key. In the dock scene the **Hatch** row shows the key where the yard left it.
- Fault: The pane says the file cannot be edited, the key snaps back, an edit needs more than one Ctrl+Z, the yard scene is marked changed by a key drag, or the dock scene shows the old key time. Say also whether the header makes it clear enough that the edit changes every scene that plays the file.

## AD. Modular Kit copy (`~/rot-hands-on/modular-kit`, open `kit.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/modular-kit ~/rot-hands-on/`.

### AD1. Rendering at scale — Nobody has walked a level of imported wall pieces looking for objects that vanish wrongly with occlusion on (5 min)
- Open: the copy. Needs an editor installed from main after P5B-243.
- Do: 1. In the Scene view, fly slowly through the rooms and around the outside of the walls, looking through each doorway and past each wall end as you go. 2. Stop with a wall edge in the middle of the view and move sideways a little at a time. 3. Press **Play** and walk the same route in the Game view. 4. Close the editor, start it again from a terminal with `ROT_DISABLE_OCCLUSION=1` set, and repeat one pass.
- Works: Nothing that should be in view is ever missing: no object pops in late at a doorway, at a wall's edge, or where two wall pieces meet. The second run, with occlusion off, looks the same as the first.
- Fault: An object, or part of the level, is missing for a moment and appears as you move; say where you stood and what was missing. A difference between the two runs is a fault even if it is brief.

## AE. Guard Patrol copy (`~/rot-hands-on/guard-patrol`, open `guard-patrol-tree.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/guard-patrol ~/rot-hands-on/`.

### AE1. Navigation and AI — Nobody has dragged nodes by hand in the behaviour tree graph or written a Script Task by hand (6 min)
- Open: the copy. Needs an editor installed from main after P5B-246.
- Do: 1. Select **Guard** and click **Edit Graph…** on its Behavior Tree card, then **Frame All**. 2. Drag from the pin under the right-hand **Sequence** to empty space and choose **Wait**. 3. Drag the new box onto the left-hand **Sequence**, then press Ctrl+Z twice. 4. Add a **Script Task** the same way, type `count_round` in **Function**, then select it and press Delete. 5. Press **Play** and watch the graph and the **rounds** value in the Inspector for 25 seconds.
- Works: Each drag does what you meant, and the Inspector's list shows the same tree. Each Ctrl+Z takes back one edit. In Play the running box is lit with the path to it marked, it moves as the guard patrols and chases, and **rounds** reaches 1 after about 20 seconds.
- Fault: A box lands somewhere you did not drop it, a drag is hard to start or finish, the graph and the list disagree, the lit box lags behind what the guard is doing, or boxes are too small to read at the default zoom.

### AE2. Navigation and AI — Nobody has watched a guard see by its cone, go to a noise or pick a spot by hand; tests, headless runs and injected-event captures only (5 min)
- Open: in a terminal `cp -r ~/Projects/rot_engine/examples/content/guard-senses ~/rot-hands-on/`, then open `guard-senses.scene.json`. Needs an editor installed from main after P5B-267.
- Do: 1. Select **Guard** and find its cone in the Scene view. 2. Press **Play** and watch for 20 seconds: a red tile clatters at 6 s with an orange sphere and no sound. 3. Select **Visitor** and look at the marks around it as the guard moves. Press **Stop**. 4. In the guard's Behavior Tree set **Can See**'s **Angle** to 90 and play again. Undo.
- Works: The cone points the way the guard faces. It walks to the tile after the clatter, sees the visitor at about 9 s, chases it and loses it behind the wall. The visitor's green mark is a place the wall hides, and it goes there. With 90 the guard never sees the visitor.
- Fault: A cone that points away from the guard's front, a guard that notices something behind it or through the wall, one that ignores the clatter, or a visitor that hides in plain view or cannot decide.

## AF. Screen Color copy (`~/rot-hands-on/screen-color`, open `depth.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/screen-color ~/rot-hands-on/`.

### AF1. Shaders — Nobody has written a depth-reading Screen Color Shader by hand or judged a camera's or volume's own shader by eye (5 min)
- Open: the copy. Needs an editor installed from main after P5B-238.
- Do: 1. Press **Play** and look at both halves of the Game view, then **Stop**. 2. Select **Outline Camera**. In the Inspector open **Camera → Post-Processing (Own) → Screen Color Shader**. 3. In **WGSL Source** change a colour or a distance by hand and choose **Compile and Apply**, then press **Play** again. 4. Stop, delete a `;` and apply. 5. Choose **Edit → Undo** twice.
- Works: In Play the left half fades the far pillars into haze by distance and the right half draws outlines and height bands; neither half shows the other's effect. Your change shows in the right half only. The bad edit is refused with a line and column and the last look stays. Each Undo takes back one apply.
- Fault: Haze or outlines that swim, flicker or sit a pixel off the objects' edges; a seam where the two halves meet; an effect on the wrong half; or an error message that does not help you find the mistake.

## AG. Force Volumes copy (`~/rot-hands-on/force-volumes`, open `fan-and-updraft.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/force-volumes ~/rot-hands-on/`.

### AG1. Physics — Nobody has placed a Force Volume by hand or judged how the sample's fan, updraft or slow patch feel in Play (5 min)
- Open: the copy. Needs an editor installed from main after P5B-250.
- Do: 1. Press **Play** and watch the blue ball over the vent and the red ball in the slow patch. 2. Click in the Game view and press F; watch the crate. Press **Stop**. 3. Select **Updraft** and look at its box and arrow in the Scene view. In the Inspector's **Force Volume** card, halve the upward **Force** and play again. 4. Stop. Choose **Component → Add Component**, add a **Force Volume** to a new empty object, move it over the crate's path and set a sideways **Force**; play once more.
- Works: The blue ball hovers and settles without bouncing forever; the red ball sinks slowly and never shoots back up. With the fan on the crate slides past the white mark. With half the force the ball rests lower or drops. Your own volume pushes the crate the way its arrow points.
- Fault: A body jitters, is flung out, or keeps speeding up inside a volume; the arrow points one way and the push goes another; the fields are hard to understand from their labels and tips; or the box is hard to place in the Scene view.

## AH. Two Bone IK copy (`~/rot-hands-on/two-bone-ik`, open `look-and-stand.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/two-bone-ik ~/rot-hands-on/`.

### AH1. Animation — Nobody has watched a head follow a target or feet settle on a step and a slope by eye (4 min)
- Open: the copy. Needs an editor installed from main after P5B-252.
- Do: 1. Select **Head** in the Hierarchy and look at the limit lines round it in the Scene view. 2. Press **Play** and watch the head as the ball moves from side to side. 3. Look at the feet: the left one is over **Step** and the right one over **Ramp**. 4. Press **Stop**. Select **LeftFoot**, untick **Stick to Ground** in its **Two Bone IK** card and play again. 5. Stop, and in the **Look At** card lower **Turn Speed** to 60 and play once more.
- Works: The head turns smoothly toward the ball and stops at the ends of its limits without snapping or flipping; the neck turns a little with it. The left foot rests on the step and the right foot tilts to the slope, with the hips lowered so both reach. With **Stick to Ground** off that foot hangs where it was posed. At the lower speed the head lags behind the ball.
- Fault: A head that snaps, shakes or turns the wrong way; a foot that sinks into the ground, floats or twists; knees that bend backwards; or labels and tips that do not tell you what a field does. The character stands with its arms out because the sample has no clip; that is expected.

## AJ. UI Layout copy (`~/rot-hands-on/ui-layout`, open `prompt.scene.json`)

In a terminal first: `cp -r ~/Projects/rot_engine/examples/content/ui-layout ~/rot-hands-on/`. There is no section AI, so the name is not mixed up with the AI workflow rows.

### AJ1. Game UI — Nobody has typed Rich Text tags by hand or judged a fitted button and a styled line by eye; checks so far are tests and injected events (5 min)
- Open: the copy. Needs an editor installed from main after P5B-253.
- Do: 1. Open the **Game** tab and read the prompt line and the **Start** button. 2. In the Game view's language menu (it reads **Project Start**) choose `de`. 3. Select **Prompt** in the Hierarchy and, in its **Text** card, change the text to `Press <b>E</b> or <color=red>Q</color>`. Then type a mistake, such as leaving out `</b>`, and look at the Console. 4. Select **Start Button** and look at its width field. 5. Select **Label**, untick **Fit Width** and switch the language again.
- Works: The E in the prompt is yellow in the middle of a white line. In `de` the button widens to hold its longer label, with the same space round the words. Your own tags style only the words inside them. With the mistake the line shows exactly as typed and the Console says where the mistake is, once. The button's width is greyed out with a note that a Text sizes it. With **Fit Width** off the long label no longer fits its button.
- Fault: Tags that are hard to guess or type; a styled word that sits higher or lower than its line; a button that jumps or flickers when the language changes; text cut off inside a fitted box; a warning that repeats or does not help you find the mistake. Bold draws in the regular face unless a **Bold Font** is chosen; that is expected.

## AK. Breakables copy (`~/rot-hands-on/breakables`, open `crates-and-sign.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/breakables ~/rot-hands-on/`. Needs an editor installed from main after P5B-275.

### AK1. Physics — Nobody has broken a crate or a joint in a running game by hand; tests and injected keys did, and how a hit looks and feels is not judged (5 min)
- Open: the copy above.
- Do: 1. Press **Play**, click the **Game** view and press **F**. Watch the ball, the crates and the pieces for 12 seconds. 2. Press **G** and watch the sign. Press **Stop**. 3. Select one crate, set its Breakable **Strength** to 500 and throw the ball again. Undo. 4. Create a cube, choose **Component → Create Pieces**, then **Create**. Look at its **Breakable** and at **Assets**. Undo.
- Works: The crates that are hit hard burst into pieces that fly on with the blow; the others stay or topple. The ball keeps going. The pieces go after about 10 seconds. The small ball pulls the sign off its beam. The strong crate survives. Create Pieces adds a prefab of pieces and fills in the Breakable. Stop puts the whole scene back.
- Fault: Crates that break by resting on each other, pieces that jump out or fall through the floor, a ball that stops dead in the air, a hitch you can feel when several break, or a crash.

## AL. Hill Road copy (`~/rot-hands-on/hill-road`, open `hill-road.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/hill-road ~/rot-hands-on/`. Needs an editor installed from main after P5B-277.

### AL1. Terrain, foliage, water — Nobody has cut a hole, made a road, moved its points or flattened ground under it by hand (7 min)
- Open: the copy above.
- Do: 1. Press **Play** in the **Game** view and watch for 30 s: the car, the two balls and the walker. **Stop**. 2. In the Scene view, move **Point 3** under **Road** by a few metres and watch the road. Press Ctrl+Z. 3. Choose **Object > 3D Object > Road Along Path**. Move its points over the hill, then choose **Component > Flatten Along Path**, then press Ctrl+Z twice. 4. Select **Ground**, open **Tools > Sculpt Terrain** in the Scene view, change **Raise** to **Hole** and drag across the ground. Hold Shift and drag to fill part of it. Press Ctrl+Z until the ground is whole.
- Works: The car stays on the road for the whole lap, the red ball falls into the cellar, the blue one stays up, and the walker goes round the hole. The road follows the moved point while you drag, lies on the ground at both edges and does not fold in its bends. Flattening leaves a level bed with soft sides, in one step. The brush cuts whole squares where the circle shows.
- Fault: The road sinks into the ground or floats, flickers against the grass, or lags far behind the point; the hole opens beside the circle; its square edge looks wrong for a cave; or Flatten changes ground far from the road.

## AM. Automatic LOD copy (`~/rot-hands-on/auto-lod`, open `auto-lod.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/auto-lod ~/rot-hands-on/`. Needs an editor installed from main after P5B-273.

### AM1. Rendering at scale — Nobody has watched a fade between levels of detail while moving a camera (4 min)
- Open: the copy above.
- Do: 1. Select **Near Rock**. Under **Mesh Renderer › Level of Detail** set LOD 1's **Geometry** to **Cube**, so the change is easy to see. 2. Press **Play**, select **Camera**, and drag Position **Z** slowly from 6 to 12 and back. 3. Stop the drag where the shape changes and move it a very little each way. **Stop**. 4. Untick **Cross-Fade** and do the same. 5. Set LOD 1's Geometry back to **Rock.glb · Rock · LOD 1**, tick **Cross-Fade** and look once more.
- Works: With Cross-Fade the rock turns into the cube over about a third of a second, and without it at once. A very small move at the edge does not make it flicker between the two. With the real levels you hardly notice the change.
- Fault: You see a dotted pattern that bothers you, a hole or the background through the object, a coloured line left round its outline, or its shadow jumping while the object fades.

## AN. Ragdoll copy (`~/rot-hands-on/ragdoll`, open `get-up.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/ragdoll ~/rot-hands-on/`. Needs an editor installed from main after P5B-282.

### AN1. Animation — Nobody has grouped Animator states or judged a get-up by eye (6 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch the runner fall and get up five times. **Stop**. 2. Select the top **Runner** and press **Edit Graph…** in the Inspector. Double-click **Getting Up**, then press **Base Layer** above the graph. 3. Right-click the **Getting Up** box and choose **Ungroup**. Drag a box round **Get Up Front** and **Get Up Back**, right-click one and choose **Group Selected**. Give the group a name. 4. Press **Play** and watch the group's box. **Stop**, then press Ctrl+Z until the first group is back.
- Works: The runner rises from the way it lies, on its back or its front, with no jump, and runs on. The box holds both states and says how many. Transitions stay joined to it. The box lights while the runner gets up, and each step undoes.
- Fault: The runner snaps at the start of a rise, slides, turns the wrong way, or puts an arm or leg through the track; or you cannot tell which box is a group, or how to go back out of one.

## AO. World Canvas copy (`~/rot-hands-on/world-canvas`, open `world-canvas.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/world-canvas ~/rot-hands-on/`. Needs an editor installed from main after P5B-283.

### AO1. Game UI — Nobody has read or pressed a Canvas in the world by hand (6 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch the bar over the guard as it walks behind the **Wall**. 2. In the Game view click **Open** on the panel, then **Shut**. Press on **Open**, drag off it and let go. **Stop**. 3. Select **Door Panel** and tick **Edit Canvas** in the Game view, then untick it. 4. Select **Guard** and choose **Object > UI > World Canvas**. Change its **Width**, **Face Camera** and **Double Sided**, and look at it from both sides in the Scene view. Press Ctrl+Z until it is gone.
- Works: The wall hides the bar, and it faces you all the time. The words are sharp up close and calm far away. The button lights under the pointer, and the door moves only when you let go on it. The new canvas appears over the guard at a sensible size.
- Fault: Words shimmer or blur, a press lands beside the button, the panel answers through the wall, or white on it looks grey beside white on the screen.

## AP. Blend Shapes copy (`~/rot-hands-on/blend-shapes`, open `blend-shapes.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/blend-shapes ~/rot-hands-on/`. Needs an editor installed from main after P5B-274.

### AP1. Animation — Nobody has moved a face's shapes by hand or judged a smile or a blink by eye (4 min)
- Open: the copy above.
- Do: 1. Select **Script Face**. Under **Mesh Renderer › Blend Shapes** drag **Smile**, then **Blink**, then **Surprise**. Press Ctrl+Z three times. 2. Select **Face.glb** in Assets and drag its sliders in the Inspector, then press **Reset Preview**. 3. Press **Play** and watch both faces for 20 s. **Stop**.
- Works: The mouth and lids follow the slider with no lag, and two shapes at once still look like a face. Each drag is one step. The model's sliders change only its preview. In Play one face follows the model's clip and the other its script, and both blink and smile smoothly.
- Fault: The skin tears or the shading flickers as a shape moves, a lid goes through the eye, the outline or shadow stays behind, or a face looks wrong after **Stop**.

## AQ. Net Session copy (`~/rot-hands-on/net-near`, open `session.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/net-session ~/rot-hands-on/net-near`. Needs an editor installed from main after P5B-289.

### AQ1. Networking — Nobody has played with Send To Near or over UDP (6 min)
- Open: the copy above.
- Do: 1. Select **Session** and set **Start** to `auto`. Select **Capsule 1** and, under **Net Sync**, set **Send To** to **Near** and **Near Distance** to 3. Save. 2. Choose **2 Players** and the **Poor** connection, press **Play** and turn on **Stats** in the Game view. 3. In the second window move Capsule 2 up to Capsule 1, then away again. **Stop**.
- Works: Capsule 1 is missing from the second window until Capsule 2 comes near, appears where it really is and goes again as you leave. **Network** in Stats says UDP. Both capsules move without long stalls.
- Fault: Capsule 1 slides in from another place, flickers at the edge of its distance, never comes back, or Stats says TCP for the whole run.

## AR. Music on the Beat copy (`~/rot-hands-on/music-on-the-beat`, open `beat.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/music-on-the-beat ~/rot-hands-on/`. Needs an editor installed from main after P5B-286, and speakers or headphones.

### AR1. Audio — Nobody has listened to the beat clock (6 min)
- Open: the copy above.
- Do: 1. Press **Play**, click in the game and press Space at odd moments for 20 s. 2. Press B, and B again a few bars later. 3. Pause for 5 s and go on. **Stop**. 4. Select **Calm.wav**, turn on **Click Track** and press **Preview Sound**. Press **Tap** in time with it eight times and wait 3 s.
- Works: Every drum lands on a beat and none sounds late. The music changes on the first beat of a bar with no gap or click. After the pause the cube still jumps on the beat. The clicks sit on the music's beats, and Tap gives 96 or close to it.
- Fault: A drum lands between beats, the change stumbles or clicks, the cube and the music drift apart, or the click track is off the beat.

## AS. Light Shapes copy (`~/rot-hands-on/light-shapes`, open `light-shapes.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/light-shapes ~/rot-hands-on/`. Needs an editor installed from main after P5B-280.

### AS1. Lighting and shadows — Nobody has judged Area Lights, their grips or Cookies by eye or by hand (6 min)
- Open: the copy above.
- Do: 1. Select **Window Light**. Drag one of its edge squares in the Scene view, then tick **Two-Sided**. Press Ctrl+Z twice. 2. Select **Patterned Lamp** and change **Cookie** to `leaves.png` and back. 3. Open **Game**, choose **Tools › Bake Lighting** and compare with **Edit › Undo**. 4. Open `leaf-shade.scene.json`, select **Sun**, change **Cookie Size** and turn the light.
- Works: The grip follows the pointer, and the light and its shine on the floor grow with it. The pattern is sharp and turns with its light. The baked room looks like the room before, except for two wall pieces by the window that turn flat, which is known.
- Fault: The shine jumps or flickers while dragging, light leaks behind a one-sided panel, the pattern swims as the camera moves, or other surfaces change after the bake.

## AT. Terrain copy (`~/rot-hands-on/terrain-shapes`, open `hills.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/terrain ~/rot-hands-on/terrain-shapes`. Needs an editor installed from main after P5B-288.

### AT1. Terrain, foliage, water — Nobody has used Shape Terrain or the Noise, Stamp and Erode brushes by hand (6 min)
- Open: the copy above. Select **Ground**.
- Do: 1. In the Scene view choose **Tools › Shape Terrain › Noise**, change **Seed** a few times, then **Apply**. 2. Open it again, choose **Erosion**, tick **Paint by Slope and Height**, wait and **Apply**. 3. Choose **Tools › Sculpt Terrain**, pick **Stamp** and **Crater**, press on the ground and drag to size and turn it. Try **Noise** and **Erode** too. 4. Press Ctrl+Z until the ground is as it was.
- Works: The preview follows each change within a second, and erosion shows its progress. The hills look natural, water has worn valleys into them, and rock shows on steep ground. The stamp follows the pointer. Each Apply and each stroke is one step back.
- Fault: The editor freezes while it works, steps or spikes show in the ground, the edge of the terrain tears, or Undo leaves a trace.

### AT2. Terrain, foliage, water — Nobody has used the Samples list of Terrain Settings in an editor window by mouse or by keyboard (3 min)
- Open: the same copy, with an editor installed from main after P5B-314. Select **Ground**.
- Do: 1. In the Scene view choose **Tools › Terrain Settings…**. Open the **Samples** list with the mouse, pick **129 by 129** and choose **Apply**. 2. Press Tab until **Samples** has the focus, open the list, pick **257 by 257** and apply it, all by keyboard. 3. Open the list once more and press Escape, then Escape again. 4. Press Ctrl+Z twice.
- Works: The list starts at 65 by 65 and offers only larger counts up to 513 by 513. The line below says how far apart the samples are. The ground keeps its shape and paint at each **Apply**. The first Escape closes the list, the second the window. Each Ctrl+Z takes back one **Change Terrain**.
- Fault: The list cannot be used by keyboard, the focus is lost after a choice, Enter or Escape in the list also applies or closes the window, or the ground changes its shape.

## AU. Additive Scenes copy (`~/rot-hands-on/open-scenes`, open `hub.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/additive-scenes ~/rot-hands-on/open-scenes`. Needs an editor installed from main after P5B-290.

### AU1. Hierarchy — Nobody has used several open scenes by hand (7 min)
- Open: the copy above.
- Do: 1. Choose **File › Open Scene Beside…** and open `garden.scene.json`, then `workshop.scene.json`. 2. Click **Ball** in the Scene view and move it. Click **Courier** and move that. Press Ctrl+Z once. 3. Drag **Street** onto the workshop heading. 4. Choose **File › Save All Scenes** and press **Play**, then **Stop**. 5. Close the editor and open it again.
- Works: A click makes that object's scene the active one and its heading says so. Ctrl+Z takes back only the last move in the active scene. Street keeps its place in the world. A star marks each unsaved scene and goes after the save. All three scenes are there after opening again.
- Fault: A change lands in the wrong scene or file, a scene loses its unsaved work, the view jumps at a switch, or a recovery message shows though everything was saved.

## AV. Particle Collision copy (`~/rot-hands-on/quarry`, open `quarry.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/particle-collision ~/rot-hands-on/quarry`. Needs an editor installed from main after P5B-284.

### AV1. Particles and effects — Render As Mesh and Tumble by a person (4 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch two bursts, then **Stop**. 2. Select **Blast** and open **Renderer** in the Inspector. Turn **Cast Shadows** off and on. 3. Set **Render As** to Billboard and back to Mesh. 4. Change **Tumble**. Press Ctrl+Z after each change.
- Works: Rocks burst every 3 seconds, turn as they fly, bounce off the ground and the wall, and take light and shadow like other objects. The Scene view follows each change.
- Fault: Rocks go through the wall, flicker, all turn the same way, or a change shows only after Play.

### AV2. Post-processing — Lens Flares judged by eye (5 min)
- Open: the same scene.
- Do: 1. Press **Play** and watch the lamp pass behind **Wall**. **Stop**. 2. Select **Lamp**. Under **Lens Flare** click **Sun**, **Lamp** and **Streak**, then press Ctrl+Z. 3. Open **Elements** and change a Size and a Color. 4. Select **Wall** and choose **Add Component › Lens Flare**.
- Works: The flare fades out behind the wall and back in without a jump. Each preset looks different, and the small picture in the Inspector is a fair likeness of the Scene view.
- Fault: The flare shows through the wall, pops on or off, is much stronger in the Scene view than in the small picture, or a field is hard to understand.

## AW. Touch Walk copy (`~/rot-hands-on/touch-walk`, open `walk.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/touch-walk ~/rot-hands-on/touch-walk`. Needs an editor installed from main after P5B-293. A touch screen is better, but the mouse works.

### AW1. Input — Touch, the on-screen controls, a phone size and Safe Area by hand (6 min)
- Open: the copy above. Click the **Game** tab.
- Do: 1. In the size menu choose **Phone, Notch (1170 × 2532)**, then the sideways one. 2. Select **Canvas** and switch **Safe Area** off and on. 3. Press **Play**. Drag the stick, press **Jump**, then do both with two fingers if you have a touch screen. 4. With a mouse, hold Ctrl and drag on the floor.
- Works: With Safe Area on, the hearts keep clear of the notch and round corners. The walker follows the stick and stops when you let go. With Ctrl held the top line says 2 fingers.
- Fault: The stick sticks after you let go, a press on **Jump** also moves something in the game, a finger is lost, or a control sits under the notch.

## AX. Host Decides copy (`~/rot-hands-on/host-decides`, open `yard.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/host-decides ~/rot-hands-on/host-decides`. Needs an editor installed from main after P5B-295. A second player window opens on your desktop.

### AX1. Networking — Host Decides played by hand at a delay (6 min)
- Open: the copy above. Beside **Players** choose 2, and the slowest **Connection**. Turn on **Stats** in the Game view.
- Do: 1. Press **Play**. In the second window walk with W A S D and jump. 2. Walk into the wall and stand on the moving platform. 3. Stop, choose the best connection, and do it again.
- Works: Your character moves as soon as you press a key at either connection. Walking on open ground never snaps back. Stats counts corrections; near the platform there can be a few, and each one glides.
- Fault: The character waits before it moves, shakes or snaps on open ground, or ends in different places in the two windows.

## AY. Dive copy (`~/rot-hands-on/dive`, open `dive.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/dive ~/rot-hands-on/dive`. Needs an editor installed from main after P5B-285.

### AY1. Terrain, foliage, water — Under the water by hand (5 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch two turns; each takes 16 seconds and rests at the surface for four. **Stop**. 2. Select **Lagoon** and under **Water** change **Fog Color**, **Visibility** and **Distortion**. Press Ctrl+Z after each. 3. Fly the Scene camera down through the surface and up again.
- Works: The view is clear above the line and coloured below it. The line follows the waves and touches the surface. Coming up, the view is clear at once.
- Fault: A gap shows between the line and the surface, the picture flickers or jumps at the surface, or the frame rate drops so far that it feels bad under water.

## AZ. Surface layers copy (`~/rot-hands-on/surface-layers`, open `layers.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/surface-layers ~/rot-hands-on/surface-layers`. Needs an editor installed from main after P5B-292.

### AZ1. Materials — A brick wall with depth, and lacquer over paint (6 min)
- Open: the copy above. The left side has the new settings and the right side does not.
- Do: 1. Press **Play** in the **Game** tab and compare the two sides as the camera moves. **Stop**. 2. Select **Left Wall**, choose **Edit Material** and change **Height** below **Height Map**. 3. Select **Left Table Top**, choose **Edit Material** and change **Coat** and **Coat Roughness**. Press Ctrl+Z after each.
- Works: The mortar sits behind the bricks and moves the right way as the camera moves. The coat adds a second, sharper highlight over the paint and the wood.
- Fault: The bricks swim, stretch or show steps at a slant, or the coat makes the surface look lit from the wrong side or too bright.

## BA. Torch cellar copy (`~/rot-hands-on/torch-cellar`, open `cellar.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/torch-cellar ~/rot-hands-on/torch-cellar`. Needs an editor installed from main after P5B-287.

### BA1. 2D — Light a room and pack its pictures (8 min)
- Open: the copy above.
- Do: 1. Press **Play** and walk the keeper past the torches. **Stop**. 2. Choose **Object → 2D → Light 2D** and drag its radius grip in the **Scene** view. 3. Select **Barrel** and switch **Lit** off and on. 4. Select **Cellar.atlas**, change **Padding**, then press Ctrl+Z.
- Works: Sprites brighten as they come near a light. With **Lit** off the barrel shows its own colours. The page picture under **Pages** changes with **Padding** and comes back.
- Fault: Light shows square edges or steps, a sprite picks up a line of its neighbour on the page, or the grip does not follow the pointer.

## BB. Light shafts copy (`~/rot-hands-on/light-shafts`, open `light-shafts.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/light-shafts ~/rot-hands-on/light-shafts`. Needs an editor installed from main after P5B-291.

### BB1. Lighting and shadows — Sunbeams through a window (6 min)
- Open: the copy above, and choose the **Game** tab. The **Scene** view starts outside the room and looks pale.
- Do: 1. Press **Play** and watch the door open and shut; it takes 12 seconds. **Stop**. 2. Choose **Edit → Scene Display** and change **Light Shafts**, **Shaft Strength**, **Scattering** and **Shaft Quality** under **Fog**. 3. Select **Torch**, then **Lamp**, and switch **Light Shafts** off and on.
- Works: Beams stand where light gets in, the pillar and the bars cut them, and the door's beam closes with the door.
- Fault: Beams crawl, flicker or show bands, light leaks past an edge, or the frame rate drops too far at **Medium**.

## BC. Right-to-left copy (`~/rot-hands-on/right-to-left`, open `menu.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/right-to-left ~/rot-hands-on/right-to-left`. Needs an editor installed from main after P5B-301.

### BC1. Localization — A menu from right to left (5 min)
- Open: the copy above, and choose the **Game** tab.
- Do: 1. In the language menu, which shows **Project Start**, choose **ar**, then **he**. 2. Press **Play**, type in the name field and use the arrow keys, Home and End. **Stop**. 3. Choose **Edit → Project Settings… → Localization** and open **Language Directions**.
- Works: The panel, the slider and the list change sides with the language. The caret goes the way the arrow points.
- Fault: Letters stand apart, words are in the wrong order, or the caret jumps.

### BC2. Localization — The words, by a reader (5 min)
- Needs: a person who reads Arabic or Hebrew.
- Do: Show them the menu in **ar** or **he** and ask them to read it aloud and to type their name with a number after it.
- Works: They find the letters, the order and the caret natural.
- Fault: Anything they would correct, also in the sample's words.

## BD. Paper scout copy (`~/rot-hands-on/paper-scout`, open `scout.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/paper-scout ~/rot-hands-on/paper-scout`. Needs an editor installed from main after P5B-294.

### BD1. 2D — Bend a picture on bones (10 min)
- Open: the copy above.
- Do: 1. Press **Play** and walk with A and D. **Stop**. 2. Select **Scout** and choose **Edit Rig…** in **Sprite Renderer**. 3. In **Test Pose** drag an arm. In **Weights** paint where it pulls the chest. In **Bones** move one bone. 4. Choose **Apply Rig**, press **Play** again, **Stop**, then press Ctrl+Z.
- Works: The arm bends with no hole, the lantern stays in the hand, and painting changes what a bone pulls. One Ctrl+Z takes the rig back.
- Fault: The picture tears or folds at a small bend, the brush paints beside the pointer, or the walk looks broken after **Apply Rig**.

## BE. Net session copy (`~/rot-hands-on/net-session`, open its scene)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/net-session ~/rot-hands-on/net-session`. Needs an editor installed from main after P5B-296.

### BE1. Networking — A message the script did not expect (10 min)
- Open: the copy above. In `Assets/walker.lua` add the line `local x = message.data.speed` as the first line inside `on_net_message`. The sample sends no data, so the line fails.
- Do: 1. Press **Play** with 2 players and press G in the second window. 2. **Stop**. Build the project, start the built game twice, host in one, join in the other, and press G in the one that joined.
- Works: In the editor Play stops and the Console shows the error with its line. The built host writes the error once and plays on, however often you press G.
- Fault: The built host closes or stands still, or the editor shows no error.

## BF. Timeline copy (`~/rot-hands-on/timeline`, open `lift-and-door.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/timeline ~/rot-hands-on/timeline`. Needs an editor installed from main after P5B-300.

### BF1. Cinematics — Make a film of a timeline (10 min)
- Open: the copy above.
- Do: 1. Choose **Window → Render Sequence**, press **Browse…** and pick an empty folder. 2. Set **Samples** to 8 and press **Render**. Select objects while it runs. 3. Press **Copy Command**, run it in a terminal and play the film.
- Works: The picture in the window follows the film, the editor stays quick, and the chime sounds as the door moves.
- Fault: Sound and picture drift apart, movement steps or flickers, or the editor stands still.

## BG. Save objects copy (`~/rot-hands-on/save-objects`, open `crates.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/save-objects ~/rot-hands-on/save-objects`. Needs an editor installed from main after P5B-298.

### BG1. Scene view — Four views, and a stack that falls (10 min)
- Open: the copy above.
- Do: 1. Choose **Window → Four Views**. Select a crate and drag it up in **Scene 3**. Orbit in one view and press F in another. 2. Choose **Edit → Simulate** and press a few keys. When the crate lies still, choose **Edit → Apply to Scene**, then **Stop**. 3. Press Ctrl+Z.
- Works: Each view keeps its own camera, the crate moves in all four, and it stays where it landed until Ctrl+Z. Keys do nothing in the game while it simulates.
- Fault: A drag jumps or goes on in another view, a view shows an old picture, or other objects move after **Apply to Scene**.

## BH. Windy yard copy (`~/rot-hands-on/windy-yard`, open `windy-yard.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/windy-yard ~/rot-hands-on/windy-yard`. Needs an editor installed from main after P5B-299.

### BH1. Physics — A hit arm, and wind with a place (10 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch the ball hit the dummy's arm a few times, and the fan switch on and off. **Stop**. 2. Select **Fan Wind**, change **Strength** and **Size**, and press **Play** again.
- Works: The arm swings loose and comes back with no jump while the rest goes on. Smoke, grass and leaves lean together inside the box and stand still outside it.
- Fault: The arm snaps back, bends the wrong way or shakes, or the grass and the smoke disagree about the wind.

## BI. Rot Yard gallery copy (`~/rot-hands-on/hierarchy-folders`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/rot-yard ~/rot-hands-on/hierarchy-folders`, and open `gallery.scene.json`. Needs an editor installed from main after P5B-305.

### BI1. Hierarchy — Sort a scene into folders (10 min)
- Open: the copy above.
- Do: 1. Select two lights and choose **Object → Folder from Selection**. Name it. 2. Drag a third light onto the folder, and drag one out again. 3. Use the folder's eye and lock, fold it, and search for its name. 4. Press **Play**, then **Stop**, save, close the scene and open it again.
- Works: Objects keep their places in the level. The eye and lock count for everything in the folder. Folders are there after opening again, and Ctrl+Z takes back each step.
- Fault: An object is lost, moves in the level, or lands in another folder than the one shown while dragging.

## BJ. Save objects copy with Git (`~/rot-hands-on/version-control`, open `crates.scene.json`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/save-objects ~/rot-hands-on/version-control`, then in the copy run `git init`, `git add -A` and `git commit -m Start`. Needs an editor installed from main after P5B-304.

### BJ1. Editor shell — Commit, discard and put back (10 min)
- Open: the copy above, and **Window → Version Control**.
- Do: 1. Move a crate, change a line in `Ball.lua` and save both. Read what the pane says about each. 2. Tick only the script, write a message and press **Commit**. 3. Tick the scene and press **Discard…**, then open **Discarded Files** and put it back.
- Works: The scene's change is told in words and the script's by line. Only the ticked file is in the commit under **History**. The crate goes back, and returns with **Put Back**.
- Fault: A file you did not tick is committed, a change is missing after **Put Back**, or a text is hard to understand.

## BK. Drawbridge copy (`~/rot-hands-on/drawbridge`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/drawbridge ~/rot-hands-on/`, and open `drawbridge.scene.json`. Needs an editor installed from main after P5B-302.

### BK1. Navigation and AI — Ground that follows the level (5 min)
- Open: the copy above. In the Scene view choose **View Presets → Physics Diagnostics** and tick **Walkable Ground**.
- Do: 1. Press **Play** and look at the Scene view while the bridge comes down and the wall falls. 2. Pause, move **Bridge Hinge** a little, and go on.
- Works: The walker sets off by itself once the bridge is down, goes over the fallen wall and home again. The drawn ground follows the bridge and the wall.
- Fault: The walker steps into the gap, stands still with a way open, or the drawn ground stays where the bridge was.

## BL. Large World copy (`~/rot-hands-on/large-world`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/large-world ~/rot-hands-on/`, and open `world.scene.json`. Needs an editor installed from main after P5B-297.

### BL1. Scenes and game flow — A world in parts (10 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch the walker for a minute, also the far end of the road. 2. Stop, select **Sand**, press **F** over the Scene view, and choose **Edit → Play From Scene View**. 3. Stop, select **Meadow**, press **Open Beside**, and change its **Load Distance** while you watch the rings.
- Works: Parts come and go without a hitch you notice, taken coins stay taken, and play begins in the Sand part. The rings show the two distances.
- Fault: The game stutters where a part arrives, ground is missing under the walker, or it is unclear what the rings mean.

## BM. Snow Storm copy (`~/rot-hands-on/snow-storm`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/snow-storm ~/rot-hands-on/`, and open `storm.scene.json`. Needs an editor installed from main after P5B-306.

### BM1. Particles and effects — A snow storm on the graphics card (5 min)
- Open: the copy above.
- Do: 1. Press **Play**, wait ten seconds and turn on **Stats**. 2. Change the window's size while it snows. 3. Stop, select **Snow Storm**, open **Main**, untick **Simulate on GPU** and play again.
- Works: The snow falls smoothly and looks the same either way; without the GPU the frame rate is clearly lower. The Inspector says what is left out.
- Fault: Snow stops, jumps or is lost when the window changes, or the two look different.

## BN. Model Gallery copy (`~/rot-hands-on/model-gallery`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/model-gallery ~/rot-hands-on/`, and open `gallery.scene.json`. Needs an editor installed from main after P5B-307.

### BN1. Assets and import — Models that load by address (10 min)
- Open: the copy above.
- Do: 1. Select `Assets/atoll.prefab` and read **Address** in the Inspector. 2. Press **Play**, open **Window → Profiler**, then **Memory**, and take a snapshot. 3. Stop, select **Stand**, tick **load_everything**, play and take another. 4. Build the game and read the build's lines.
- Works: A new landscape stands ready every second and a half. The first snapshot names about two addresses, the second all twenty.
- Fault: The stand is empty for a moment, the game hitches at a change, or the rows do not match what is shown.

## BO. Screen Reflections copy (`~/rot-hands-on/screen-reflections`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/screen-reflections ~/rot-hands-on/`, and open `screen-reflections.scene.json`. Needs an editor installed from main after P5B-303.

### BO1. Post-processing — A wet floor that mirrors the room (5 min)
- Open: the copy above.
- Do: 1. Press **Play** and watch the green cart in the floor. 2. Under **Edit → Scene Display** untick **Screen Reflections** and tick it again, then change **Mirror Quality** and **Thickness**. 3. Fly around the room in the Scene view.
- Works: Signs, walls, rail, ball and cart are mirrored in the right places, and the mirror fades out where the picture ends.
- Fault: The mirror flickers, shows doubled or smeared things at the usual Thickness, or ends in a hard line.

## BP. Project Scripts copy (`~/rot-hands-on/project-scripts`)

Copy it first: `cp -r ~/Projects/rot_engine/examples/content/project-scripts ~/rot-hands-on/`, and open `crate.scene.json`. Needs an editor installed from main after P5B-312.

### BP1. Extensibility — Scripts that run at an import and a build (8 min)
- Open: the copy above. **Allow Project Scripts?** appears.
- Do: 1. Choose **Not Now** with the keyboard. Then choose **File → Build…**, build to `~/rot-hands-on/builds/project-scripts` and choose **Allow** when the dialog asks. 2. In a file manager, copy `Incoming/Barrel.png` into `Assets/Pixel`, and again as `old barrel.png`. Select both in **Assets**. 3. Rename the second to `old_barrel.png`. 4. Select `Barrel.png`, change its filter, then right-click it and choose **Apply Import Scripts**. Press Ctrl+Z. 5. Clear **Product Version** in **Edit → Project Settings… → Player** and build again.
- Works: Both questions name the two scripts and work by keyboard. The build has `version.txt` and `licence.txt`. The barrel gets the Pixel filter and the label **Pixel Art**, the name with a space is refused with the reason, and the renamed file is imported. Apply sets the filter back and Ctrl+Z undoes that. The last build stops and says to set a version.
- Fault: A question has no focus or returns after **Allow**, a refusal is hard to find in **Assets**, or the stopped build leaves a folder behind.

### BP2. Extensibility — An AI app imports and builds with project scripts (5 min)
- Open: the same copy after BP1, with the scripts allowed, a **Product Version** set and your MCP app connected as in A7.
- Do: 1. Ask the app: "Copy Incoming/Barrel.png to Assets/Pixel/Keg.png, import it as a texture and tell me its filter and labels." 2. Ask it to build the game to `~/rot-hands-on/builds/project-scripts-ai` and answer in the editor. 3. Turn the project off under **Project Scripts** in **Preferences, General** and ask for another build.
- Works: The app reports the Pixel filter and the label **Pixel Art**. The first build has `version.txt`. For the second, the editor asks you about the scripts, not the app.
- Fault: The picture gets the default settings, the app is not told why a file was refused, or it can allow the scripts itself.

## Decisions and things only you can supply

These rows have no steps. Each needs an answer or a file from you. Until
then the choice described is what the engine does. None of them was
decided by you.

- **Editor shell — "Git status is off when a repository sets up Git LFS or another filter only in its own config"** (P5B-112). Question: should a project be able to say "I trust this repository's own Git settings", so status shows even when the repository's config sets a filter or file monitor? Now: an agent (the coordinator) chose to show no status in that case and to name the setting once in the Console; filters in your own user config, such as Git LFS, still work. Closes when you say either "add a per-project trust switch" (it becomes a package) or "keep it off" (the row is dropped).
- **Game view and Play — "Tests written in Lua, several checks per scene, expectations before the final tick"** (P5B-114). Question: should Play Checks grow into tests written in Lua, with several checks per scene and expectations at any tick? Now: one saved check per scene, read at the final tick, as recorded in `docs/decisions/2026-11-16-repeatable-play-checks.md`; P5B-114 (an agent) added Run All and no new format, leaving this to you. Closes when you say yes (a package to plan) or no.
- **Editor shell — "Crash recovery offers Recover as New Scene but no Restore into the original scene"** (P5B-125). Question: should recovery also restore the edits into the original scene, unsaved, as Unreal's Restore Packages does? Now: only **Recover as New Scene**, which leaves the original file untouched; P5B-125 (an agent) recorded it as a design question. Closes when you choose to add Restore (a package) or keep only the copy.
- **Game UI — "Pad in an Input Field: South submits, no pad cancel, left and right stay in the field"** (P5B-126). Question: is this the right gamepad behaviour in a game's text field? Now: a helper agent chose South to submit, no pad button to cancel, and left and right moving inside the text. Closes when you accept these or name other buttons (for example East to cancel).
- **2D — "One Way Tiles are always one-way up; a one-way contact lands within a fixed 45 degrees"** (P5B-133). Question: are these limits acceptable: tiles one-way up only, a fixed 45 degree landing cone, no surface arc or side friction setting (and a 0.25 s default drop-through)? Now: a helper agent chose all of them. Closes when you accept them or ask for settings (a package).
- **Rendering at scale — "Projects already set to Low or Medium now also get a lower render scale"** (P5B-135). Question: is it right that projects already at Low or Medium now also draw at a lower render scale, a smaller Sun shadow and a lower LOD bias (Low 0.7/512/0.5, Medium 0.85/1024/0.75)? Now: a helper agent chose these values and applied them to existing projects; each can be edited on the **Player** page. Closes when you accept the values, give others, or ask that existing projects keep their old look.
- **Assets and import — "FBX written by Maya, 3ds Max or Mixamo: only Blender 5.3 exports were compared"** (P5B-117). Supply: one or more static-mesh FBX files exported from Maya, 3ds Max or Mixamo, ideally with a GLB of the same model. Now: only Blender 5.3 exports were compared with GLB twins. Closes when you put the files in a folder and tell an agent where.
- **Assets and import — "The second FBX bind-matrix reading (Transform as the mesh's world matrix)"** (P5B-119). Supply: a skinned character FBX from Maya, 3ds Max or Mixamo (a Mixamo character download is one). Now: that reading is backed only by a file the tests write. Closes when such a file imports with its skin in place.
- **Assets and import — "FBX curved keys: tangent slopes are read as value per second"** (P5B-123). Supply: an FBX animation with curved (not linear) keys, and one at a frame rate other than 30 fps, from a tool other than Blender, which writes linear keys. Now: the reading has no real file behind it. Closes when such files import and play as in their source tool.
- **Scripting — "Lua Completion Files were never loaded in a Lua language server"** (P5B-150). Supply: your go-ahead for an agent to install `lua-language-server` (a download) and check the files, or try it yourself: in any project choose **Assets → Create → Lua Completion Files**, open a script in an editor with a Lua language server, and see whether `host.` and `vec3.` complete. Now: the files are written and are valid Lua; nothing has read them.
- **Audio — "host.audio.set_snapshot writes its targets to the player's saved bus volumes, so the next session starts in the last snapshot"** (P5B-249). Question: should a mix snapshot a script switches to be remembered as the player's volumes for the next session, or should each session start from the project's mix? Now: a helper agent made snapshots behave as `fade_bus` does, so they are remembered. Closes when you choose.
- **Networking — "Extra players of editor Play accept the test conditions without being Development Builds, so any build started with --play-player does too"** (P5B-251). Question: is it acceptable that a shipped game started with `--play-player` accepts the slow-connection test settings? Now: a helper agent allowed it so the editor's extra players need not be Development Builds; the settings only delay that player's own sends. Closes when you accept it or ask for the Play cook to be marked another way.
- **Navigation and AI — "Projects with a collider 2 or more units above ground now get walkable ground under it"** (P5B-193). Question: should a project be able to keep the ground under a high collider (an arch, a canopy, a high shelf) off, so agents do not walk beneath it? Now: a helper agent made navigation find ground on every surface with 2.0 of headroom above it, so walkable ground appears under such colliders in existing projects; single-level samples bake the same ground as before. Closes when you say existing behaviour is fine (the row is dropped) or ask for a setting to keep it off (a package).

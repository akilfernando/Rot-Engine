# Getting started

## Install on Linux

If you have the private Linux x86-64 archive, extract it into a writable
folder. In the extracted `rot-engine` folder, run
`./rot-editor --scene examples/button-counter/counter.scene.json`.
Keep the three programs together. [Try the sample and build a game](../../packaging/EDITOR-BINARY-README.txt).
The archive needs no installation.

To install from source instead, follow these steps.

1. In a terminal at the Rot Engine source checkout, run the installer.

   ```sh
   python3 scripts/install_local.py
   ```

2. Start **Rot Engine** from your app launcher. On first launch, choose
   **Rot** or **Plain**, select a display **Mode**, and click **Continue**.
   To keep the Rot style with a still mushroom, turn off **Animate Rot Logo**
   in **Edit → Preferences → Appearance**.

## Open a project on Windows

If you have a private Windows x64 ZIP, compare its SHA-256 with the one
supplied for your trial. Use **Extract All** to unpack it into a new,
writable folder. Open `rot-engine` and double-click `rot-editor.exe`.
Keep all three programs together. You need a Vulkan driver. You can edit
and build offline without Rust or an AI app.
[Try Button Counter and move your game](../../packaging/EDITOR-WINDOWS-README.txt).

## Choose a project or scene

From a source checkout with the repository's Rust toolchain and a Vulkan
driver, run `cargo run --release --locked -p rot-editor`.

In **Projects**, choose **Open Project…**, select the project folder with
**Browse…**, then click **Open**. You can also enter the absolute path to
the folder in **Location**. Opening a folder uses the project's **Startup
Scene** when set, or `scene.json` otherwise. For Canopy Crossing, select a
copy of the `examples/rot-platformer` folder to open `title.scene.json`.

To open a specific scene directly, choose it with **File → Open Scene…**
or enter its absolute file path in **Open Project…**. For example, select
`level-1.scene.json` to edit Canopy Crossing's first course.

Use **File → Open Project…** to choose another project while editing.
If the current scene has unsaved edits, Rot asks whether to save before
switching. **Back to Editor** returns to the current project.

## Create a project

1. In **Projects**, click **New Project…**.
2. Enter a **Project Name** and check the **Location** where its folder
   will be created.
3. Choose **Basic 3D** and click **Create Project**. If the hub offers to
   connect an AI app, choose **Not Now** to continue on your own.
4. Select **Cube** in the **Hierarchy** and look at its **Transform** in
   the **Inspector**. The template also includes **Ground**, **Sun**, and
   **Gameplay Camera**. The **Sun** casts shadows. A new project starts with a daylight sky and the
   **Surface HDR** display; [Set the look](look.md) shows how to change them.

## Follow the tutorial

**Make a Cube Walk** leads you from a new Basic 3D project to a cube that
you walk with W, A, S and D. Turn on **Start the Tutorial** when you create
the project, or choose **Help → Tutorials** and then **Start**.

- Each step says what to do and outlines the control it means. When you have
  done it, the next step appears. A step that was already done waits for
  **Next**.
- **Show Me** opens the panel a step uses and moves the keyboard focus to the
  control. If the Inspector is locked to another object, it unlocks it first.
  While Project Settings is open, **Show Me** is at the bottom of that window.
  **Open Guide** opens the page about that step.
- **Back** shows the step before, and **Skip** goes on without doing one.
- **Leave** ends the tutorial. **Resume** in the same panel goes on where you
  left it. Rot remembers your place in each project on this computer and
  writes nothing about it into the project.
- A tutorial belongs to the scene you start it in. In another scene of the
  project it waits, and **Return to Scene** takes you back. If that scene is
  gone, **Start Again** begins in the one that is open.

You can use the whole editor while the tutorial runs, and Undo as usual. It
goes on only while the **Tutorials** panel is shown, or while a maximized
**Game** covers it in Play. What you do while the panel is hidden waits for
**Next** when you show it again.

## Find your way around

- **Hierarchy** lists what is in the scene. **Inspector** shows the
  selected object's properties and components.
- The padlock at the top of the **Inspector** locks it to the objects it
  shows. While it is locked you can select other objects in the
  **Hierarchy** or **Scene**, or click an asset, and the **Inspector** stays
  put. Click the padlock again to follow the selection. Deleting the locked
  objects, opening another scene, or entering or leaving Prefab Mode
  unlocks it. While it shows an object that is not selected, buttons that
  start a Scene tool, such as **Edit Collider**, wait until you select it.
- **Scene** is where you edit the world. **Assets** shows the project files
  you can use, and **Console** shows messages from the editor and scripts.
- Use **Layout** to choose the dock arrangement. **Layout → Save Layout
  As…** keeps the current arrangement under a name; its name in the
  **Layout** menu applies it again, and **Delete Layout** removes it. Up to
  16 layouts are kept for your user account, not per project.
- Press **Shift+Space** over a panel, or right-click its tab and choose
  **Maximize**, to let it fill the editor. Press it again, or choose
  **Restore**, to put the panels back. **Window → Maximize** does the same
  for the panel you used last. Opening or closing a panel from **Window**
  also restores.
- Right-click a panel's tab and choose **Pop Out** to open it in its own
  window, which you can move to another monitor. **Window → Pop Out** does
  the same for the panel you used last. Edits, shortcuts and Undo work
  there as they do in the main window. While a dialog is open in the main
  window, a popped-out panel waits for it.
- Closing that window puts the panel back in the dock it came from. If a
  field in it holds an edit, apply or cancel the edit first. **Layout →
  Reset Layout** also puts every popped-out panel back, and unchecking the
  panel in **Window** closes its window and hides it. Switching layouts,
  applying a saved layout or maximizing another panel leaves popped-out
  windows open; **Save Layout As…** saves a popped-out panel where it
  docks.
- **Scene** and **Game** pop out too. In the Scene window you orbit,
  select, drag gizmos and drop assets from **Assets** as in the dock. Play
  and Stop work from either window. The game's keys, mouse and pointer
  lock follow the Game window, and **Maximize on Play** leaves the main
  window's dock alone while Game is out. Agents can read a popped-out
  view, but the editor cannot screenshot that window. A Scene screenshot
  is refused until Scene is docked. A Game screenshot is drawn off screen,
  as it is when the Game view is hidden.
- **Agent** cannot pop out yet; it stays in the main window.
- **Window → Four Views** and **Window → Add Scene View** open more Scene
  views. See [See the scene from several sides](scene.md#see-the-scene-from-several-sides).
- The layout remembers which panels are popped out and their window
  sizes, and opens them again next time. Where the system reports a
  window's position it is kept too. On Wayland the editor cannot place
  the window, so the desktop decides where it opens.
- The project and scene names are at the top right. An asterisk marks
  unsaved scene changes.

## Save your work

1. Choose **File → Save**. The project's first scene is `scene.json`.
2. Choose **File → New Scene** to work on another scene in the same project.
   Enter a **Scene Name**, check the filename, and click **Create**. The
   new scene has a **Sun**, a **Gameplay Camera** and the same sky and
   display as a new project.
3. Use **File → Save As…** and **Save Scene As** to save a scene under a new
   name. Both scenes use the project's **Assets** folder.

When you close a scene with unsaved changes, choose **Save and Close** to
keep your work or **Discard and Close** to leave the scene file as it was.
**Cancel** or Escape returns you to the editor. Files you already created
in **Assets** stay in the project either way.

If the editor stays minimized after you choose Close, restore its window to
answer the prompt. If you need to finish an Inspector field first, press
Enter to apply the value or Escape to cancel the edit. Then close the
window again.

## Recover work after a crash

Rot keeps a local recovery copy of unsaved scene edits and unfinished
Inspector values. It usually writes the copy a few seconds after you
pause typing. The last few
keystrokes can be lost if Rot stops before the next copy. Your project
files stay unchanged. After a crash, **Recover Unfinished Work** opens at
the next start. You can reopen it from **Window → Recovery Checkpoints…**.

A recovery copy keeps three kinds of work separate.

- **Scene Snapshot** holds the scene with all committed edits. If you
  were only typing, the snapshot can still match the original. **Recover
  as New Scene** creates `Name Recovered.scene.json` beside the original
  and opens it. The original scene stays unchanged.
- **Unsaved prefab changes** from an open prefab. **Recover Prefab as New
  Prefab** creates `Name Recovered.prefab` with its own ID beside the
  original. The original prefab and its instances are not changed.
- **Typing in Progress** shows the text still in one Inspector field,
  the object and component it belongs to and the value it would replace.
  For numbers, Rot also shows whether the entry is valid. You can type
  the text again. Recovery never applies it. Press Enter to commit a valid
  value or Escape to cancel before switching tasks. Leaving the field
  can also commit a valid edit. If an app replaces the component while
  you type, Rot clears the old entry to protect the new settings.

A recovery copy stays after you recover it. Once you have checked the
recovered scene or prefab, choose **Accept Recovery** to remove the copy;
use **Discard Recovery Copy** to remove one you do not need. The window
closes when no copy is left. If the
editor crashes again in the meantime, both the original copy and one for
the recovered scene are listed.

Limits:

- At most 16 recovery copies are kept. When all 16 are in use, the oldest
  copy that has already been recovered into its project is removed to make
  room. A copy that has not been recovered is never removed automatically;
  if all 16 are unrecovered, new edits are not protected until you accept
  or discard one; the Recovery window shows a warning.
- One copy holds a scene up to 64 MiB, a prefab up to 16 MiB and field text
  up to 16 KiB. Longer typing is not kept.
- Typing is kept for Inspector fields of the selected object (its name,
  Transform and component fields). It is recorded once you pause for about
  a second. Typing in other windows, such as Project Settings, Input
  Actions, the Hierarchy rename box, Visual Scripts or the Material, Game
  UI and Timeline editors, is not kept, and neither are Undo History,
  Play state or selection.

Next, [build a scene](scene.md).

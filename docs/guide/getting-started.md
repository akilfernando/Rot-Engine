# Getting started

## Install on Linux

1. In a terminal at the Rot Engine source checkout, run the installer.

   ```sh
   python3 scripts/install_local.py
   ```

2. Start **Rot Engine** from your app launcher. On first launch, choose
   **Rot** or **Plain**, select a display **Mode**, and click **Continue**.
   To keep the Rot style with a still mushroom, turn off **Animate Rot Logo**
   in **Edit → Preferences → Appearance**.

## Open a project on Windows

From a source checkout with the repository's Rust toolchain and a Vulkan driver,
run `cargo run --release --locked -p rot-editor`. In **Projects**, choose
**Open Project…**, then **Browse…** or enter the project folder path. To try
Canopy Crossing, open a copy of `examples/rot-platformer`, then use
**File → Open Scene…** to select `level-1.scene.json`.

**File → Open Project…** lets you choose a destination while your current
project is open. Use **Back to Editor** to return to it. If you select a
destination while the current scene has edits, the editor asks whether to save
before switching.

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

## Find your way around

- **Hierarchy** lists what is in the scene. **Inspector** shows the
  selected object's properties and components.
- **Scene** is where you edit the world. **Assets** shows the project files
  you can use, and **Console** shows messages from the editor and scripts.
- Use **Layout** to choose the dock arrangement. The project and scene
  names are at the top right. An asterisk marks unsaved scene changes.

## Save your work

1. Choose **File → Save**. The project's first scene is `scene.json`.
2. Choose **File → New Scene** to work on another scene in the same project.
   Enter a **Scene Name**, check the filename, and click **Create**. The
   new scene has a **Sun**, a **Gameplay Camera** and the same sky and
   display as a new project.
3. Use **File → Save As…** and **Save Scene As** to save a scene under a new
   name. Both scenes use the project's **Assets** folder.

Next, [build a scene](scene.md).

# Project Scripts

Two scripts in `Editor/` that run by themselves, once you allow them: one when
a picture is imported, one before and after a build. Nothing moves in
**Play**: the scene holds a camera and a crate.

Work on a copy, as the steps below add files. Open
[the scene](crate.scene.json) and choose **Allow** when the editor asks about
the project's scripts.

1. Copy [Barrel.png](Incoming/Barrel.png) into `Assets/Pixel`. Select it in
   **Assets**: [pixel_art.lua](Editor/pixel_art.lua) gave it the Pixel filter
   and the label **Pixel Art**.
2. Copy it again as `old barrel.png`. The script refuses it, and **Assets**
   shows why. Rename the file to `old_barrel.png` and it is imported.
3. Choose **File → Build…** and build. [release.lua](Editor/release.lua) adds
   `version.txt` and `licence.txt` beside the game. The licence comes from
   [Legal/LICENCE.txt](Legal/LICENCE.txt).
4. Clear **Product Version** in **Edit → Project Settings… → Player** and
   build again. The script stops the build and says what to set.

From the command line, say whether the scripts run:

```sh
rot-editor --build project-scripts --out project-scripts-build --scripts run
```

The pictures were drawn for this sample.
[Editor scripts](../../../docs/guide/editor-scripts.md#choose-settings-for-new-files)
has all the settings and calls.

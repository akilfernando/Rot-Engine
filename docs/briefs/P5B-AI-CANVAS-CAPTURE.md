# P5B-AI-CANVAS-CAPTURE — See a Canvas-only Game view

**Outcome.** A creator can show an agent a Game menu built entirely
with Canvas, whether Scene or Game is active. The agent sees the
committed screen at the current stopped or paused state and the editor
keeps the creator's pane and input.

**Observed on `46d35772`.** In a disposable Canopy Crossing copy, remove
the single camera component and its gameplay selection from the title
scene. The native Game pane shows the Canopy Crossing heading, Play,
Options and Quit. The approved adapter's Game screenshot while Scene
is active finishes with a failed receipt and no image. The active Game
pane returns `viewport_unavailable`. The original title scene is unchanged.

**Do, in order.**

1. Recognize a committed Game frame that has a Canvas and no screen
   camera output or fallback Game camera. Keep the existing unavailable
   result for a camera-free frame with no Canvas. Preserve the ordinary
   camera path and the current refusals for Prefab Mode, live Play and
   busy authored edits.
2. Render Canvas onto the capture's black background with the existing
   overlay painter, project fonts and bounded readback. Use the existing
   Game aspect and font rules. Take no world draw or camera receipt on
   this route. Omit camera and matrix metadata from a Canvas-only
   thumbnail. Keep the existing permission, request lifetime and
   document, runtime, font, asset and view guards.
3. Use the same Canvas-only path when Game is visible and there is no
   painted camera viewport. Retire a captured view when its source or
   presentation changes. Keep the active editor pane and normal Game
   controls. Use the capture's existing source designation and report
   the absence of a camera without adding a public tool.
4. Check the title scene with Scene active and with Game active. Compare
   the same authored and paused screens with the native Game image.
   Use a real docked client to read the title and controls from a fresh
   approved screenshot. Cover no-Canvas refusal, cross-owner access,
   source changes, bounded output and the ordinary camera regression.
   Run offscreen Vulkan probes and the editor and bridge checks.

**Done when.** A single ordinary Game screenshot request returns a
readable Canvas-only image without a temporary camera. A paused image
identifies its reported run and committed tick. The menu remains
recognizable in the native pane and the capture.

**Sample.** A disposable Canopy Crossing title scene, with its camera
component and gameplay-camera reference removed.

# Editor feedback from the December 2 desktop walkthrough

**Outcome.** Keep Orthographic during ordinary Scene navigation. Center field hints and align common controls. Show the creator when an AI app is acting in the editor and give the Rot mushroom a growing loop. Compare grouping options with the creator before adopting a new grouping style.

**Facts.** In rot-render, orbit and look call Camera::leave_axis_view, which switches a near-axis orthographic view to perspective. The native connection control in scene_editor/ai_indicator.rs already knows connected app names, pending approvals, pause and a recent-edit timestamp. branding.rs draws the bundled mushroom and the editor has a Plain theme. Single-line text edits appear both through ui_kit and directly in the editor. Verify exact paint geometry and request hooks before changing them.

**Work and verification.**
- Reproduce the camera switch from an axis preset or explicit projection selection. Preserve the selected projection while orbiting, looking, panning, zooming and framing. Retain deliberate projection and 2D controls. Exercise camera input through the normal path.
- Fix shared one-line hint/text alignment and modest padding where appropriate. Preserve text editing, focus, control sizes in compact layouts and natural multiline alignment. Compare actual empty and filled fields in a disposable editor at ordinary and narrow widths.
- Use real editor-side evidence for AI work. Distinguish connected, pending, active and recently edited as appropriate. Preserve permission checks and window focus. Show a quiet, noninteractive viewport indicator and animate the existing Rot mark as a growing mushroom, respecting Plain and existing motion preferences. Avoid a persistent fast redraw loop. Exercise an authorized client action, idle/disconnect, and native visuals.
- Deliver two concrete grouping mockups for iteration. The creator chose an unstriped Hierarchy and Inspector cards. Use subtle shading in dense flat lists, keep active tabs clear and verify compact widths.

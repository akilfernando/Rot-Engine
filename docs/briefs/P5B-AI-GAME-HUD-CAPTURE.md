# P5B-AI-GAME-HUD-CAPTURE — Capture the authored Game overlay

**Outcome.** An approved app can capture the authored Canvas and HUD of
stopped or paused Game while the creator stays in Scene.

**Why.** The creator can tune a scene while an app checks the game's
appearance. Today the app must ask the creator to open Game to inspect
health, score or menu placement.

**Observed on `14e53d2a`.** In a disposable Canopy Crossing copy, the same
paused tick 51 and Game camera produced two images. The painted Game
capture showed the coin counter and three hearts. The inactive capture
showed the world and excluded `game_ui` and `hud`. Both captures were
approved once in the native editor and kept the saved scene intact.
The stopped inactive capture also omitted the Canvas.

**Do, in order.**

1. Feed the one-shot Game capture the same Canvas draw frame and accepted
   textures as visible Game. Read the same project fonts and legacy HUD
   values from the identified authored preview or committed paused frame.
   Reuse the normal Canvas and HUD painters against the capture's content
   rectangle. Match fixed aspect and the primary Game camera's content.
2. Paint in the existing input-free virtual capture and composite the
   clipped overlay after the world and before readback. Keep its texture
   lifetime separate from the visible editor. Empty overlays take the
   existing world-only path, and no overlay work runs between requests.
3. Keep Scene active and preserve the user's selection, dock, gameplay
   input and saved data. Keep the current approval, cancellation, stale
   capture, size and reply limits. Report the actual captured overlays.
4. Test a textured and translucent Canvas with text, a project font and a
   legacy HUD row. Compare centered and anchored pixels inside the Game
   content, with letterbox outside it. Cover a plain world-only request
   and an invalidated capture ticket. Repeat Canopy Crossing in the
   Linux editor while stopped and paused. Compare the inactive image
   with the same visible Game content, then have a real approved app
   read the HUD from a capture while Scene stays active.

**Done when.** Both captures show the matching health and coin values at
the same paused tick. Stopped preview reflects saved Canvas values. A
capture cannot move Play, focus Game, apply an edit or publish a stale
frame. GPU and MCP checks pass, and ordinary Game follows the same path
day to day. Update the capture guide.

**Later.** Scope transient focus, hover, pressed controls and changes in
projected pixel placement across output sizes separately. Leave the
current blocked behavior during active Play and the editor's own
toolbar, notices and selection overlays outside the capture.

**Sample.** `examples/rot-platformer/level-1.scene.json` in an isolated
project copy.

# P5B-AGENT-COMPACT-TRANSCRIPT — Keep replies readable in a short Agent dock

## Outcome

A creator can read several lines of the latest reply while working in the
default dock beside Scene. They can keep an object selection and a project
asset attached and reach the composer without expanding the pane.

## Why

In the verified Nested Prefabs turn at 1280×800, the default Agent dock
showed only a clipped line of the completed reply when both context
controls were visible. The creator had to enlarge the dock to read the
variant receipt and return to the same scene.

## Facts

- `scene_editor/agent_panel.rs`, `AgentPanel::show`, draws each context
  detail on its own row. It reserves 54 points for the composer, then
  floors the transcript height at 20 points.
- The default dock in `scene_editor/component_dock.rs` shares its bottom
  pane with Assets and Console. Saved layouts and tab placement already
  work independently of Agent's available height.
- The composer uses a multiline TextEdit with Shift+Enter for a newline,
  plain Enter to send and a separate Stop control during a turn.
  Attachment identity and approval are handled outside layout.

## Do

1. Reproduce the short pane in an isolated Nested Prefabs copy and save a
   baseline at 1280×800. Use a stable multi-line reply for the comparison.
2. Fit the existing controls to the available height in Agent. Give a
   short dock a compact context and composer layout, preserving visible
   keyboard focus, tooltips and access to every control. Keep the
   multiline composer in a tall dock. Reuse existing sizing tokens and
   the existing transcript, focus and text entry paths.
3. Keep this change local to Agent layout. Preserve the project and model
   labels, selection toggle, asset removal, and Send and Stop behavior.
   Keep plain Enter, Shift+Enter and the composer undo behavior.

## Done when

- The same completed reply shows at least three complete lines in the
  default 1280×800 pane with selection and asset context. Scrolling
  reaches the whole reply. Check 960×600 for reachable controls and a
  tall pane for the standard composer. Use app-scoped input and retain
  before and after captures.
- An explicit model can be identified, the attachment toggle and remove
  action are reachable by keyboard, and a short composer can enter and
  undo a newline. Enter can reach Send and Stop is available while busy.
  Preserve the existing scene and attachment tests.
- Run the affected local and hosted checks.

## Not now

Provider lifecycle, new permissions, renderer changes, a redesign of
saved layouts, and new conversation commands.

Sample: Nested Prefabs, Lantern and a multi-line variant receipt.

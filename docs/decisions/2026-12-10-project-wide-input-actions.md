# One Input Actions map per project

**Decided by the user on 2026-12-10.** New projects will use one
project-wide Input Actions map by default. Existing projects can adopt it
through an explicit preview of their current scene maps and conflicts.

## Proposed implementation

- Store the action map in the project. Keep stable action IDs, authored
  bindings and Control Sets. Edit it in the existing Input Actions page.
  MCP uses the same project revision and Undo path.
- Resolve one effective map for Play and Build. Loading, adding or
  unloading a scene uses the same map. Keep the saved rebinding checks
  against the authored definition and pin the effective map in Play Checks.
- Keep existing projects in scene mode until the creator adopts the project
  map. Fold identical definitions and show divergent definitions alongside
  their source scenes. Preview the scope, including any scenes the tool
  cannot inspect. Apply after the creator resolves conflicts.

## Acceptance

Edit one binding in a two-level project. Save and reopen, verify Undo and
one MCP edit, then exercise the binding across replacement and additive
scene loads in Play and a relocated build. Verify that an unchanged action
keeps its saved rebind and that editing the effective map makes the affected
Play Check stale. Verify that cancelling a migration preview leaves the
source scenes and project as they were.

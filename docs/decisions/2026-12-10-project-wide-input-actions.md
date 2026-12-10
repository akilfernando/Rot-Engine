# One Input Actions map per project

**Decided by the user on 2026-12-10.** Use one project-wide Input Actions
map. The user subsequently confirmed that development may break support
for previously created projects. The first package can adopt the shared
map directly and update the bundled scenes and projects.

## Proposed implementation

- Store the action map in the project. Keep stable action IDs, authored
  bindings and Control Sets. Edit it in the existing Input Actions page.
  MCP uses the same project revision and Undo path.
- Resolve one effective map for Play and Build. Loading, adding or
  unloading a scene uses the same map. Keep the saved rebinding checks
  against the authored definition and pin the effective map in Play Checks.

## Acceptance

Edit one binding in a two-level project. Save and reopen, verify Undo and
one MCP edit, then exercise the binding across replacement and additive
scene loads in Play and a relocated build. Verify that an unchanged action
keeps its saved rebind and that editing the effective map makes the affected
Play Check stale. Verify the bundled examples that use Input Actions.

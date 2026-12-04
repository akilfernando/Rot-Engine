# Host installed AI agents beside the viewport

Linux creators can dock Agent and start a turn with Codex or Claude Code.
Use the providers' signed-in CLI sessions, structured output and ephemeral
execution. ACP is a candidate for broader provider support. It would
require extra adapters for the two installed CLIs used in this pilot.

Each turn uses a fresh identity approved by the creator for the exact
running editor document. The resident bridge issues the locator binding,
and the hosted adapter checks it before connecting. It waits for approval
before dispatching a project operation. Stop, close and a document change
revoke the owned peer at the bridge. Committed changes remain in shared Undo.
Stopping the hosted process group also retires its adapter and descendants.

Run the CLIs outside the open project directory and provide Rot MCP as
their authoring surface. The pilot supports ordinary approved Rot MCP
operations. Direct provider file editing, source diffs, persistent
conversations and hosting other providers are later work.

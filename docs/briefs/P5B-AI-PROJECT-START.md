# P5B-AI-PROJECT-START — Start a project from an external AI app

**Outcome.** An external native MCP client can bring the creator to New
Project when no scene is open. The creator chooses a template, name and
location, then creates or cancels in Rot. The app can connect to the
result through the normal editor approval.

**Observed on `2f86ec76`.** A private Linux Project Hub was open with no
scene. `project_list` returned an empty list. `scene_inspect` reported
`rot_not_running` and `project_connect` refused the nonexistent project.
With only Rot's tools, fresh Codex looked in the tool catalog and the
open project list, then told the creator to open New Project by hand.
The Hub's ordinary New Project form already offers Empty and Basic 3D.

**Do, in order.**

1. Add `project_new_request` under `rot_tools`. Accept `action` with
   `open` or `status`. Surface it from an empty native `project_list`
   and the no-open-project error. Keep the advertised schema within
   its existing budget. In fixed locator and Agent panel modes,
   refuse before using their connection. Never take a path, template,
   project name, or connection from the app for this operation.
2. In native discovery on Linux, start the installed sibling editor
   with the fixed `--request-new-project` flag. Use the existing New
   Project form and validation. Wait behind the first-launch style
   and recovery surfaces. Respect disabled AI connections. The
   creator edits and submits the existing form, or cancels as usual.
   Keep the preapproval operation limited to opening this window.
   The real Codex client initially dropped the desktop environment
   when it started the adapter. Forward the required desktop names
   in new Linux Codex registrations. Existing registrations stay
   under the creator's Connect an AI App action.
3. Return `requested`, `awaiting_creator`, `cancelled`, `created` or
   a clear refusal or exit result from observed events. Use a private,
   bounded child output pipe for form events and the exact newly
   created scene. Repeating `open` while a request is pending returns
   that request's state. `status` never opens a window. A later
   unrelated editor document can never change the result. Launch
   never selects an editor, writes trust settings or starts an MCP
   approval. Once creation is confirmed, use existing project
   discovery and explicit `project_connect` for approval and edits.
4. Run the cold prompt again with a real local MCP-only Codex client.
   Exercise ordinary New Project with AI disconnected, cancel and
   duplicate calls, and create into a disposable directory. Verify
   the creator's actual values, the exact resulting scene, and a
   fresh Allow Once before inspection. Check that disabling AI, a
   wrong mode, a bad argument, and a process exit preserve the project
   and settings. Verify the status after cancelling and opening an
   unrelated project in the same Hub. Document the creator handoff.

**Done when.** The cold app reaches the same native New Project form
as the manual workflow, the creator makes all project choices, and a
freshly approved client can find and inspect the project it created.
Cancel, a retry, or an exit must never claim a project was created.

**Later.** This slice launches a separate Hub and keeps one pending
request per active adapter. Reusing an already open Hub, coordinating
between apps, and qualifying Windows or browser clients are separate.

**Sample.** A fresh Basic 3D project in a disposable directory.

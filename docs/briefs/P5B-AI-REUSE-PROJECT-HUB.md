# P5B-AI-REUSE-PROJECT-HUB — Reuse an idle Project Hub

## Outcome

An external AI app's Linux New Project request opens the normal form in an
already idle Project Hub on the same desktop. The creator chooses the
project and destination and confirms or cancels in Rot.

## Why

The exact baseline used a local stdio adapter with an idle Hub already
open. The request spawned a second editor, leaving two Hubs after Cancel.
This interrupts first-run project setup with an extra window and makes it
unclear which one owns the request.

## Facts

- `rot-mcp/src/project_start.rs` starts the installed sibling editor with
  `--request-new-project` and reads two status events from its stdout pipe.
- `rot-editor/src/scene_editor/project_picker/request.rs` already owns the
  form, its output and the Linux `new-project-request.lock`. It reports the
  canonical created scene only after its own form confirms. The lock is
  released before the terminal event. `request_lock.rs` tests its scope.
- `scene_editor.rs` displays the standalone Hub before a document exists.
  Opening a scene replaces its picker in the same process. File → Open
  Project inside a scene uses a different picker and is out of scope.
- `rot-support` already provides private discovery directories, socket
  transport and kernel peer UID/PID. The scene bridge starts only with a
  document and must remain separate from a Hub request.

## Do

1. Give a standalone Linux Hub a private endpoint while idle. Scope its
   discovery to the same display and editor preferences location the
   adapter would use for a fresh launch. Put the Hub PID and process start
   in the endpoint name. Sleep on the listener and a shutdown signal off
   the UI thread. Queue at most one verified, fixed open request and wake
   the Hub frame. A passive connection cannot open the form.
2. Route the local adapter through the endpoint before its child-launch
   fallback. Verify endpoint UID and PID against the live process and the
   executable file identity against the installed sibling editor before
   sending the fixed preface. Use the kernel peer PID in the existing
   creation receipt. Fall back before sending when no matching Hub is
   reachable. After sending, a busy, disabled or uncertain response must
   stay with that request and never launch another Hub.
3. On the Hub frame, process the creator's ordinary controls first. A
   manual dialog, recovery, setup, close or scene replacement may win a
   race. Preserve their results and decline the incoming request in that
   case. Respect live and saved AI preferences for this profile. Claim the
   same global pending-request lock for the reused form as for startup.
   Keep the connection's output private to its requester. An accepted
   creator form remains usable if the adapter closes. Drop the listener
   on leaving the Hub and keep all project approval in the scene bridge.
4. Adjust the existing creator guide and MCP connection guide to describe
   reuse and fallback. Avoid any additional MCP tool or settings toggle.

## Done when

- Run the existing stdio baseline against a disposable Linux Basic 3D
  fixture, then verify the candidate opens one form in the original PID.
  Cancel returns `cancelled` to its own adapter. Repeat with a real Codex
  or Claude Code request. Confirm Create in Rot and verify that the same
  PID publishes the exact canonical scene. On a fresh profile, the app
  reads it only after Allow Once through the ordinary connection.
- A second adapter cannot replace the pending form or read its terminal
  state. A manual draft and its result stay separate. Verify no matching
  Hub still uses the child path, and a decline or EOF after sending does
  not open a second window. Verify passive/wrong prefaces, disabled
  connections, endpoint identity and shutdown with a silent connection.
- Run the local editor and MCP gate, both hosted checks, and independent
  review of process identity, UI ownership and teardown. Use only an
  isolated native compositor and app-scoped editor events.

## Not now

Windows, focusing a workspace, project selection beyond the existing form,
or changes to saved trust and scene approval.

Sample: a fresh Basic 3D project made through the existing New Project form.

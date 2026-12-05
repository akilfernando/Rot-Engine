# P5B-AI-ONE-NEW-PROJECT — One AI-requested New Project form

**Outcome.** If two local AI apps ask Rot to start a game, the creator
gets one New Project form. The other app receives a clear reason to wait.

**Why.** The creator chooses the template, name and destination. Two
simultaneous forms leave them to work out which app will receive the
result. Closing an AI app must still let them finish the open form.

**Facts on `06f911f7`.** In `rot-mcp/src/project_start.rs`, each adapter
deduplicates its own pending request and reads private results from the
child editor's standard output. Each new request launches
`--request-new-project`. In `rot-editor/src/scene_editor.rs`, the editor
checks whether AI connections are enabled before opening its native window.
The request in `scene_editor/project_picker/request.rs` lasts until its
form closes or the Hub leaves. When the creator creates a project, the
adapter is told the exact editor and scene to find before asking for
fresh approval.

**Do, in order.**

1. Use two independent adapters and a shared private runtime on an
   isolated Linux compositor. Ask both to open the form and check their
   statuses and the number of windows before the creator acts.
2. Let the requested editor acquire an exclusive, nonblocking lock in
   Rot's existing private discovery directory after the preference check
   and before native window setup. Hold the open file with the Hub request,
   including any style or Recovery wait. Release it on all terminal paths
   and process exit. Keep the empty lock file in place between attempts.
   Manual Hub launches follow their current path.
3. Report contention on the losing launch pipe, before showing a window.
   Decode it as a terminal `project_request_busy` result for only that
   adapter, without the other editor's path or ID. Tell the app to retry
   after the creator finishes or cancels the form. Keep lock setup errors
   distinct from contention. The winning adapter retains its existing
   status, exact receipt and approval path.
4. Repeat with the same two independent adapters on Linux. Verify that
   a same-adapter retry keeps its own request, a second adapter hits busy,
   and the second can explicitly retry after cancellation or creation.
   Check that ending the winning adapter leaves the form usable and the
   lock held. Closing the requested editor releases it. Cover disabled
   preferences, isolated discovery directories and terminal receipt
   parsing. Update the external app guide and run the gate.

**Sample.** Use the native Basic 3D form and new disposable folders.
Creation requires the creator's choices and confirmation in the editor.
Use app-scoped input and a fresh connection approval for the created scene.

**Done when.** Only one AI-requested form is visible at a time in the
same discovery directory. The other adapter can retry after it closes
and never receives that first request's result. Creator-confirmed
creation still leads to the correct scene with fresh approval.

**Later.** Reuse an idle Project Hub, choose between existing Hubs, and
extend the Linux launch feature to other platforms.

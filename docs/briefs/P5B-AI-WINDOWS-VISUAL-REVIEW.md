# P5B-AI-WINDOWS-VISUAL-REVIEW — Review a Windows Visual Script edit

## Outcome

An approved local app proposes a Visual Script change in Windows AI
Connection. The creator can read the diff, discard it, or apply it to
the exact registered graph and continue in the native editor.

## Facts

- `visual_script_source_propose` already accepts scene guards, an asset
  revision, digest and bounded replacement. Linux checks the authored
  graph, displays a diff and returns `awaiting_review`. Windows currently
  refuses it at `nonvisual.rs`.
- `component_script_review.rs` binds the draft to the originating app,
  scene epoch and revision, catalog and exact digest. The existing Apply
  callback submits work under the consent and authority locks. Ordinary
  EOF preserves a staged draft. Revocation, confirmed disconnect or a
  different document invalidates it.
- `platform/guarded_visual_script.rs` and the existing worker are now
  verified on Windows. They pin the parent, verify the original source,
  sidecar and stage under the catalog lock and confirm the reimported ID
  and digest. Keep the writer's final outside-writer interval documented.
- Button Counter has the registered `Assets/Counter.vscript`. Its unique
  `"right": 3` threshold controls the door. The existing Windows smoke
  has an exact one-byte test and native graph open for direct replacement.

## Do

1. Enable the existing Visual Script proposal and AI Connection review
   on Windows. Keep the authored source read bounded and use the Windows
   pinned parent and no-follow file helpers before reading the diff input.
   Preserve Lua and Agent platform scope and the hidden command schema.
2. Wire creator Apply to the guarded Windows asset worker and the current
   import confirmation. Match the authority lock order. Clear unaccepted
   drafts on withdrawal and preserve the admitted job through publication
   and a requested document transition. Leave the Linux writer in place.
3. Extend the disposable Button Counter Windows smoke. Verify the exact
   proposed diff and unchanged bytes before clicking Discard or Apply.
   Verify Discard, a conflicting newer graph edit, and withdrawal of a
   staged proposal on confirmed disconnect. For Apply, check exact change
   and readback under the same asset ID, and unchanged sidecar and scene.
4. Verify the accepted change in Play with the existing Button Counter
   inputs. Three presses leave the door shut and four move it by 2.5 units.
   Reuse the hosted player if replaying a relocated build. Keep coverage
   inside the existing CI budget.
5. Run Linux review regressions and the exact hosted Linux and Windows
   gates. Get an independent Astra review of consent, draft lifetime and
   writer admission. Update the AI guide with the Windows review location.

## Done when

- On hosted Windows, an app can stage a bounded Visual Script diff and a
  creator can inspect, discard and apply it from AI Connection.
- Stale or withdrawn drafts preserve files. Accepted Apply changes the
  intended graph, reports the reimport and produces the expected Play
  result. The same Linux review route passes its existing checks.

## Not now

Lua proposals on Windows, new script creation, Windows docked providers,
or general source editing.

Sample is a disposable copy of `examples/content/button-counter`.

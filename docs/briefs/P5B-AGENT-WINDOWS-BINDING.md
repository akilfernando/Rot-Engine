# P5B-AGENT-WINDOWS-BINDING — Bind a Windows Agent turn to its document

## Outcome

The Windows connection layer can register a single editor-owned turn for
the current document. The stock adapter waits for native one-time
approval. Deny or Stop closes that turn's access, and replacing the
document makes the old binding unusable.

## Why

The creator can author inside the Linux Agent panel and can use an
external app beside Windows Rot. To bring the pane to Windows, its
launched adapter first needs the same document and consent boundaries.

## Facts

- `crates/rot-editor/src/bridge.rs` already publishes both transports
  from an `EndpointRecord`. The Windows record contains the native
  locator, and the listener already uses its binding.
- `Bridge::begin_panel_turn` and `end_panel_turn` are Linux-only.
  `bridge/peer.rs` already verifies the recorded turn name and token
  and excludes Agent identities from remembered approval.
- `crates/rot-mcp/src/panel.rs` already compares the frozen binding
  using the platform client. `rot-mcp --panel` rejects project discovery
  and reaches the project only after approval.
- The Windows locator tests in
  `crates/rot-support/src/connection/windows.rs` use a separate test
  process with a disposable LOCALAPPDATA. The Linux bridge tests
  `panel_finish_fences_queued_edit_and_leaves_external_peer_live` and
  `panel_denial_retires_existing_and_late_connections` cover the
  corresponding authority transitions.

## Do

1. Share registration and retirement through the existing bridge and
   its published binding. Keep the consent ordering and per-turn token
   checks. Reuse the exact Windows locator and the existing private
   transport. Keep Linux behavior, app approval and wire schemas.
2. Add a Windows test using an isolated profile and a real named pipe.
   Verify wrong-token refusal, a single pending turn, one-time approval
   and a successful read. Deny or retire an existing and a late peer.
   Stop must reject a queued edit before dispatch and leave an
   independent approved peer live.
3. Exercise the built `rot-mcp.exe --panel` with the matching locator
   and binding in the hosted test. Verify a mismatched replacement
   endpoint fails without discovery and without dispatch. Run after the
   native binaries build. Inject test credentials only in the test
   process tree. Use no shipping inspection command to create grants.
4. Review the consent and retirement race independently. Run the Linux
   bridge tests and both exact hosted gates.

## Done when

- The Windows hosted test uses native transport and the stock adapter
  to prove the current document, one-time approval and stale binding
  fail closed. A stopped turn never applies the queued edit, and its
  independent peer still reads the original document.
- Linux tests keep the same behavior and the final Windows workspace
  check passes.

## Not now

The Windows pane, provider launching and job lifetime, Windows
conversation persistence, or the parity lane's detachable windows.

Sample is a disposable copy of Button Counter for scene identities.

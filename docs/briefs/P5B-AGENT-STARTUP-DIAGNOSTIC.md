# P5B-AGENT-STARTUP-DIAGNOSTIC — Explain a connection that could not start

**Outcome.** Agent tells the creator what to try if its Rot connection
fails before the approval prompt.

**Why.** In the stock trial the connector stopped before initialization.
The editor told the creator to check a connection prompt even though
none had opened.

**Facts on `d8be062c`.** In an isolated Waypoints editor, a disposable
adapter shim exited before reading initialization. Installed Codex
reported MCP startup failure and a failed handshake. Rot collapsed this
into its ordinary connection message. `agent_panel/process.rs` already
classifies provider failures and displays fixed messages instead of
publishing raw provider diagnostics.

**Do, in order.**

1. Keep the stock startup failure and absence of approval as the
   baseline. Record only sanitized startup markers.
2. Recognize the explicit MCP startup and handshake failures as
   startup failures. Show “Rot could not start its AI connection.
   Restart Rot Engine and try again.” Keep the ordinary connection,
   sign-in, version and usage-limit messages for their current cases.
   If a broad connection error and a specific startup failure arrive
   together, use the specific message. Do not display provider output,
   ask for approval or change connector authority.
3. Add focused classifier tests for the observed markers, nonspecific
   connection failures, diagnostic precedence and fixed output. Repeat
   the matched native failed launch. Restore the real adapter in the
   disposable setup and verify a fresh read of the current scene with
   ordinary approval. Run the gate.

**Sample.** Use a full disposable Waypoints project with the same Lua
source. Test with app-scoped input on Linux and preserve the original
project and real installation.

**Done when.** A failed startup gives a clear restart step before
approval. Ordinary connections still ask for fresh access and can read
the scene. The tests and the matched native trial keep authored files
unchanged.

**Later.** Provider-specific recovery steps for cases the editor can
identify more precisely.

# P5B-AGENT-ANTIGRAVITY-ACP — Qualify Antigravity for the Agent dock

## Outcome

Decide from the installed Antigravity CLI and the protocol whether Rot
can host another creator-selected agent through the same project approval
and Stop controls. Record a narrowly scoped next implementation or the
specific constraint that prevents it.

## Why

The Agent dock supports Codex and Claude Code. Antigravity already ships
an Agent Client Protocol server. A creator who works in Antigravity
should be able to use the same approved scene authoring flow if the host
can give it only the intended Rot connection and keep edits in Rot's
ordinary Undo.

## Facts

- The installed Linux `agy` reports `1.5.26`, with `agy acp` over stdio
  and explicit profile and log paths. [Google's ACP
  guide](https://antigravity.google/docs/cli/acp/) documents its cached
  sign-in and editor connection.
- `crates/rot-editor/src/scene_editor/agent_panel/process.rs` launches a
  dedicated provider for each turn. Codex and Claude Code use provider
  flags to restrict tools and deliver one Rot stdio MCP adapter.
- `crates/rot-editor/src/scene_editor/connection/panel.rs` creates a
  short-lived binding for the active document. The panel child identity,
  adapter and ordinary creator approval gate the request. No provider
  integration can substitute its own permission for that check.

## Do

1. In a disposable empty project and separate CLI profile, start the
   installed ACP server with stdio, log paths under scratch and no user
   credentials. Check initialize, session capability and an ordinary
   shutdown. Compare the framing and supported MCP transport to the
   Agent Client Protocol spec. Keep sanitized metadata only.
2. Try session creation with one inert stdio MCP server. Identify which
   capability or authentication step gates injection or a prompt. If
   possible with the disposable profile, verify host cancellation and
   only the declared tool is available. Do not start any account
   sign-in or touch the user's Antigravity configuration.
3. Check the owning Rot process and panel guards and the documented CLI
   permission controls. Record whether session-scoped MCP, platform
   confinement and a creator-controlled grant can be combined. Keep the
   current trust and process isolation as acceptance requirements.
4. Put the measured choice and the next verification needed in the
   AI authoring rollout. Add a follow-up for any directly observed
   blocker. Keep production behavior separate from this qualification.

## Done when

- Identify the actual CLI version, initialize capabilities, session or
  login result, and whether the test server was launched. Say what an
  authenticated trial would still need to verify. Stop and check that
  the test adapter and process exited.
- Verify the outcome against the primary protocol docs and existing Rot
  authority and Stop paths. A separate reviewer checks any implication
  for the provider's permissions. Run the docs gate.

## Not now

Adding a production provider, broadening permissions, editing an existing
AI profile, or building a reusable ACP framework.

Sample: throwaway empty project and one inert, observable stdio MCP tool.

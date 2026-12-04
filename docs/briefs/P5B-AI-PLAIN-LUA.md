# P5B-AI-PLAIN-LUA — Start a custom Lua behavior in the Agent

**Outcome.** An approved agent can create the same plain Lua asset as
Assets → Create → Lua Script, attach it, and propose the behavior for
the creator to review.

**Why.** The Two Rooms agent placed the crossing and proposed its
transition script. The creator had to make the empty Lua file first
because the existing Lua creation tool only offered Walk Controller.

**Facts checked at `498ab538`.**

- The Linux MCP adapter only accepts `walk_controller` as the required
  `lua_script_create.template`. The editor handles it in the shared
  script creation command.
- The manual Assets command uses `ScriptTemplate::Lua` for the plain
  object script. Both paths create files through the Assets worker.
- Source inspection and reviewed proposals require a current attachment.
  The proposal receives the inspected asset identity and native Apply
  publishes the source.

**Do, in order.**

1. Add `plain` to the existing Lua template argument. Use the same
   template bytes as the native command. Keep Walk Controller, Visual
   Script, and the existing session, asset, location and retry rules.
2. Describe both accepted values through `rot_tools`. In the AI guide
   explain creation, attachment and reviewed custom code in that order.
3. Check the actual Ready receipt and saved bytes against the native
   template. Exercise an existing-name retry, stale guards, an unsupported
   template, and a request carrying arbitrary source. Verify authored
   scene and selection state are unchanged by asset creation.
4. In a fresh Two Rooms copy, ask a real docked agent to make the sensor
   behavior without a precreated Lua file. Inspect the plain asset before
   native Apply, then verify the reviewed transition reaches Atrium.
   Record approvals, time, and any remaining setup. Confirm that manual
   creation still produces the same plain asset.

**Done when.** The real agent creates and attaches the blank template,
and the creator can review, apply and play the custom behavior. The native
and Walk Controller starters, revision guards and no-overwrite behavior
still pass.

**Not now.** Accepting arbitrary code in Create, attachment shortcuts,
new project permissions or changing the runtime script sandbox.

**Sample.** Two Rooms with both scenes in Build and no door script.

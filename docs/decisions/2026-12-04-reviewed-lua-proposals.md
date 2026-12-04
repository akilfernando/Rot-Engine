# Review AI-authored runtime Lua before applying it

The [creator direction](../DIRECTION.md#work-with-an-agent-inside-the-editor)
asks for source-file diffs beside the viewport and a shared MCP route.
This package gives an approved client access to the accepted text of an
attached runtime Lua asset and lets it submit a single in-memory proposal.
The creator can inspect the old and new lines in AI Connection and make
the file change with a local Apply action.

The proposal is pinned to the current document, the script asset and the
bytes shown in the review. The request lease ends with the proposal reply.
The creator can review later, including after normal provider exit.
Explicit Stop, disconnect, revocation or a document change retires an
unapplied proposal. The asset worker rechecks the original bytes and uses
the existing project publication lifecycle after local Apply. Report an
import result separately from a write.

This is the Sol lead's design for the first Linux slice. The app's ordinary
project approval and paused-edit controls gate inspect and propose as
applicable. Source writes require the local action. The initial scope is
runtime Lua already attached as a Script asset beneath Assets, and the
review applies to that shared asset.

# P5B-AI-LUA-DIAGNOSTIC — Diagnose and recover a Lua runtime error

**Outcome.** A creator can ask the docked agent why an attached behavior
failed in Play, review a small Lua correction, and replay the same
saved check.

**Why.** The Rot Yard trial repaired a behavior that ran with the wrong
speed. A Lua method error is a different failure that can interrupt the
first movement tick. Exercise the runtime diagnostic and source handoff
with the Basalt Pass project the rollout already preserved.

**Facts checked at `0de8ba4e`.**

- Basalt Pass has a saved Grounded Dodge check with 13 frames. Its player
  uses an attached Walk Controller and a 0.25-unit Inspector dodge.
- `behavior_runtime_inspect` can report an error with the owning object
  and the attached Lua asset's relative source, accepted hash and line.
- The native Lua review queues a proposed diff for creator Apply. A new
  Play run picks up the newly accepted source.

**Do, in order.**

1. Use a disposable copy of the saved Basalt Pass project. Misspell the
   controller's movement call in Walk.lua. Keep the source parseable,
   scene and Play Check untouched, and record the broken source hash.
2. Reproduce the runtime failure with a committed attempt in the
   editor. Verify which object, asset and source line the current
   diagnostic identifies. Give a real docked app the problem rather
   than the filename, line or repair.
3. Have the app diagnose through Rot MCP, propose the smallest source
   correction and leave it for native review. Stop Play as needed.
   Verify the exact one-line repair restores the original source and
   the scene and saved check remain unchanged.
4. Use native Apply and replay the original Grounded Dodge check.
   Repeat through the Linux command-line editor. Record provider time,
   approvals, any repeated context and the accepted runtime result.

**Done when.** A real docked app finds the failing attached script,
shows a reviewed repair, and the creator applies it. The same saved
case passes with its original actions and expectations. Preserve the
failure, diff and passing receipts.

**Sample.** Disposable Basalt Pass with one misspelled method call.

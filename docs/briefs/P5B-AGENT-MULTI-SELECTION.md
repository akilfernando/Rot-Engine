# P5B-AGENT-MULTI-SELECTION — Attach a selection of objects in Agent

**Outcome.** A creator can select several Hierarchy objects and choose
to include that group with an Agent prompt.

**Why.** In stock Waypoints, selecting North Post showed Attach
selection. Ctrl-clicking West Post kept both objects selected, but the
Agent checkbox disappeared. A request about the selected posts should
have both exact targets available.

**Facts on `f77118e0`.** The workspace has a stable-ID selection set.
It clears its single selected index when there are several objects.
Agent currently uses only that index for the checkbox and for its JSON
context. The single-object path excludes hidden or disabled objects and
objects with a disabled ancestor. The attachment starts unchecked.

**Do, in order.**

1. Keep the native stock single-then-group Waypoints selection and
   screenshots as the baseline.
2. Keep the existing checkbox for groups. Show the count and, for
   selections above 16, show that only part of the selection can be
   attached. Only attach eligible visible, enabled objects. On Send,
   capture their exact IDs and display names in stable scene order.
   Bound it to 16 and report omitted objects by count. Tell the app to
   use the listed IDs when a group is partial. Keep the single-object
   context, off state, scene pin and approval flow. Resolve the group
   when the creator sends, avoiding a whole-scene pass on idle frames.
3. Cover the single, off, multiple, hidden or disabled and capped paths
   in focused checks. Repeat the exact Linux selection. Enable the
   checkbox and ask docked Codex to identify the two attached objects
   by name and ID without edits. Verify the outbound context and one
   fresh Allow Once. Verify the manual selection and sample bytes.
   Update the Agent guide and run the gate.

**Sample.** Use a full disposable [Waypoints](../../examples/content/waypoints/README.md)
copy. Select North Post and then Ctrl-click West Post. Verify the reply
can distinguish the attached pair from both other posts.

**Done when.** The control shows the group and a fresh approved Agent turn
receives the exact visible pair. Unchecked prompts carry no selection,
and larger requests show when their attachment is partial.

**Later.** Custom selection groups and changing project permissions.

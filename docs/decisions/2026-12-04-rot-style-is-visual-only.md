# The Rot style is visual only

**Decided by the user on 2026-12-04.**

"Let's remove any flavoring we have added to the copy and keep it clean. The
rot aesthetic will purely be the visual style. It shouldn't shape how things
are worded."

The question came from a build that finished with "Fruited in 12 s.", which
an agent trying the editor read as a mistake.

## What changed

- The ten themed lines are gone: the welcome line, the empty Hierarchy,
  Assets, Console and recent-projects lines, "Spreading mycelium…",
  "Fruiting…", "Fruited in {seconds} s.", "Nothing under this log." and the
  About tagline. Each moment shows its plain line in both styles.
- The **Themed Wording** preference is removed from Appearance and from the
  first-launch style choice. A preferences file that still carries
  `themed_wording` loads; the value is ignored and no longer written.
- [UX-STANDARDS](../UX-STANDARDS.md#wording) states the rule in place of the
  themed wording table.

## What stays

The Rot look: colours, the mushroom mark, the line-art motif in empty states
and on the project hub, the spinner and the logo animation. Sample and
project names such as Rot Yard are names, not editor copy.

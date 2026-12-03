# Recovery slot lifetime and storage bound

2026-12-03. Implements the first approved product decision in
[Audit follow-up](2026-12-03-audit-follow-up.md) (package R-RECOVER).
Supersedes the slot-retirement part of
[0039](0039-pending-recovery-repair.md) for component scenes. The specific
choices below were made by the implementing agent within that decision.

**Before.** A checkpoint held only the committed scene. Restoring published a
sibling scene and retired the slot as soon as the sibling opened. Field
typing and an open prefab's draft were not captured.

**Decision.**

- A component checkpoint holds the committed scene and, kept apart from it,
  at most one unfinished Inspector field (document, object, component, field,
  raw text, prior value, parse check) and the open prefab's draft document
  (asset ID, path, starting hash). Records without drafts stay version 2;
  records with drafts are version 3.
- Typed text is shown for re-entry and never applied. A prefab draft is
  published as a new prefab with a new asset ID beside the original. A scene
  is published as a new sibling scene with a new scene ID. Project files that
  already exist are never written by recovery.
- After publication the slot gets a `published.json` note naming the
  checkpoint bytes it describes and the published paths. The slot is retired
  only by **Accept Recovery** or **Discard Recovery Copy**, or by the bound
  below. A window's own slot is still retired when its scene is saved or is
  back to its saved state with no drafts.
- Storage bound: 16 slots. A scene document is bounded at 64 MiB, a prefab
  draft at 16 MiB, field text at 16 KiB; one record is at most about 80 MiB.
  When all slots are taken, a new checkpoint retires the oldest slot (by
  record time) that is already published and not held by a window. Slots
  holding the only copy of work are never pruned; if every slot is
  unpublished, the new checkpoint is refused with the existing "All 16
  recovery slots are full" warning.
- A slot keeps the scene file and ID it first recorded and refuses
  checkpoints for another document. Checkpoints and notes are written to a
  temporary file, synced and renamed.

**Consequences.** A crash between publishing a sibling and writing its note
leaves the slot unmarked, so it is offered again and a second recovery
creates `Recovered 2`. Older editors read version 2 records but report
version 3 records as unsupported and cannot discard a slot with a
`published.json` note; they leave both intact. Unfinished typing in panels
other than the Inspector's object fields is not captured. A number field's
text is read from egui's text undo point, so it is recorded once typing
pauses for about a second.

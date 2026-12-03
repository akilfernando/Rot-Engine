# Audit decisions and immediate repairs

On 2026-12-03 the user accepted the audit recommendations and asked Claude to implement them as the immediate next steps. The audit examined `4feeb7c3`. The [repair queue](../BACKLOG.md#immediate-repairs--claude) gives the proposed engineering sequence. Complete the active Water and Dynamic Net Sync packages, then use the available lanes for repairs before choosing more feature work.

## Approved product decisions

- Crash recovery guarantees committed edits. Preserve recoverable unsaved typing and prefab drafts separately where feasible. Publish recovery to a sibling and retain the original slot until explicit acceptance or discard, within a documented storage bound. [Earlier recovery decision](0039-pending-recovery-repair.md)
- Browser/project pairing remains deferred. Its purpose is a browser view of the native project in chat. Native MCP remains the supported desktop route. Reopening the pilot requires the original consent boundary and a real browser-to-editor journey. [Browser pilot](2026-11-15-browser-project-pairing.md) · [Native sessions](2026-11-30-independent-ai-sessions.md)
- Cold peak process RSS is the primary published memory measure. Report PSS alongside it on Linux and label sampling, units, cold/warm state and process scope. Remeasure current defaults before changing numerical budgets, setting a minimum GPU or tightening asset admission.
- Keep the existing renderer, component scene and shared transaction architecture. Keep the shipping SDR default and the Night Market intermediate treatment experimental. [Rendering direction](../RENDERING.md)

## Measurement-led follow-ups

When repairing the scorecard, retain the mixed 50k scene alongside the stock scene. The mixed case previously exceeded 16.67 ms p95 whole-frame work. Attribute its tail before changing rendering. [Native benchmark](2026-11-30-native-editor-benchmark.md)

After the immediate repairs, profile first-open versus warm Tools/palette script discovery after edits. Assess cold cooked-scene decoding and old/new resource overlap on scene switches. Profile exact picking and small edits on large scenes before introducing additional caches or indexes. Preserve the accepted legacy F2a trade-off. [Performance decision](0046-f2a-measured-performance-tradeoff.md)

Review remaining low-priority refactors against their live callers, with particular care around historical working copies and migration fixtures. Work on editor text through the existing string table as panels change. The current game-localization foundation remains sufficient.

# The parity plan holds parity only; plan documents have owners

**Decided by the user on 2026-12-04.**

"For parity, it will always be gaining parity with Unity and Unreal." Where
creators get stuck is a separate consideration that the Sol session works
on. A CSV tracks the detail, so the plan can be trimmed to what it needs.
The user then chose: keep the job list and the follow-ups list as two
files, list the Unity and Unreal jobs for every area, move budgets,
architecture decisions and creator text out of the plan, and land the
result with an ownership table.

## What moved

| From `PARITY-PLAN.md` | To |
| --- | --- |
| What each area can do, row by row | [parity.csv](../parity.csv), one job per row |
| Budgets and their measurements | [budgets.csv](../budgets.csv); the memory method to [PERFORMANCE](../PERFORMANCE.md#memory-figures) |
| Decisions A1 to A16 | [ARCHITECTURE](../ARCHITECTURE.md#7-decisions) |
| Choosing work from creator friction; agent access through MCP | [DIRECTION](../DIRECTION.md#choosing-work-from-creator-friction) |
| AI authoring rollout (added by the Sol session the same day) | [DIRECTION](../DIRECTION.md#ai-authoring-rollout), text unchanged |
| Queues, review notes, closed phases | [archive](../archive/PARITY-PLAN-2026-12-04.md) |

Section headings in the plan are kept, so links into it still resolve.

## Who owns what

The table is in [AGENTS](../../AGENTS.md#who-owns-which-plan-document). The
parity session owns the plan and its two CSVs; the Sol session owns the
creator sections of DIRECTION and the guidance rollout; BACKLOG and
follow-ups.csv are shared under the rules stated there.

## What keeps it so

`scripts/check.py` limits the plan to 20,000 bytes, checks every row of
parity.csv and budgets.csv, and fails when an area's count of common jobs
in the plan differs from parity.csv. The job list was written by agents
from their knowledge of both engines and is open to the user's correction.

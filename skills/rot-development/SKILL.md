---
name: rot-development
description: Develop Rot Engine and coordinate authorized autonomous development runs. Use for Rot Engine backlog, implementation, and integration work.
---
# Rot Engine development

This skill is a pointer. The way of working is in the repository:

1. Read `AGENTS.md` at the repository root.
2. Use `docs/PLAYBOOK.md` for startup, model routing and verification.
3. For a package run, take the first ready package in your lane in
   `docs/BACKLOG.md` and follow its brief. For a bounded helper assignment,
   start with the assigned revision, paths and checks.

When the user requests persistent goal tracking, use the brief's acceptance
criteria to set one active goal for the authorized scope. Follow the
repository playbook for model selection, review and integration. Keep the goal
active across completed slices and hosted checks, and honor the user's run
limit by finishing the work already in progress before stopping. If the
limit is a percentage of account usage, read the usage meter before
starting each slice.

Apply this only to the Rot Engine repository.

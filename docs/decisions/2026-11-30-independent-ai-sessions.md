# Independent local AI sessions

2026-11-30. Agent decision for P5A-22, reviewed by Astra before implementation.
Extends [Windows local AI transport](2026-11-30-windows-local-ai-transport.md)
and [Trust AI apps once](2026-11-17-trust-ai-apps-once.md).

- The editor has one endpoint per open document generation and one owner
  thread. Each stream gets a fresh server identity, capability and authority.
  Preserve pinned project selection, local editor permissions and the
  existing named trust or unnamed manual approval path. Discovery grants no
  content access. The shipping adapter has no separate enrollment credential.
- Admit eight peers including pending and draining streams, with one ready
  request per peer in a bounded FIFO. Windows reserves one pipe instance for
  rejection and one for listening. Preserve private local-only access,
  deadlines, Pause behavior and human input priority.
- Bind visual approval, grants and capture tickets to the originating stream.
  Recheck the shown identity and generation before changing trust. Serialize
  that decision with retirement. An Allow Always store failure warns and falls
  back to Allow Once for the same live peer. A failed Revoke still retires the
  matching live peers and warns. Stale prompts grant nothing.
- Deny blocks that name before remembered admission. Disconnect retires one
  stream and requires fresh consent on reconnect. Revocation retires matching
  sessions. Other approved streams stay usable. Only named approved peers
  get existing platform file grants. Keep browser consent on its local seam.
- Stop Listening, disabling access, replacement and Close retire the
  generation. The old workspace cancels preparation, drains already-authorized
  publication and delivers terminal receipts before adoption or exit. Transport
  I/O, publisher work and worker joins run outside the registry lock.
- All edits share one scene revision and Undo history. Explicit stale guards
  stay stale. Transport loss cannot replay uncertain edits or retarget
  ordinary calls. Capture owners retain unexpired tickets and their readback
  permit until the worker releases it. Activity comes from the original lease.

Acceptance uses two real local adapters and a declined third on Linux and
Windows, concurrent explicit guards, shared Undo, independent revoke,
capture isolation and old-document drain. Reference Linux p95 stays ≤30 ms.

# P5B-AGENT-WINDOWS-WORKER — Supervise a Windows Agent provider

## Outcome

The Windows Agent worker can exchange a prompt and bounded events with a
provider while the editor stays responsive. Stop and early provider exit
retire descendants that can otherwise keep an adapter or pipe open.

## Why

The native Windows connection can bind an editor-owned turn to its
document. The dock also needs to finish or stop the provider reliably
before a creator can send the next prompt or leave the document.

## Facts

- `crates/rot-editor/src/scene_editor/agent_panel/process.rs` already
  parses Codex output, redacts secrets and bounds time, events, output,
  visible text and diagnostics. Its supervisor uses Linux process groups
  and nonblocking Unix descriptors.
- The workspace forbids first-party unsafe code. The published
  `process-wrap` 11.0.0 standard-library wrappers use the Windows SDK
  already resolved by the workspace. JobObject starts the process
  suspended, assigns it and resumes it only after successful assignment.
  KillOnDrop sets the job's kill-on-close flag. Independent source and
  Windows review must verify the chosen wrapper and its failure path.
- The Windows stock panel adapter approval and retirement checks are
  already integrated. This package needs no user profile, provider
  account, external tool permissions or editor shell changes.

## Do

1. Reuse the current output parser, redaction and budgets. Keep the
   Linux supervisor working through its current entry point. Place
   Windows supervision in a small platform module.
2. With a Windows-only, feature-limited dependency, start a native
   executable in a private Job Object before it can run. Keep the job
   through cleanup. Do not retry uncontained if setup fails. Avoid
   a console window, new executable search paths or shell interpretation.
3. Keep prompt input, stdout and stderr independent. Limit buffered
   data, reopen no inherited private handles and poll for Stop and leader
   exit even if one pipe is blocked. Reap the job on success, Stop,
   error or early exit and keep the existing reader limits.
4. Use the Windows test binary as a fixture provider. Verify prompt
   delivery and a streamed reply, Stop with a blocked pipe, and clean
   leader exit while a descendant holds stdout. Check the actual
   processes have exited. Verify rejection of an oversized event.
   Run the Linux process tests and both exact hosted gates. Review
   process ownership, failure order and bounded buffering independently.

## Done when

- Hosted Windows runs the tests with native pipes and job membership.
  The leader and its descendants are gone after both Stop and early
  exit. Valid output still reaches the existing parser.
- Linux turn supervision and the existing Windows workspace checks pass.

## Not now

Enabling Send or the Windows dock, provider discovery and sign-in,
persistent conversations, or the parity lane's detachable windows.

Sample is the credential-free fixture provider in the editor test binary.

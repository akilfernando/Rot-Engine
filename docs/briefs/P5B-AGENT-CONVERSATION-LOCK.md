# P5B-AGENT-CONVERSATION-LOCK — Release the saved conversation lock when the action ends

## Outcome

Saving or forgetting a conversation releases its private storage lock
when the operation ends, including when another process has inherited
the directory descriptor before exec. An active operation still
blocks conflicting writes, and a stale window still cannot replace or
recreate a newer record.

## Why

A creator may Save Conversation in one editor and immediately continue
from another. Hosted Linux rejected a stale save with unexpected feedback
on PRs 148 and 182. Both retries passed and the failed assertions omitted
the returned error. A synchronized Linux fork holding a private directory
descriptor demonstrated that closing the parent's descriptor alone can
leave the lock held. Explicit unlock let the next nonblocking lock acquire
it immediately.

## Facts

- In the Agent conversation module, `persistence.rs` uses nonblocking
  exclusive flock on the private directory. `Store::publish` and
  `Store::forget` take it before comparing the saved record's digest.
- The lock currently depends on closing the directory descriptor. A
  duplicate or a child before exec shares the same open file description.
- `contention_is_retryable_and_does_not_block_the_editor` covers genuine
  concurrent contention. `stale_save_cannot_replace_a_later_publication_or_recreate_a_forgotten_record`
  covers publication and Forget conflicts.

## Do

1. Add a deterministic regression around `Store::publish`. Keep a
   duplicate of the locked directory description alive past the
   action. Verify that the independent next action gets the correct
   result immediately. Run it against the current implementation and
   capture the returned error.
2. Give both Save and Forget a scoped explicit unlock after the final
   write, sync or early refusal. Preserve the existing nonblocking
   acquisition, private file checks, atomic publication, digest comparison
   and error feedback. Include actual error text in stale assertion failures.
3. Run `cargo test -p rot-editor --locked agent_panel::conversation`.
   Use the existing isolated Linux editor fixture to save an editable
   draft, reopen it, forget it and reopen again. Verify authored bytes
   and AI grants in the scratch project and profile.

## Done when

- The retained-descriptor test fails on the current implementation and
  passes after explicit release. Contention is still retryable while the
  lock is deliberately held. A stale operation preserves the newer record
  or the fact it was forgotten.
- App-scoped Linux replay saves and restores the same text, then forgets
  it. The replay runs with zero provider launches.
- Local gate and exact hosted checks pass.

## Not now

Conversation schema, retention policy, any other directory lock, new
MCP actions or changes to AI permissions.

Sample: disposable Rot Yard Lift Dock and a unique unsent draft.

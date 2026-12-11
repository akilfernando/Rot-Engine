# P5B-AGENT-WINDOWS-CONVERSATION-SAVE

## Creator outcome

On Windows, save the recent text and unsent prompt in Agent, close Rot,
and reopen the same saved scene to continue. A new turn still needs
normal Allow Once. Forget removes the local record and keeps the
conversation visible while the editor is open.

## Starting point

- The dock and in-memory scene continuity already run on Windows.
  The Conversation actions and disk store are currently Linux-only.
- The Linux record stores the exact scene filename, saved scene digest,
  current project directory identity and bounded text. Its publication
  stamp prevents a second editor with a stale observation from saving
  or forgetting newer text.
- Windows already has a private local directory with no-follow checks,
  owner-only records, bounded reads, nonblocking locks and staged writes
  in rot-support. Reuse it for this editor-only feature. Leave MCP
  commands, authority and provider configuration as they are.

## Implementation

1. Share the existing record validation and serializable text model.
   Keep the existing Linux record and slot format. Windows must use
   the verified volume and full directory identity and exact scene
   key, including the saved digest.
2. Verify Windows project ancestry and save only for the current
   saved file. Keep the local store outside the authored project.
   Save or Forget under a nonblocking lock and reject a stale
   observation. Missing records should open normally without creating
   local files.
3. Enable the current Conversation menu and reopen behavior. Apply
   the existing clean-scene and Prefab Mode restrictions. Keep
   storage limited to creator and agent text, the selected provider
   and the unsent prompt. Exclude attachments, screenshots, trust and
   provider session data.

## Verification

- On hosted Windows, complete a stock-adapter turn with Allow Once,
  type an unsent prompt and choose Save Conversation. Restart Rot
  and recover the text only in the matching saved scene. A follow-up
  must request fresh approval. Choose Forget, confirm current text
  stays visible, then restart and confirm the saved text is gone.
  Confirm the authored files match before and after.
- Focused tests must cover stale Save and Forget, distinct project
  and scene revisions, lock contention, unsafe storage and the
  existing Linux record. Run the local gate and both hosted checks.

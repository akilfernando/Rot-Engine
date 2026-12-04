# P5B-AI-REQUEST-FEEDBACK — Report a proposal as a request

**Outcome.** The viewport completion message tells the creator when an
app prepared a review and when it made an authored edit.

**Why.** The native New Scene trial displayed “finished an edit” when a
proposal was ready to review, before any authored change.

**Facts checked at `56aaaa7a`.**

- The viewport already has separate completion text for an editor
  request and an edit. The bridge records the recent completion when the
  app finishes.
- The handler currently uses the same classification for Pause AI Edits
  and edit feedback. Scene requests, reviewed Lua and Build prepare
  proposals through the normal guarded command path.

**Do, in order.**

1. Keep the existing pause and authority checks for proposals. Record
   the scene Open and Create requests, Lua source proposal and Build
   request as editor requests in completion feedback.
2. Cover the classification and the resulting viewport completion in
   focused tests. Check that an ordinary scene edit keeps the edit
   message and a read keeps the request message.
3. In a disposable Linux Two Rooms copy, use an approved stdio app to
   propose a new scene. Verify the viewport status and pending review,
   then dismiss it. Make and Undo a scene edit through the same app
   connection. Verify the edit status and scan the Vulkan log.

**Done when.** A real native review request shows the existing request
completion and a real scene edit shows the existing edit completion.
Pause AI Edits still holds review commands.

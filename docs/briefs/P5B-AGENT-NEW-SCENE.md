# P5B-AGENT-NEW-SCENE — Review a new scene from Agent

## Outcome

A creator reviews an Agent's suggested sibling scene from the dock and
chooses its final name in the ordinary New Scene form.

## Facts

- `component_scene_request.rs` admits a proposal with an authenticated
  creator-approved origin, document epoch and revision. It has separate
  targets for opening and creating a scene. AI Connection offers both.
- `accept_scene_request` rechecks the pending request and admits the
  creator's click before opening the existing New Scene form. The form
  checks the filename at publication and opens the saved sibling.
- The native Agent smoke already proposes a scene from Tally, tests
  Cancel and an occupied filename, creates Landing, then gives a new
  turn one-time approval in Landing. It currently reviews in AI Connection.

## Do

1. Offer **Review New Scene Request** in Agent when the pending creation
   proposal is from a docked turn in the current document. Put the review
   location in the receipt. Keep external creation and scene-open routing.
2. Open the existing New Scene form through the same guarded admission
   used by AI Connection. Keep the suggested name editable and keep the
   composer visible before review in a compact dock.
3. Extend the native Tally path on Linux and Windows to open both reviews
   from Agent after provider completion. Check Cancel, the existing Tally
   filename, the creator's Landing name and fresh approval in the new
   scene. Check a separate external creation offer stays in AI Connection.
4. Update the guide. Repeat the direct review from a plain request with
   signed-in Linux Codex in a disposable project.

## Done when

Agent can propose a sibling while Tally stays open. Cancel and the
occupied filename preserve existing authored files. Confirming Landing
writes and opens that one scene, then a fresh Agent turn needs one-time
approval in it. The creator can use the compact entry and standard form
with the keyboard. Linux and Windows verification pass.

Sample: Ask Agent to prepare a new room in Button Counter, then name it
Landing in the editor.

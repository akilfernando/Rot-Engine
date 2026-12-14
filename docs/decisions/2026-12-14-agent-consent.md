# Session access and Lua publication

Accepted 2026-12-14 for P5B-AI-CONSENT. The creator requested fewer interruptions and chose automatic validated Lua edits for all approved connections with one global review preference.

This updates the approval lifetime in [Agent in the editor](2026-12-04-in-editor-agent.md) and the default in [Reviewed Lua proposals](2026-12-04-reviewed-lua-proposals.md).

## Project access

Repeated prompts interrupted an agreed task across turns. Saving a provider as a trusted external app would carry that decision across editor restarts. **Allow for Session** instead grants access in memory for the chosen docked provider and verified project directory. **Allow Once** and **Deny** remain available.

Every turn still presents fresh credentials. Admission checks the live document, provider, project directory identity and pending peer. Revoking access in AI Connection stops matching work and clears pending reviews, including reviews from finished turns. External app trust remains separate. Disabling AI connections or quitting clears session access. Provider permissions and sandbox controls are unchanged.

## Lua changes

An approved app, including a previously trusted external app, can change Lua source without another click. **Review each Lua edit** restores the diff and Apply step globally. Enabling review while a change is being checked requires review. Disabling it leaves already requested reviews intact. Visual Script, scene replacement and build controls are unchanged.

Validation and publication share the manual path's source and editor checks. Revocation before commit prevents a write. A committed write finishes once and reports success only after reimport confirms the expected asset and source. Inspect the asset if a reply is lost.

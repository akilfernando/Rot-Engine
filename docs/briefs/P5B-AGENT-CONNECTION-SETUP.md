# P5B-AGENT-CONNECTION-SETUP — Surface connection setup inside Agent

## Outcome

A creator with a supported agent can finish the required connection
setup from the dock, keep the draft they already wrote, and send it
when the editor is listening.

## Why

The Agent dock offers Send before the editor is listening. The Host
then reports that the creator must open AI Connection. If AI access is
disabled, Send points the creator to Preferences after the same extra
step. A creator should see the available next action before submitting
a draft.

## Facts

- `component_workspace.rs`, `agent_pane`, controls whether the pane
  can send. It currently uses UI and transform state. The workspace
  preference is available through `ai_listening_allowed`.
- `connection/panel.rs`, `Host::start_panel_turn`, independently
  checks the preference and the Host's listening flag before starting
  a provider or issuing a bridge identity.
- `ai_indicator.rs`, `Host::refresh_ai_status`, already shares
  read-only AI presentation state with the editor. Existing
  `Action::AiConnection` and `Action::Preferences` open the native
  controls.

## Do

1. Reproduce the fresh dock with a draft and listening stopped, plus
   the preference disabled. Use isolated app-scoped input and record
   the current feedback.
2. Present the relevant existing setup action beside the idle composer
   when an installed provider is selected. Open AI Connection when
   access is enabled and listening stopped. Open Preferences when
   access is disabled. Keep the draft editable. Restore Send when the
   creator has enabled listening. Keep controls visible in a short dock.
3. Keep the Host guards, manual Start Listening confirmation, ordinary
   per-turn approval, provider detection, and Stop behavior. Neither the
   shortcut nor Enter may start a listener or provider while setup is
   required. Update the existing Agent guide.

## Done when

- A local test covers the two setup states, visible actions and Enter
  preserving a draft without requesting Send. Ready Enter and active
  Stop keep their existing behavior.
- In an isolated Linux project, type a draft before listening. Open
  the correct settings from Agent, explicitly confirm Start Listening,
  return to the unchanged draft and use a stock docked provider with
  normal Allow Once. Repeat the Preferences path with access disabled.
  Verify at 1280×800 and check reach at 960×600. No automatic changes to
  access or listening and no provider starts during setup.
- Run the affected local and hosted checks.

## Not now

Automatic enrollment, changing preferences or listening defaults,
provider installation, custom trust policy or a separate setup wizard.

Sample: fresh Basic 3D and a read-only request naming the Cube.

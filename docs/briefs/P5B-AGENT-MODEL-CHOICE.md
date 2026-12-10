# P5B-AGENT-MODEL-CHOICE — Choose a model for a docked turn

## Facts

- Stock Claude Code in the empty-object trial reached the Fable limit
  before it made a tool call. A test-only launch with `--model sonnet`
  made the same approved edits.
- The installed Codex `exec` and Claude Code CLIs both expose a
  `--model` option. `agent_panel/process.rs` builds their restricted
  commands. It currently leaves model selection to the provider.
- Agent already lets the creator choose the provider before Send. An
  in-memory scene conversation can retain choices across a sibling visit.

## Steps

1. Let the creator edit the chosen provider's model from Agent. Show the
   current override. An empty value uses the provider's default. Keep
   overrides in the live conversation, per provider, including a return
   to the same in-memory scene conversation.
2. Pass an explicit choice as a single provider argument in the existing
   restricted launch. Use a fixed argument name and preserve the approval
   and MCP settings. A provider error remains visible.
3. Put the control in the guide.

## Checks

- Cover both argv layouts with and without an override. Verify choosing a
  model does not start a turn, and that a fresh conversation, saved chat
  file and a different provider cannot accidentally inherit the choice.
- Verify native keyboard Apply, Cancel and clearing the model. Use the
  normal composer and Allow Once in a disposable project to run the
  installed Claude Code on Sonnet. Confirm the effective model and a real
  MCP read. Use a measuring wrapper only to record the process arguments
  and model, with the same provider command and no user config changes.
- Run the editor gate and independently check the process arguments and
  approval behavior.

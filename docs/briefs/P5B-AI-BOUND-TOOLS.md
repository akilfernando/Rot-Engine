# P5B-AI-BOUND-TOOLS

## Creator outcome

An Agent turn can start work in its already open scene without
attempting to locate or connect to a second editor.

## Facts

- In the Rot Yard refresh trial, signed-in Codex in Agent called
  project_list and received locator_mode before preparing the review.
- The adapter already distinguishes its bound Agent session, a fixed
  locator and external discovery. Only external discovery supports
  project_list, project_connect, project_disconnect and project_new_request.
- The initialize instructions currently suggest project discovery in
  all modes. tools/list and rot_tools search use one shared catalog.
- The standard external catalog measures 34 tools in 14,932 bytes
  including its newline.

## Steps

1. Use the existing adapter mode to give bound clients the open-scene
   starting point in initialize. Keep external discovery instructions
   available for clients that can choose an editor.
2. Show the three connection tools in the external discovery catalog.
   Expose New Project in rot_tools only where the adapter can request
   it. Keep scene editing, reviewed operations and guide search in the
   bound catalog. Keep the existing errors for explicit unsupported
   calls.
3. Check initialize, tools/list and focused command search in bound
   Agent, fixed locator and external discovery modes. Measure the
   serialized lists and confirm no connection was opened by discovery
   of commands.
4. Repeat the plain Rot Yard refresh prompt with signed-in docked
   Codex. Confirm the review appears and record any project lookup
   calls. Keep the requested scene and approved action the same.

## Done when

The local gate and both hosted checks pass. The stock adapter advertises
the usable commands for its mode. The bound native trial reaches the
same reviewed refresh with retained input frames and expectations.

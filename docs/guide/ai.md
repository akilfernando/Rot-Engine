# Work with an AI app

Open the scene you want to work on in Rot Engine. Editor actions and AI
edits can be used together in the same scene.

## Connect and approve an app

1. Click the **AI Connection** indicator or choose **Window → AI
   Connection…**. Check **Allow AI Apps to Connect**.
2. In an MCP-capable AI app, register the `rot-mcp` executable as a
   stdio MCP server. A local install puts it in `~/.local/bin`. See
   [Connecting](../../crates/rot-mcp/README.md#connecting) for app setup
   details. The editor also offers **Connect an AI App…**.
3. Open your AI app in the project folder and ask it to inspect the open
   scene. When Rot asks whether to let the app edit this project, choose
   **Allow Once** to approve the connection for now. **Allow Always**
   remembers the app, and **Deny** refuses access.
4. Check the app's name in **AI Connection**. When working with multiple
   open projects, ask the app to confirm which one it is editing.

## Try and undo a change

1. Ask the app to inspect the scene and add an object named **Guide Cube**.
   Look for it in **Hierarchy**. The app can also work with transforms,
   components, assets and materials. Ask it to look up the available
   operations if you want a particular edit.
2. Choose **Edit → Undo** to reverse the most recent change in either
   the editor or AI app. You can inspect the result yourself between
   requests.
3. Use **File → Save** when you want to keep the current scene.

## Pause AI edits

1. Open **AI Connection** and click **Pause AI Edits** when you want
   some time to edit. The connected app can still read the scene.
2. Clear **Pause AI Edits** in the same panel when the app can continue editing.
3. To end the connection, use **Disconnect** in **AI Connection**.

See the [MCP guide](../../crates/rot-mcp/README.md#working-with-the-scene)
for examples of what you can ask your AI app to do.

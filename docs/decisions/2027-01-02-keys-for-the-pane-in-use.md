# Edit keys for the pane in use

Decided by the agent in P5B-322, not by the user. The brief decided that
Assets works like a project browser, and that a blocked asset command never
falls through to an object.

- **The pane in use is where the last press or the keyboard focus was.**
  Menus, toolbars and dialogs belong to no pane, so the Edit menu and the
  command palette act on the pane left for them.
- **A focused tile counts before the selected asset.** Tab outlines a tile
  without selecting it, and a right-click there would mean that tile too.
  The Edit menu and the command palette still mean that tile while they have
  the keyboard. When its dialog closes, the tile gets the keyboard back.
- **Another pane takes neither.** With an asset selected and the Inspector in
  use, Rename, Duplicate and Delete refuse. The Inspector shows the asset, so
  deleting an object that is selected out of sight would be a surprise. With
  no asset selected they act on the objects as before.
- **Selecting objects by any route gives them the keys**, such as placing an
  asset or an agent's edit.
- **Enter, Space, Tab, Escape and the arrows stay with a focused control**,
  also when one is bound to an asset command or, with Shift, to Build.

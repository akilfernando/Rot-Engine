# The scene a build starts

Decided by the agent in P5B-323, not by the user. The brief decided that
`scene.json` stays first, that a project's only scene is built without being
chosen, and that several scenes are the creator's choice.

- **A scene that cannot be read still counts.** With one broken scene and one
  good one, the command names both and stops. Building the good one would be a
  guess about which game ships.
- **Only files the editor lists as scenes count.** Folders, links and hidden
  files such as `._level.scene.json` are passed over, here and in the warning
  for scenes a build leaves out.
- **A folder with too many entries is an error**, at the limit the editor's
  scene list has. A short list could hide a second scene.
- **A scene another build configuration uses counts too.** The command without
  `--config` builds the project's own settings, and those name none.
- **An error in the startup check names the Lua file**, as Play Checks do. It
  keeps the exit code it had.

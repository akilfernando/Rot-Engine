# The Version Control pane

Package P5B-304. What was built and why.

**The parts.** `scene_editor/version_control/` reads and writes with the
user's own `git`; `version_control_pane.rs`, `_history.rs`, `_work.rs` and
`_discard.rs` draw. Every call passes one door, `run.rs`: file names after
`--` or as `:(top,literal)`, never a shell, a time limit, a limit on what is
read, and a process group that ends as a whole.

**Programs a repository can name** (looked up in `git help config`).

- Off for every call: hooks (`core.hooksPath`), `core.fsmonitor`, pager,
  editor, password prompts and fetching what a partial clone lacks. `log` and
  `diff-tree` run without `diff.external`, `textconv` and signature checks;
  tidying (`gc.auto`, `maintenance.auto`) is off for a commit.
- Refused altogether: `include`, `filter.*.clean/process`, `lfs.extension.*`,
  a program as `core.fsmonitor`, `core.virtualfilesystem`, `core.worktree`
  elsewhere, an owner Git does not trust. Refused for Commit and Discard as
  well: `filter.*.smudge`, `gpg.program`, `gpg.*.program`,
  `gpg.ssh.defaultKeyCommand`.
- Asked about: the hooks a commit runs, from the hooks folder and from
  `hook.*.command`. The answer is kept beside the editor's preferences with a
  hash of the hooks' text, so a changed hook asks again.
- Not reached: credential helpers, `core.sshCommand`, merge drivers, aliases
  (Git does not let one replace a command).

The same keys in the user's own settings are the user's: Git LFS and signing
work, and a commit that cannot be signed fails instead of going unsigned.

**Commit** is `git commit --only`, which takes the files from the folder and
leaves other staged files alone. A new file is made known by name first and
forgotten again if no commit follows. What HEAD says decides whether a commit
was made: a hook after it can fail or hang.

**Discard** never asks Git to write a project file. Each file is copied to
`discarded/` in the recovery folder and read back; the new contents are made
beside the files; the present file keeps a second name until all are in
place and is compared with its copy once more. Any failure puts all back.
Staged text that is in no file is kept too. Copies stay until deleted.

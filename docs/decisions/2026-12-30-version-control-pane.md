# The Version Control pane

Package P5B-304. What was built and why.

`scene_editor/version_control/` works with the user's own `git`. Every call
passes one door, `run.rs`: file names after `--` or as `:(top,literal)`, no
shell, a time limit and a process group that ends as a whole.

**Programs a repository can name** (looked up in `git help config`).

- Off for every call: hooks (`core.hooksPath`), `core.fsmonitor`, pager,
  editor, password prompts, fetching for a partial clone, `diff.external`,
  `textconv`, signature checks and tidying. Git LFS is not started to write
  a file, as a repository can name the program it downloads with.
- Refused altogether: `include`, `filter.*.clean/process`, `lfs.extension.*`,
  a program as `core.fsmonitor`, `core.virtualfilesystem`, `core.worktree`
  elsewhere, an owner Git does not trust. For Commit and Discard as well:
  `filter.*.smudge`, `gpg.program`, `gpg.*.program`,
  `gpg.ssh.defaultKeyCommand` and a hook whose name is not text.
- Asked about: the hooks a commit runs, from the hooks folder and from
  `hook.*.command`. The answer is kept beside the editor's preferences with a
  hash of the hooks' text and of files the commands name.
- Not reached: credential helpers, `core.sshCommand`, merge drivers, aliases.

The same keys in the user's own settings work as in Git.

**Commit** is `git commit --only`, which takes the files from the folder and
leaves other staged files alone. A new file is staged first and taken out
again if no commit follows. HEAD decides whether a commit was made.

**Discard** never asks Git to write a project file. Each file is copied to
`discarded/` in the recovery folder and read back; the new contents are made
beside the files; the present file gets another name until all are in place
and is compared with its copy once more. Any failure puts all back, and
nothing takes the place of a file that another program wrote meanwhile.
Staged text that is in no file is kept too. Copies stay until deleted.

**Cost** for 5,000 changed files and 1,000 commits (debug build, load 10):
status 105 ms, pane shown after 323 ms, a frame 2.6 ms, history 106 ms.

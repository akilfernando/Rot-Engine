# The Version Control pane

Package P5B-304. `scene_editor/version_control/` runs the user's own `git`
through `run.rs`: names after `--` or on standard input, no shell, a time
limit, and a process group that gets INT, then TERM, then KILL, each when some
of it still runs: hook managers put files back on INT. Windows has only KILL.

**Programs a repository can name** (looked up in `git help config`):

- Off for every call: hooks (`core.hooksPath`), `core.fsmonitor`, pager,
  editor, password prompts, fetching for a partial clone, `diff.external`,
  `textconv`, signature checks, tidying, and the filters of Git LFS.
- Refused: `include`, `filter.*.clean/process`, `lfs.extension.*`, a program
  as `core.fsmonitor`, `core.virtualfilesystem`, `core.worktree` elsewhere,
  an untrusted owner; to write also `filter.*.smudge`, `gpg.program`,
  `gpg.*.program`, `gpg.ssh.defaultKeyCommand`, a hook whose name is no text.
- Asked about: the hooks a commit runs. The answer is kept only when each is
  a file in the hooks folder, or a `hook.*.command` that is one file of the
  repository with plain words. Others are asked about each time.
- Not reached: credential helpers, `core.sshCommand`, merge drivers, aliases.

**Commit** does not ask Git to take files by name, as `git commit --only` does:
what a name stands for depends on what else is there. Under the index lock it
builds the last commit plus the exact entries of the ticked files in a copy of
the index (with the original's time, or Git would miss changes of that moment)
and runs the hooks there with `git hook run` (Git 2.36; older ones refuse a
repository with hooks). The branch moves only if it is the one the pane showed,
no merge began, the hooks are as agreed, and the commit differs from its parent
by those entries, no more and no fewer. The new index is on disk before.

**Left open:** milliseconds lie between the last look at branch, merge and lock
file and the commit. **Moves** show by asset ID, equal content or case only.

**Discard** copies each file to `discarded/` in the recovery folder and reads
it back, and staged text the copy lacks, whatever `status` says. Under the index
lock files are set aside, then new ones placed; any failure puts all back. When `.gitattributes` files are among them,
Git gets a folder with these as they will be: `--attr-source` needs Git 2.41.

**Cost**, 5,000 files, 1,000 commits, load 18: pane 562 ms, a frame 2.7 ms.

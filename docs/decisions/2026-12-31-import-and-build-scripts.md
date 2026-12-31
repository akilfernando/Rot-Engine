# Import and build scripts

Package P5B-312. The brief sets what these scripts may do and that a person
allows them once per project. The rest are the building agent's choices, not
the user's. This changes the rule in [Editor scripts](2026-12-02-editor-scripts.md)
that only a person's own command runs a script. The rule still holds for
`run`; `import` and `build` run by themselves once allowed.

**A person answers once per project folder.** The question names each file
and what it declares. **Allow** or **Not Now** is kept in the editor's
preferences (`project_scripts`), under the folder's full path. A copy or a
moved project asks again. Nothing in a project is read for it, so a project
from somebody else cannot answer for the person. Escape and a click beside
the question are Not Now, which is also where Enter starts.

**The answer covers later edits.** It is not tied to the files' contents, as
the one for Git hooks is. A Git hook is any program; these functions run in
the script sandbox with no files, processes or network. The worst a changed
one can do is choose import settings, refuse files, stop a build or put
wrong files into it.

**It can be taken back.** Preferences, General has a switch for each project
answered for. Reset on that page forgets the answers, which asks again. Past
64 projects the oldest answer is forgotten, which asks again too. An answer
that cannot be saved holds until the editor closes, and the Console says so.

**Nothing waits for the answer.** It is asked when no other dialog, edit or
Play is in the way. Until then the functions do not run.

**AI apps cannot answer.** No operation reads or writes the answer. An AI
app that a person lets run programs as them could change the preferences
file, as it could the list of trusted AI apps.

**Reading a file runs its top level.** To learn what a file declares, the
editor evaluates it in the sandbox when the project opens, as it has since
P5B-81. That happens before the question, with no `editor` table and no
function called.

**Files imported before Allow keep their defaults.** Allow does not go back
over them: they may have been changed by hand since. Turning the scripts off
imports the files they had refused, with defaults.

**Apply Import Scripts changes only what the scripts return.** Other settings
stay as they are, and a refused asset is left alone while the rest change.
A texture's role stays too, as materials already use the texture as that.

**An app's import asks for every new ID in `Assets/`.** That includes a second
import of one file, such as its roughness. Files outside `Assets/` ask
nothing, as a scan does not either. The reply says when the scripts are off;
only a person can turn them on.

**A script that reaches its limit stops for all files.** Its message goes to
every new file until an import script changes. Otherwise one endless loop
would hold up the import of a large folder file by file.

**Saved scripts apply once they reload.** A file that arrives in the same
moment as a changed script may still get the last version, as may one that
arrives during Play, when scripts do not reload.

**The Build dialog asks at every build until the scripts are allowed.** That
includes after an earlier Not Now, as a build without its check or licence is
one somebody may ship. Not Now builds and leaves a warning in the result.

**A build script that does not load stops the build.** So does a returned
value, as `return false` would look like a check that failed and was ignored.
A file Lua cannot read counts as a build script when its text assigns `build`:
`build =`, `M.build =`, `["build"] =` or `function M.build(`. A file that is
too large or not UTF-8 is looked through in the same way, up to 1 MiB.

**An import script that does not load keeps new files out.** It counts when its
text assigns `import`, by the same rule. Defaults would stay with the files for
good, while a file kept out is imported once the script is mended. A broken
tool that only has an argument called `import` does this too; the message
names the file to mend. A file the system will not let the editor read does
it as well, but only once the scripts are allowed: nobody knows what it
declares, so the project is not asked about for it alone.

**`after` only adds.** It cannot replace a file of the build, whatever the
case of the name. The limits are 256 files, 256 MiB in all, 64 MiB a copied
file, 1 MiB a text and 6 folders, which is what an archive can hold.

**A command-line build must be told.** `--scripts run` or `skip` is needed as
soon as a file declares `import` or `build`; nothing is written before that is
checked. The answer kept for the editor is not used: it belongs to a person at
the screen, and a build server has another home folder. Files that cannot be
read are named as warnings, as one of them may have held a check. A build from
the editor names them too.

**A misspelled name is an error.** `build` takes `before` and `after` only.
A check that never ran because it was called `befor` would look like one
that passed.

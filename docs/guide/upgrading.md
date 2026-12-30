# Upgrade a project

This page says what changes between Rot Engine versions and what happens
when you open a project saved by another version. The newest version is
first. **Help → About Rot Engine** shows the version you are running.

## Formats in this version

| File | Current version | Opens | Upgraded when opened | Refused |
| --- | --- | --- | --- | --- |
| Scene, `.scene.json` | Scene format version 23 | Version 23 | Versions 1 to 22, rewritten as version 23 | Versions newer than 23 |
| Lua script in a scene | `lua54`, host API 1 to 7 | Host API 1 to 7 | Nothing: each script keeps the host API it was written for | Any other language or host API: the script does not run and its text is kept |
| Project settings, `.rot-project.json` | Not numbered | Settings this version knows; a missing setting takes its default | Nothing: an older file is read as it is | A setting this version does not know, such as one from a newer version |

### Scenes

When you open a version 1 to 22 scene in the editor, Rot Engine converts
it and saves it as version 23 before you edit it. If the conversion or the
save fails, the old file stays as it was. Keep a copy, or commit the
project to version control, before opening it in a new version: an
upgraded scene does not open in an older one.

A scene picked as a destination in the project settings, or opened at an
AI app's request, must already be version 23. Open it once in the editor
to upgrade it.

A scene newer than version 23 was saved by a later Rot Engine. It is not
opened, and the file is not changed.

A version 23 scene with [folders in the Hierarchy](scene.md#put-objects-in-folders) does not
open in a version from before folders: it reports the unknown field `folders`
and leaves the file as it is. Delete the folders, which keeps the objects, to
open the scene there. A scene without folders still opens.

A version 23 scene saved before a joint followed the object it belongs to
is read with each joint's limits and motor turned around, so the joint
moves as it did. Saving writes the new form.

### Scripts

A script records its language and host API version when it is created.
A script written for an older host API keeps running with the functions
that API had. The editor and player run Lua 5.5 for `lua54` scripts; see
[Lua version and compatibility](../LUA-API.md#lua-version-and-compatibility)
for the changes a Lua 5.4 script may meet.

### Project settings

`.rot-project.json` has no version number. A setting that is missing takes
its default, so an older file opens as it is. A file with a setting this
version does not know is refused: Rot Engine reports the error, does not
use the file's settings and leaves the file as it is.

## 0.1.0

The first numbered version. Scenes use format version 23 and scripts use
`lua54` with host API 1 to 7. Scenes saved by earlier development builds,
format versions 1 to 22, are upgraded when opened as described above.

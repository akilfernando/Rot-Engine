Rot Engine Editor for Windows x64
Private trial build • Unsigned

Use the copy and SHA-256 you received from the person running this trial.
Do not redistribute this build. Use a Windows x64 PC with a Vulkan driver,
a desktop session and a writable local folder. You can make a game offline.
You do not need Rust, Git or an AI app.

Open your first project

1. Compare the SHA-256 of the ZIP with the supplied value. In PowerShell,
   use Get-FileHash followed by the quoted full path of the ZIP. Stop if
   it differs. If Windows or your administrator blocks the program, record
   the message and stop. Leave your protection settings in place.
2. Use Extract All to unpack every file into a new, short path, for example
   C:\RotTrial. Keep rot-editor.exe, rot-player.exe and rot-mcp.exe together
   inside rot-engine. Open only projects and scripts you trust.
3. Double-click rot-editor.exe and choose Open Project. Use Browse to
   select the examples\button-counter folder and click Open. You can
   also enter its full path in Location. Opening the folder loads its
   configured Startup Scene, counter.scene.json. To open a specific scene
   directly, choose File > Open Scene or enter its full file path in
   Location. To open Counter from PowerShell, run this in the extracted
   rot-engine folder.

     .\rot-editor.exe --scene .\examples\button-counter\counter.scene.json

   Editing this sample changes the extracted project. Keep a separate copy
   of the entire button-counter folder, including .rot-project.json, if you
   want to save your work outside the trial.

Keep progress across updates

New projects and examples have a Game ID. Include .rot-project.json
when you copy, move or back up the project. Keep the ID for updates.
For a different game made from a copy, use Edit > Project Settings >
Project > Change Game ID > Create Separate Game ID. Previous saves stay
on disk.

If an older project has no ID, choose Set Game ID before building.
To keep previous saves, enter the exact project folder name used to
build the old game and choose Keep Previous Saves. Games using that
name share saves and settings. Choose Create Separate Game ID for a
fresh start.

Try Button Counter

1. Click Play. Tap Space twice. You should still see Counter. Tap Space
   once more. When the door rises, wait for Tally. Check Console for the
   carried count of 3 and "Marker kept at 2.00".
2. Stop Play. Select Marker in Hierarchy. In Inspector, change Transform
   Position Y from 0.5 to 1.0. Press Enter and save with Ctrl+S. Play again
   and tap Space three times. Check for "Marker kept at 2.50".
3. Stop Play. Choose File > Build, choose Folder and a new destination
   outside the editor and sample folders. Leave both scenes listed and
   click Build. You can also build the saved game from PowerShell

     .\rot-editor.exe --build .\examples\button-counter --out ..\CounterGame

4. Close Rot. Move the whole game folder. Double-click application.exe in
   its new location. Check that the third press opens Tally. Run it from a
   terminal to see the log location. Keep the game license and notices
   together with the game. Add credits for your own content separately.

See examples\button-counter\README.md for the scene and script walkthrough.

Optional AI connection

For a temporary connection, point a trusted app's stdio MCP configuration
at the absolute path of this copy of rot-mcp.exe. Review the request in
Rot and approve only the intended project and app. Remove this server from
the app when finished. Keep tokens and private project data out of reports.

Finishing the trial

Use a separate Windows test account if you want isolated settings, recent
projects and logs. Close the editor, game and adapter, save any projects
you want to keep elsewhere, then remove the extracted trial folder and ZIP.
Preferences and logs in the Windows profile may remain. Do not delete
shared settings or other projects.

Report the ZIP hash, Windows version, GPU and driver, display scale,
which step you reached, what happened and the exact error, if any.
Check screenshots and logs for personal paths or secrets before sharing.

Build record and licenses

manifest.json records the source revision, selected target, dependencies
and payload hashes. Rot Engine and the sample are available under MIT or
Apache-2.0 at your option. See LICENSE-MIT and LICENSE-APACHE.

THIRD_PARTY_NOTICES.txt covers the locked workspace. For the dependencies
selected in this Windows kit and components outside Cargo, see
SUPPLEMENTAL_NOTICES.txt and the two indexes, LICENSE-SOURCES.json and
WINDOWS-LICENSE-SOURCES.json. The entry for windows-permissions identifies
the MIT template and explains the missing upstream license file.

The game's own THIRD_PARTY_NOTICES.txt covers the player on Windows and
Linux. Keep it with the exported game.

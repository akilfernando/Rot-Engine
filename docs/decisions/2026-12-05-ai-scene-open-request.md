# Ask the creator to open a saved scene

An approved app can request a scene listed in the current project. The
request records the current document and chooses one pinned saved file.
Rot shows the request in AI Connection with the app and filename.

The creator selects Open to start the existing project scene load. The
usual unsaved-scene decision still applies. This route uses current-format
files. A file that changed while the request waited requires a new
request. The current editor performs the normal connection retirement on
a successful document switch. The new document uses the existing trust
and approval rules.

The pending review can outlive normal app exit. It is withdrawn on
explicit disconnection or loss of the originating approval before Open.
After the creator selects Open, the ordinary editor owns the action.

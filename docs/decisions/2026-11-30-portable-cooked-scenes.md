# Portable cooked scenes and meshes

2026-11-30 · Decided by agent for P5A-07.

Build writes `scene.rotscene` at the startup and every destination resource
root. The app descriptor still selects the file. The player uses its name to
select the reader, so damaged cooked data returns a package error.

Cooked scene version 1 starts with `ROTSCENE`, a little-endian u32 version,
a little-endian u64 payload length, three SHA-256 digests for source,
settings, and dependencies, then a SHA-256 checksum of the other header
fields and payload. The payload consists of tagged scalar, string, array
and string-key map values. Integers, floats, lengths and counts are
little-endian. Scene component semantics follow the authoring schema.
Editable scenes and existing app descriptors retain their formats.

Resolved mesh buffers reuse the indexed little-endian ROTMESH layout and
its normal-policy version. Cooked OBJ meshes store their source SHA-256 in
that header for replay identity. Existing model mesh bytes retain their
zero source sentinel and use the digest of those original packaged bytes.

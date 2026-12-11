# P5B-AI-WINDOWS-LUA-REVIEW

**Outcome.** A Windows creator can take a selected Lua fault into Agent,
ask it to prepare a repair, and apply the exact reviewed change in Rot.

**Why.** Windows can hand the selected Console diagnostic to Agent, but
reviewed Lua source edits stop at the platform dispatch. The creator
needs a complete repair followed by a fresh Play run.

**Facts.** The Linux editor already exposes `lua_script_source_inspect`
and `lua_script_source_propose` through `rot_tools`, including UTF-8
paging and a native diff in AI Connection. The Windows adapter can
discover both operations but dispatch currently rejects them. Windows
already pins and publishes registered Visual Script source through
`platform/guarded_visual_script.rs`, then confirms the accepted digest
after reimport. The existing Console attachment identifies the authored
file and its accepted digest. The published operation list is capped at
15,000 bytes and already advertises both Lua operations.

**Do.**

1. Share the exact Lua asset inspection and proposal route with Windows.
   Read only the ready, registered file identified by the asset ID.
   Refuse a changed path, digest or source during inspection and
   continuation paging. Echo the existing catalog revision when paging
   Windows Lua source. Use the existing scene, catalog, digest and
   request-lease checks. Keep proposals passive until local Apply.
2. Reuse the Windows pinned source mechanisms for reviewed Lua
   publication. Check the local project, catalog, sidecar, source and
   staged bytes before replacing the exact file. Keep the existing
   direct and reviewed Visual Script routes working. Only report success
   after the imported source matches the digest.
3. Update the guide and existing fault instructions. Point a requested
   review at the existing proposal operation and report that it is
   pending only after the editor accepts it. Preserve the current
   one-time project approval and the creator's explicit review.
4. Exercise the full route in a disposable Button Counter copy with
   `host.button` misspelled in Marker. Use the native Console attachment,
   the stock adapter and the private Windows provider fixture.

**Done when.**

- Windows inspection identifies the exact Lua path, asset ID and source
  digest. A no-diff, invalid Lua, expired or stale proposal cannot publish.
  A pending request alone does not change project files.
- The native review shows the changed line. Dismiss or Discard leaves the
  seeded bytes intact. Only Apply publishes the exact repaired file.
  Assets confirms the digest, Play advances without the Marker fault,
  and the scene and other authored files match.
- Focused file and review tests exercise stale source and catalog or
  path replacement. The local gate and hosted Linux and Windows checks
  pass. Inspect the Windows captures and record the provider.

**Not now.** New Lua asset creation on Windows, direct unreviewed Lua
replacement, new advertised tools, approval controls or providers.

# P5B-AI-LUA-SECTION — Open a named Lua reference section

## Outcome

A creator or client that knows a Lua reference heading can go directly
to that page. Clients can continue reading with the existing byte offsets.

## Why

To answer what loads a second scene and when the switch happens, fresh
Codex and Sonnet turns both fetched the Lua guide's index and then the
target page. Each received 40,314 response bytes including newlines.
Both answered correctly. The three refusals in the older Basalt trial
did not recur. The current avoidable step is fetching the index first.

## Facts

- `crates/rot-mcp/src/tool_catalog.rs`, `describe_lua_reference`, handles
  `rot_tools` → `describe` → `topic:lua_api`. It already returns exact
  section headings and offsets in its default first page.
- On the parity base `9b805072`, **Scenes and time scale** starts at
  offset 31,825. The exact adapter measured 23,313 bytes for the initial
  page and 17,001 bytes for the numeric page, including newlines.
- `docs/LUA-API.md` contains two headings titled **Save data**. A title
  that matches more than once needs the available numeric offsets.
- The exact baseline raw `tools/list` had 34 tools and 14,923 bytes
  including its newline. The catalog-only reference opens no project.

## Do

1. Use the pinned exact baseline and the two completed fresh-client
   receipts from the isolated, read-only trial. Verify the baseline
   named request was refused and the numeric route stayed connected.
2. Accept optional `arguments.section` as one exact heading from the
   existing index. Resolve it to the existing page by its numeric
   offset. Handle unknown, malformed and ambiguous choices. Reject a
   request that mixes a title and offset. Keep existing numeric
   requests and their paging output compatible.
3. Advertise the title option in the existing Lua topic guidance and
   add one usage line to the AI guide. Keep the tool names, schemas
   and 15,000-byte cap. Preserve a useful numeric continuation.
4. Run the same fresh Codex and Sonnet task on the candidate. Compare
   accepted Lua calls, bytes, refusals and actual answer. Read-only
   reference requests require zero project operations or approvals.

## Done when

- A known heading returns the same page and continuation as its
  numeric offset. Unknown and ambiguous headings receive actionable
  feedback. Mixed selectors and invalid types receive an argument
  error. Full numeric reconstruction and a subsequent ping pass.
- The actual stdio tool listing retains the same tools and schemas
  and fits the cap. Record the measured bytes.
- The unchanged creator task reproduces the two-fetch baseline and
  a stock client completes a correct answer using fewer reference
  bytes after the change. Report both client outcomes honestly.
- Affected local and exact hosted checks pass.

## Not now

New tools, Lua content rewrites, fuzzy search, changes to the frame
limit or project authority.

Sample: the **Scenes and time scale** heading and the deferred
`host.load_scene("Glacier Terrace.scene.json")` call.

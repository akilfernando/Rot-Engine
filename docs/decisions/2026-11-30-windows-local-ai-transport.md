# Windows local AI transport

2026-11-30. Agent design for P5A-03. Extends
[Trust AI apps once](2026-11-17-trust-ai-apps-once.md) to Windows.

- The editor listens on a local, non-inheritable named pipe. A protected
  DACL grants the current user access, and the OS rejects remote clients.
  The client requests individual data and attribute rights and limits
  impersonation to identification. Default Windows integrity controls apply.
- Before sending app credentials, the adapter verifies the pipe's server
  process ID, user SID, creation time and live process handle. The editor
  verifies the client end. The app name remains the client's reported name.
- Discovery and remembered trust live under private local directories in
  Local AppData. Verify ownership, DACLs and file identity on open handles,
  reject reparse paths and publish only after validation. Treat invalid
  ownership or permissions as unavailable. Recheck remembered trust at
  operation admission, including after a change to file permissions.
- The existing editor approval and stream-bound capability protocol has
  one owner. Deny, disconnect, revoke and document changes retire authority.
  The MCP adapter pins editor incarnation and document generation. Changing
  either requires a new explicit project selection before ordinary calls.
- Programs running as the same user remain cooperating peers, within the
  trust model accepted on 2026-11-17.

[Microsoft named-pipe security](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)
and [handle-based security checks](https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo).

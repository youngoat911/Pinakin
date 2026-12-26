# Troubleshooting

Find the error code you saw, then try the fix in that row. Codes come from `crates/core/src/error.rs` and `crates/daemon/src/protocol.rs`.

## Capture and file errors

| Code | What it means | What to do |
| --- | --- | --- |
| `invalid_input` | The request itself was not valid, for example a bad region or an unknown option. | Check the arguments you passed and try again. |
| `cancelled` | You cancelled the capture, or the compositor closed the request. | Start the capture again when you are ready. |
| `timed_out` | The operation took too long and was stopped. | Try again. If it keeps timing out, check that the compositor is responsive. |
| `io_error` | Reading or writing a file failed. | Check that the output folder exists and is writable, and that the disk is not full. |
| `not_found` | The file or capture you asked for does not exist. | Check the path or id. It may have been moved or deleted. |
| `permission_denied` | Pinakin is not allowed to read or write where it tried. | Check the folder permissions, and whether a sandbox or portal denied access. |
| `already_exists` | The output file is already there and would be overwritten. | Rename or move the existing file, or choose a different output name. |
| `unsupported` | Your compositor or session does not support this operation. | See [compositors.md](compositors.md) for what works where. |
| `internal` | Something failed inside Pinakin without a more specific code. | Run `pinakin doctor`, note what you were doing, and open an issue with both. |

## Daemon errors

| Code | What it means | What to do |
| --- | --- | --- |
| `busy` | The daemon is already handling another request. | Wait for the current capture or recording to finish, then retry. |
| `unauthorized` | The request was not accepted as coming from an allowed client. | Restart the daemon and the client so they share a fresh session. |
| `version_mismatch` | The client and daemon speak different protocol versions. | Update both to the same release, then restart the daemon. |
| `daemon_unavailable` | The client could not reach the daemon at all. | Check that the daemon is running, then restart it if it is not. |

## Agent (MCP) errors

Agent tool calls can also fail with the codes below. The full table, with retry guidance, is in [mcp.md](mcp.md).

| Code | What it means | What to do |
| --- | --- | --- |
| `scope_denied` | The granted scopes do not allow the call. | Grant the scope the call needs, then retry. |
| `busy` | A capture is already in progress. | Wait for it to finish, then retry. |
| `not_found` | The capture, recording, frame or file does not exist. | Check the id or path. |
| `invalid_input` | The request itself was not valid. | Fix the arguments, then retry. |
| `timed_out` | The operation timed out. | Retry. |
| `permission_denied` | The user denied the action, or the system blocked it. | Ask the user, or check permissions. |
| `unsupported` | The compositor does not support the operation. | See [compositors.md](compositors.md). |
| `internal` | Something failed inside Pinakin. | Run `pinakin doctor` and open an issue. |

## Still stuck

Run `pinakin doctor` and include its output in a [check report](https://github.com/youngoat911/Pinakin/issues/new/choose), with your distro, compositor, and the error code you saw. Remove anything personal from pasted output first.

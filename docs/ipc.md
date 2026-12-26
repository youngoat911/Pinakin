# IPC protocol

The daemon's local protocol, for anyone writing another client. The source of truth is `crates/daemon/src/protocol.rs` and its tests; this page describes what they currently say.

> The protocol is not stable before 1.0. Fields and requests may change between releases, so pin the version you tested against.

## Transport

- A Unix stream socket at `$XDG_RUNTIME_DIR/pinakin/daemon.sock`. When `XDG_RUNTIME_DIR` is unset, the daemon falls back to a `pinakin` directory under the system temporary directory.
- Newline delimited JSON: send one request object per line, read one response object per line.
- A single request line may be at most 256 KiB.
- Each request carries a `version` and a client `name`. The daemon only accepts the exact protocol version it speaks; a mismatch is an error, not a negotiation.

```json
{"version":1,"name":"my-client","request":{"method":"status"}}
```

## Naming and approval

The `name` identifies your client. It is how the user sees you in consent prompts and the audit log, so pick something recognisable and stable. Approval and scopes are granted per client name: a new name starts with no scopes, and calls that need one fail until the user grants it. See [privacy.md](privacy.md) for the consent model.

## Requests

The `request` object is tagged by `method`. Argument objects deny unknown fields, so a typo is an error rather than being ignored.

| Method | Arguments | What it does |
| --- | --- | --- |
| `status` | none | Daemon status, including private mode. |
| `capture` | `target`, `output`, `delay_ms`, `format`, `quality`, `scale` | Take a screenshot. |
| `record_start` | `target`, `output`, `format`, `fps`, `quality`, `max_duration_ms`, `include_cursor`, `audio` | Start a recording. |
| `record_stop` | none | Stop the current recording. |
| `list_captures` | `limit` | Recent captures, newest first. |
| `get_capture` | `id` | One capture by id. |
| `delete_capture` | `id` | Delete a capture. |
| `list_recordings` | `limit` | Recent recordings, newest first. |
| `get_recording` | `id` | One recording by id. |
| `delete_recording` | `id` | Delete a recording. |
| `list_frames` | `recording_id`, `at_ms`, `count` | Frames from a recording around a time. |
| `doctor` | none | Environment checks, as in `pinakin doctor`. |
| `audit_tail` | `limit` | The most recent audit log entries. |
| `set_private_mode` | `enabled` | Turn private mode on or off. |

Argument notes:

- `target` is one of `screen`, `window`, `region`, `monitor` or `active_window`. A region capture also carries the rectangle to crop to.
- `output` is a file name, not a path. The daemon writes it inside its state directory and rejects names containing path separators.
- `format` for captures is `png`, `jpeg` or `webp`; for recordings it is the container, such as `mp4` or `webm`.
- `limit` defaults to 20 and is capped at 200.
- Optional fields may be omitted or sent as `null`.

## Responses

Success:

```json
{"ok":true,"result":{"private_mode":false}}
```

Failure:

```json
{"ok":false,"error":{"code":"busy","message":"a capture is already in progress"}}
```

The `code` is stable and safe to branch on; the `message` is for people and may change. Codes are `busy`, `unauthorized`, `version_mismatch` and `daemon_unavailable` at the protocol level, plus the capture and file codes from `crates/core/src/error.rs` such as `not_found`, `permission_denied` and `unsupported`.

## Writing a client

1. Connect to the socket and send requests one per line.
2. Check `ok` before reading `result`, and surface `error.message` to the user.
3. Handle `busy` by waiting and retrying, and `unauthorized` by asking the user to grant your client the scope it needs.
4. Expect the protocol to change before 1.0, and test against the daemon version you ship with.

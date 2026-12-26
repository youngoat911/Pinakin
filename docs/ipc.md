# IPC protocol

The daemon's local protocol, for anyone writing another client. The source of truth is `crates/daemon/src/protocol.rs` and its tests. This page describes what they currently say.

> The protocol is not stable before 1.0. Fields and commands may change between releases, so pin the version you tested against.

## Transport

- One request per connection. The client writes one JSON object and a newline, the daemon answers with one JSON object and a newline, then closes the connection.
- On Linux the daemon listens on the stream socket `$XDG_RUNTIME_DIR/pinakin/daemon.sock`. On macOS it is `~/Library/Caches/pinakin/run/daemon.sock`. The runtime folder is created with mode `0700` and the socket with mode `0600`, so only your user can connect. On Windows it listens on the named pipe `\\.\pipe\pinakin-<hash>`, where `<hash>` is a 16 character hex hash of the runtime folder (`%LOCALAPPDATA%\pinakin\run`).
- A single request may be at most 64 KiB (`MAX_REQUEST_BYTES`).
- There is no protocol version field and no negotiation. A request is the command object itself, with an optional `client` object next to it.

```json
{"client": {"kind": "user", "name": "cli"}, "cmd": "status"}
```

## Who is asking

The `client` object says who sends the request:

| Field | Values | Notes |
| --- | --- | --- |
| `kind` | `user` or `agent` | `user` is the person at the computer, through the CLI, keybinds or the app. `agent` is an AI agent, through `pinakin mcp`. |
| `name` | string | `cli`, `app`, or an agent's MCP client name, such as `claude-code`. |
| `tool` | string, optional | The MCP tool behind the request, for the audit log. |

Without a `client` field, a request counts as the user, with the name `unknown`.

The client identity is self declared. The socket is user only, so every client is one of your own programs, and a program running as you can say it is the user. Approval is a guardrail, not a security boundary. See [privacy.md](privacy.md).

Consent is checked in the daemon before a request runs:

- Private mode refuses every agent request, and the user's own captures. Agents cannot switch private mode off.
- Agents must pass a `display` or `region` unless `agent_full_display` is on.
- Agent requests that capture, or that show existing captures, need approval under the configured `agent_approval` mode. That covers `screenshot`, `record_start`, `list_captures` and `extract_frames`.
- Selection is for the person at the screen. Agents cannot freeze, save or drop a selection.

## Commands

The command is tagged by `cmd`. Argument objects deny unknown fields, so a typo is an error rather than being ignored. Optional fields may be omitted or sent as `null`, and unset fields use the config file. There are 11 commands:

| `cmd` | Arguments | What it does |
| --- | --- | --- |
| `screenshot` | `display`, `region`, `format`, `dir` | Take a screenshot. |
| `status` | none | Daemon status, including private mode and active captures. |
| `record_start` | `display`, `region`, `fps`, `dir` | Start a recording. |
| `record_stop` | `id` | Stop a recording. |
| `list_displays` | none | List the displays. |
| `list_captures` | `limit`, `kind` | Recent screenshots and recordings. |
| `extract_frames` | `path`, `timestamps`, `max_edge` | Extract frames from a recording. |
| `set_private_mode` | `on` | Turn private mode on or off, or toggle it. |
| `select_freeze` | none | Freeze the whole desktop for the selection overlay. |
| `select_save` | `id`, `display`, `area` | Save an area of a frozen frame as a screenshot. |
| `select_discard` | `id` | Drop a frozen frame without saving. |

Argument notes:

- `display` is one monitor, by connector name. `region` is a rectangle in logical coordinates, `{"x": 1, "y": 2, "width": 3, "height": 4}`. The two cannot be combined. With neither, a screenshot covers all displays, and a recording asks you to pick the monitor in the portal dialog.
- `format` for a screenshot is `png` or `jpeg`.
- `dir` is an output folder, as an absolute path. It is not a file name.
- `fps` for a recording is from 1 to 120.
- `id` for `record_stop` names the recording to stop. Without it, the active recording stops.
- `limit` for `list_captures` is from 1 to 200 and defaults to 20. `kind` filters by capture kind, such as `recording`.
- `path` for `extract_frames` is a recording inside the configured video folder. `timestamps` holds 1 to 20 times in seconds from the start. `max_edge` is the longest edge of each frame in pixels and defaults to 1920.
- `on` for `set_private_mode` is the new state. Without it, private mode toggles.
- `id` for `select_save` and `select_discard` is the frozen frame from `select_freeze`. `area` is in logical pixels from that display's top left corner. A frozen frame lives for 300 seconds if nobody saves or discards it.

Examples:

```json
{"cmd": "screenshot", "region": {"x": 1, "y": 2, "width": 3, "height": 4}, "format": "jpeg"}
{"client": {"kind": "agent", "name": "claude-code", "tool": "list_displays"}, "cmd": "list_displays"}
{"cmd": "record_start", "fps": 60}
{"cmd": "list_captures", "kind": "recording", "limit": 3}
{"cmd": "extract_frames", "path": "/v/a.mp4", "timestamps": [0, 1.5]}
{"cmd": "set_private_mode", "on": true}
```

## Replies

A success reply wraps the result in `ok`, tagged by `kind`:

```json
{"ok": {"kind": "private_mode", "on": true}}
```

One example reply for each command:

- `screenshot`: `{"ok": {"kind": "screenshot", "path": "/home/you/Pictures/pinakin-20260101-120000.png", "width": 1920, "height": 1080}}`
- `status`: `{"ok": {"kind": "status", "version": "0.1.0", "pid": 1234, "uptime_secs": 60, "captures_pending": 0, "recordings": [], "private_mode": false, "active": []}}`
- `record_start`: `{"ok": {"kind": "recording_started", "id": "pinakin-20260101-120000.mp4", "path": "/home/you/Videos/pinakin-20260101-120000.mp4", "fps": 60, "elapsed_secs": 0.0}}`
- `record_stop`: `{"ok": {"kind": "recording_saved", "id": "pinakin-20260101-120000.mp4", "path": "/home/you/Videos/pinakin-20260101-120000.mp4", "duration_secs": 5.0, "size_bytes": 123456}}`
- `list_displays`: `{"ok": {"kind": "displays", "displays": [{"name": "DP-1", "width": 1920, "height": 1080, "x": 0, "y": 0, "scale": 1.0}]}}`
- `list_captures`: `{"ok": {"kind": "captures", "captures": [{"path": "/home/you/Pictures/pinakin-20260101-120000.png", "kind": "screenshot", "modified": "2026-01-01T12:00:00+00:00", "size_bytes": 12345}]}}`
- `extract_frames`: `{"ok": {"kind": "frames", "frames": [{"timestamp_secs": 1.0, "path": "/home/you/Videos/frames/frame-1.png", "width": 1920, "height": 1080}]}}`
- `set_private_mode`: `{"ok": {"kind": "private_mode", "on": true}}`
- `select_freeze`: `{"ok": {"kind": "frozen", "id": "abc123", "path": "/run/user/1000/pinakin/frozen.png", "width": 1920, "height": 1080, "displays": [{"name": "DP-1", "width": 1920, "height": 1080, "x": 0, "y": 0, "scale": 1.0}]}}`
- `select_save`: `{"ok": {"kind": "screenshot", "path": "/home/you/Pictures/pinakin-20260101-120000.png", "width": 800, "height": 600}}`
- `select_discard`: `{"ok": {"kind": "discarded", "removed": true}}`

The reply kinds are `screenshot`, `status`, `recording_started`, `recording_saved`, `displays`, `captures`, `frames`, `private_mode`, `frozen` and `discarded`.

- `status` carries `version`, `pid`, `uptime_secs`, `captures_pending`, `recordings`, `private_mode` and `active`.
- `recording_started` carries the recording `id`, `path`, `fps` and `elapsed_secs`. `recording_saved` carries `id`, `path`, `duration_secs` and `size_bytes`.
- `displays` carries a `displays` list, `captures` a `captures` list, and `frames` a `frames` list. Each frame has `timestamp_secs`, `width`, `height` and the PNG file base64 encoded in `png_base64`.
- `private_mode` carries `on`, and `stopped` when switching it on stopped a running recording.
- `frozen` carries the frame `id`, `path`, `width`, `height` and the display layout. `discarded` carries `removed`, which is false if the frame was already gone.

A failure reply wraps the error in `error`:

```json
{"error": {"code": "private_mode", "message": "private mode is on, so Pinakin captures nothing"}}
```

The `code` is stable and safe to branch on. The `message` is for people and may change. Codes come from `Error::code()` and `ErrorReply::new` in the daemon: `private_mode`, `consent_denied`, `approval_timeout`, `approval_unavailable`, `scope_denied`, `agent_not_allowed`, `no_display`, `portal_denied`, `portal_cancelled`, `portal_timeout`, `encoder_unavailable`, `unsupported_platform`, `no_output_dir`, `selection_gone`, `not_found`, `invalid_request`, `daemon_unavailable`, `internal` and `io`.

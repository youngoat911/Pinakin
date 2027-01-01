# Decisions

Choices made where review.md is ambiguous. Each entry gives the milestone, the choice, and why. Entries replaced by a later decision are marked **Superseded** and kept for history. R-numbers refer to the "Resolved decisions" table in review.md.

## M1

### D1. Crates are added in the milestone that needs them
M1 created `core` and `cli`, and M2 adds `daemon`. `mcp`, `app/`, `packaging/` and `config/` come later, in the places section 4 gives.

### D2. Test locations — *Superseded by R12 and R14*
CLI tests live in `crates/cli/tests/`, and daemon tests in `crates/daemon/tests/`. There is no root `tests/` folder. See D16 for the shared mock portal.

### D3. The mock portal runs on a private `dbus-daemon`
Tests start their own `dbus-daemon` with no service directories and point the code under test at it. This means the real portal is never contacted and nothing is auto-activated. Running the tests requires `dbus-daemon`.

### D4. M1 screenshots are full-screen PNGs — *Superseded by R7 and R16 (M2)*

### D5. Output folder as a flag — *Superseded by D20 (config file, M2)*
`--dir` still exists and overrides the config.

### D6. File names are `pinakin-YYYY-MM-DD_HH-MM-SS.<ext>` in local time
These names sort chronologically. On a collision within the same second, `-2`, `-3` and so on is appended. Files are created with `create_new`, so an existing file is never overwritten.

### D7. The portal's own file is moved, not copied (confirmed by R9)
After saving, Pinakin deletes the image the portal wrote for that request, and only that file. If saving fails, the portal's file is kept.

### D8. Portal PNG check — *Superseded by D24 (M2)*

### D9. Errors carry a stable code
Every error has a machine-readable code, and the CLI prints `pinakin: error [code]: message`. The codes so far are:

`no_session_bus`, `portal_unavailable`, `portal_cancelled`, `portal_denied`, `portal_timeout`, `portal_protocol`, `unsupported_uri`, `no_display`, `invalid_region`, `invalid_request`, `config_invalid`, `image_error`, `no_output_dir`, `io`, `daemon_unavailable`, `daemon_protocol`, `daemon_start`, `internal`. Later milestones added more, among them `private_mode`, `scope_denied`, `agent_not_allowed`, `encoder_unavailable`, `selection_gone` (D98) and `daemon_untrusted` (D146).

### D10. Logging goes to stderr, with `--verbose` raising the level to debug
A process run by systemd has its stderr routed to the journal. `RUST_LOG` overrides the level. Also see open issue O2.

### D11. Portal response codes map to errors
Code 1 maps to `portal_cancelled`, and any other non-zero code maps to `portal_denied`.

## M2

### D12. The IPC protocol is one JSON line each way, one request per connection
The client writes one JSON object and a newline, the daemon answers the same way, then closes the connection. A request may be at most 64 KiB. Requests are `{"cmd":"screenshot", ...}` or `{"cmd":"status"}`. Unknown commands and unknown fields are rejected with `invalid_request`. Replies are `{"ok":{...}}` or `{"error":{"code","message"}}`. This is the simplest framing that gives structured errors (5.3), and the MCP server can reuse it in M4. The protocol types and the client live in the `daemon` crate, because both the CLI and MCP need them.

### D13. Socket, permissions and single instance
- **Paths:** the socket is `$XDG_RUNTIME_DIR/pinakin/daemon.sock` and the lock file is `$XDG_RUNTIME_DIR/pinakin/daemon.lock`.
- **Permissions:** the directory is `0700` and the socket `0600` (section 6).
- **Single instance:** a daemon takes an exclusive lock on the lock file and writes its pid into it. A second daemon finds the lock held, prints "already running" and exits with status 0. Only the lock holder may delete a leftover socket, so a stale socket from a crash is replaced safely.
- **Shutdown:** the daemon stops on SIGINT or SIGTERM and removes its socket.

### D14. Portal captures run one at a time
Screenshot requests wait their turn for the portal. `status` and request validation don't wait. This is how "two clients can call the daemon concurrently without conflicts" is met: each client gets its own correct result and file, and the portal never sees overlapping requests (tested in `crates/daemon/tests/daemon.rs` and `crates/cli/tests/shot.rs`).

### D15. Auto-starting the daemon (R17)
If the socket doesn't answer, `pinakin shot` runs its own executable as `pinakin daemon` in a new process group, with stdin, stdout and stderr closed. It then polls the socket every 50 ms for up to 5 s, and otherwise fails with `daemon_unavailable`. When several clients start at once, they may each spawn a daemon. The lock (D13) makes all but one exit. `pinakin status` never starts the daemon. It prints `daemon: not running` and exits with status 1.

### D16. The mock portal lives in `crates/daemon/tests/support/`
The CLI tests include it with `#[path = "../../daemon/tests/support/mod.rs"]`. R14 rules out a test-only crate, and copying it would leave two mocks to keep in sync.

### D17. Test seams are constructor options, not environment variables
`server::Options` takes the D-Bus address, the portal timeout and the display source. Tests pass a private bus, a 300 ms timeout and a fixed monitor list. The real daemon uses the session bus, 30 s (R8) and Wayland. The CLI tests use only standard variables (`XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME` and `DBUS_SESSION_BUS_ADDRESS`), and unset `WAYLAND_DISPLAY`.

### D18. On timeout, the pending portal request is closed
After 30 s, the daemon calls `Request.Close` on the pending request, so the portal drops it. It waits at most 1 s for that call and ignores any error. The client gets `portal_timeout`.

### D19. Regions are in compositor logical coordinates
`--region X,Y,W,H` uses the same coordinates that `niri msg outputs` and `hyprctl monitors` show. Width and height must be positive, and the region must lie inside the desktop, otherwise the error is `invalid_region`. `--display` and `--region` can't be combined: clap rejects the pair, and the daemon returns `invalid_request` for it. Displays are named by connector (e.g. `eDP-1`), from `wl_output.name` or the `xdg-output` name.

### D20. Config file: README key layout, re-read on every request
- **Location:** `$XDG_CONFIG_HOME/pinakin/config.toml`, normally `~/.config/pinakin/config.toml`.
- **Keys:** they follow the README example: `[output] screenshot_dir, video_dir, screenshot_format`, `[recording] fps`, `[privacy] private_mode, agent_approval, audit_log_days`, and a `[hotkeys]` table of strings kept for reference.
- **Values:** `agent_approval` takes `always`, `ask-once` (the default, per R3) or `never`, as the README lists them. Folders must be absolute or start with `~/`.
- **Missing or unknown keys:** a missing file means all defaults. Unknown keys are ignored. In particular, `[recording] container` waits on open decision 3.
- **Reloading:** the daemon reads the file again for each request. This meets "the daemon reloads on change" (5.5) with no file watcher. If the file is invalid, the request fails with `config_invalid`. There is no fallback to the last good config, so a mistake shows up at once.
- **Placement:** the config code is in `core`, so the UI can use it in M6.
- **Scope:** M2 only *uses* `screenshot_dir` and `screenshot_format`. The other settings are parsed and validated now and used by their own milestones.

### D21. Cropping maps logical coordinates onto the portal image (R16)
The portal image is taken to cover the bounding box of all monitors. Pixels per logical unit is the image size divided by that box, computed separately for x and y. This assumes uniform scales, such as the tested 1× and 2× layouts. Scoped screenshots now fail when scales differ or are unknown; mixed-scale setups still need real hardware testing (O3).

Each edge of the crop goes to the nearest pixel, so it reaches at most half a pixel outside the region. Below scale 1 a region can be smaller than a pixel; then the crop is the one pixel that the region is in. Property tests (`crates/core/tests/geometry.rs`) check both on random layouts, at scales from 0.25 to 3.

### D22. JPEG output
JPEGs are saved at quality 90, with the `.jpg` extension, and any alpha channel is dropped. `--format` accepts `png`, `jpeg` or `jpg`. In the config, `screenshot_format` takes `png` or `jpeg`, with `jpg` as an alias.

### D23. A relative `--dir` is resolved by the CLI
The daemon's working directory isn't the caller's, so the CLI makes `--dir` absolute before sending the request. The daemon rejects any relative `dir` with `invalid_request`.

### D24. An uncropped PNG is copied byte for byte; anything else is re-encoded
A full-screen PNG keeps the portal's exact bytes. A crop, a JPEG, or a portal image that isn't a PNG is decoded and re-encoded with the `image` crate. A file that can't be decoded gives `image_error`, nothing is written, and the portal's file is kept.

### D25. Minimum Rust version 1.92
`File::try_lock`, used for the single-instance lock, is stable from 1.89. Since M3 that was not enough on Linux: the GStreamer crates (0.25) need 1.92, and so does Tauri. CI only built with the newest Rust, so nobody noticed. Now the whole workspace declares 1.92, and a CI job builds the CLI and the app with exactly the version in `Cargo.toml`. When a crate or a feature needs a newer one, raise it there, in `packaging/install.sh`, `packaging/build-package.sh` and the rpm spec, and in `docs/install.md` and `docs/CONTRIBUTING.md`.

## M3

### D26. Full-screen recording means one monitor (resolves 5.2 vs section 10)
Section 5.2 allows full-screen recording, and section 10 rules out recording several displays at once. Decided by the user on 2026-12-16: without `--display` or `--region`, the user picks one monitor in the portal dialog. The portal is asked for monitors only (`types = 1`, `multiple = false`). Windows are not offered (R4).

### D27. Restore tokens are built in M3 (5.4)
Decided by the user on 2026-12-16. Sessions ask for `persist_mode = 2` (until revoked). The token from `Start` is saved, and passed to the next `SelectSources` so the picker is skipped.
- **Location:** `$XDG_STATE_HOME/pinakin/restore-tokens.json`, normally `~/.local/state/pinakin/`, mode `0600`, written atomically.
- **Keys:** one token per display name, plus `"*"` for "the user picks". A `--display B` recording never reuses the token for `A`.
- **Bad tokens:** an unreadable file means no tokens. Tokens are a convenience, so file errors are logged, not returned.

### D28. The shared monitor is checked against the one requested
With `--display` or `--region`, the stream's `position` and `size` must both be present and match the monitor's logical rectangle. Missing properties close the session with `source_unverified`. On a mismatch the session is closed, that display's token is dropped, and the error is `wrong_source`. The next attempt shows the picker again.

### D29. One recording at a time
A second `record_start` gets `already_recording`. `record_stop` without a recording gets `not_recording`, and with another id gets `unknown_recording`. The recording id is the file name without `.mp4`, e.g. `pinakin-2026-12-16_21-29-33`, so ids are unique wherever file names are (D6).

### D30. IPC: `record_start`, `record_stop`, and recordings in `status`
- `{"cmd":"record_start","display"?,"region"?,"fps"?,"dir"?}` replies `{"ok":{"kind":"recording_started","id","path","fps","elapsed_secs"}}`.
- `{"cmd":"record_stop","id"?}` replies `{"ok":{"kind":"recording_saved","id","path","duration_secs","size_bytes"}}`.
- `status` gains `recordings`, a list of active recordings with elapsed time.

There is no separate `record_status` command. The MCP `record_status` tool (M4) can read `status`.

### D31. `pinakin toggle` tries to start, and stops on `already_recording`
This needs no extra IPC command. A recording that ended on its own (D34) is reported by the next stop, so a toggle after the compositor closed the stream still prints the saved file. Output: `recording started: <path>`, then `recording saved: <path> (<secs> s, <bytes> bytes)`. `toggle` takes `--display`, `--region`, `--fps` and `--dir`, which only matter when starting.

### D32. Regions must lie inside one monitor; the crop happens in GStreamer
A region is recorded from the monitor that contains it, so a region across two monitors gets `invalid_region` (section 10 excludes multi-monitor recording). The crop is computed from the stream's real pixel size when its caps arrive, so HiDPI streams crop correctly. Every frame is trimmed to even width and height, which H.264 4:2:0 needs.

### D33. Encoders: VA-API first, x264 as the fallback (5.2, R5)
- **Order:** `vah264enc`, then `vah264lpenc`, then `x264enc`. The first one that encodes a 3-frame test clip is used for the life of the daemon. `openh264enc` isn't used, because 5.2 names x264 as the fallback. If none works, the error is `encoder_unavailable`.
- **Bitrate:** 8000 kbit/s at 30 fps, scaled with fps and kept between 2000 and 50000. A keyframe every 2 s.
- **x264 settings:** `speed-preset=veryfast`, `tune=zerolatency`.

### D34. A recording finishes cleanly in every case (5.2)
To finish, EOS is sent into the queue right after the source, so `mp4mux` writes its index. The triggers are:
- `record_stop` or `toggle`
- daemon shutdown on SIGINT, SIGTERM or SIGHUP
- the portal's `Session.Closed` signal, which is what a compositor exit looks like
- an error from the PipeWire source

A source that sends EOS itself is finished as well. The pipeline gets 10 s to write the file. If anything fails, the partial file is deleted and the error is `recording_failed`. That includes stopping before the first frame, which reports "no frames were received".

### D35. Constant frame rate
`pipewiresrc` timestamps frames as they arrive (`do-timestamp`), and resends the last frame every second while the screen is still (`keepalive-time=1000`). `videorate` then produces exactly `fps` frames per second, so the file plays at real speed. The reported duration runs from the first frame to the stop.

### D36. Frame rate is 1 to 120
Both the config (`[recording] fps`) and requests are checked. A value outside the range gives `config_invalid` or `invalid_request`, and the CLI rejects it before calling the daemon.

### D37. The cursor is not requested — *Superseded by D41*

### D38. Test seams for recording are constructor options (as D17)
- **`Options.video_source`:** `PipeWire` in the real daemon. Tests use `TestPattern`, which still runs the whole portal flow (session, token, PipeWire remote) and records a moving test pattern of the stream's size, optionally ending after N frames.
- **`Options.restore_tokens`:** the token file path.
- **Mock portal:** the shared mock implements ScreenCast and Session, including the `Closed` signal.
- **Tool checks:** recording tests check files with `ffprobe` (R15) and need it installed, as they need `dbus-daemon`.

### D39. Portal error messages are generic
Screenshot and ScreenCast share the portal errors, so their messages no longer say "screenshot". The codes are unchanged.

New error codes: `already_recording`, `not_recording`, `unknown_recording`, `wrong_source`, `encoder_unavailable`, `recording_failed`.

## M3 follow-ups (2026-12-21)

### D40. The picker step has a 120 s timeout (closes O6)
Decided by the user on 2026-12-21. `ScreenCast.Start` shows the picker and waits for a person, so it gets 120 s (`Options.picker_timeout`). Every other portal call keeps the 30 s of R8. Either way, a timeout gives `portal_timeout`.

### D41. The compositor draws the cursor into recordings (closes O8)
Decided by the user on 2026-12-21. If the portal's `AvailableCursorModes` includes embedded (2), `SelectSources` asks for `cursor_mode = 2`. Otherwise, including portals without that property, the portal's default is kept. Pinakin draws nothing itself, so section 10's "cursor overlay" stays out.

### D42. Recordings are fragmented MP4 (closes O9)
Decided by the user on 2026-12-21. `mp4mux` writes 1 s fragments (`fragment-duration=1000`), so a recording cut off by SIGKILL or a power loss still plays up to its last full fragment. A clean stop (D34) still writes the full index. Tested by stopping a pipeline without EOS and reading the file with `ffprobe`. These files play in browsers, VLC, mpv and ffmpeg. Very old players may not support fragmented MP4.

## M4

### D43. `pinakin mcp` is a stateless client of the daemon
Each tool is one IPC request, so agents go through the daemon like every other client (R1). The server starts the daemon on the first tool call that needs it, the same way `pinakin shot` does (D15, R17). `initialize` and `tools/list` don't start it. The daemon runs in its own process group, so it outlives the MCP server when the agent shuts that down. The only transport is stdio. The SDK is rmcp 3.16, the official Rust MCP SDK.

### D44. 5.3's audit and private-mode requirements, and R4's scope default, land in M5 — *done in M5 (D54 to D58)*
5.3 requires that every tool call be written to the audit log, and that tools fail clearly in private mode. 5.4 and R4 require agents to pass a display or region. The milestone list puts all of these in M5 ("Private mode, approval policy, scope defaults, indicator, audit log"). I read this as an order of work, not a conflict: M4 builds the tools and M5 puts the checks in front of them. Until M5:
- A `screenshot` with no arguments captures the whole desktop.
- Nothing is audited.

The error shape (D47) already has room for M5's codes.

### D45. Images sent to agents are capped; the saved files are not
- The longest edge is at most 1920 px.
- One image is at most 3.6 MB (4.8 MB as base64).
- All images in one result share 7.2 MB, split evenly. For example, `latest_screenshots` with `n = 20` gives each image 360 KB.

The file is sent unchanged when it fits. Otherwise it is scaled to 1920 px and re-encoded as PNG. If that is still too large, it becomes a JPEG at quality 85, shrunk further until it fits, but not below 256 px. The reason: model APIs limit image and request size (the Claude API allows 5 MB per image and 32 MB per request), and they scale large images down anyway. `screenshot` reports the file's size and the size sent (`sent_width`, `sent_height`).

### D46. MCP screenshots are always PNG
5.3's table says PNG. `default_format` in the config applies only to the CLI and keybinds. MCP files are saved to the configured `screenshot_dir`.

### D47. Results carry JSON metadata; errors carry a code
A successful result holds its images plus text blocks of JSON metadata. A failed call is still a tool result, with `isError: true` and one text block: `{"error": {"code", "message"}}`. It uses the same codes as the CLI and IPC (D9), so an agent can tell `no_display` from `portal_denied` (5.3). Protocol-level errors are reserved for arguments that don't match the schema, and unknown fields are rejected.

### D48. Tool details
- `screenshot {display?, region?}` returns the image, then `id` (the file name without extension, as D29), `path`, `width`, `height`, `sent_width` and `sent_height`.
- `record_start {fps?, region?, display?}` returns `id`, `path` and `fps`. Without `display` or `region`, the user picks a monitor in the portal dialog (D26).
- `record_stop {id}` returns `path`, `duration_secs` and `size_bytes`.
- `record_status` reads `status` (D30) and returns its `recordings`, with elapsed seconds.
- `latest_screenshots {n?}` takes `n` from 1 to 20 (default 5). It returns screenshots from `screenshot_dir`, newest first, including ones the user took. Each image follows its metadata.
- `extract_frames {path, timestamps}` takes 1 to 20 times, in seconds, between 0 and the duration. A time at the very end gives the last frame. The daemon decodes frames with GStreamer (R5) at up to 1920 px. Other times give `invalid_timestamp`. *On Windows it uses Media Foundation (D131).*
- `list_displays` returns a flat list: `name`, `x`, `y`, `width` and `height` (logical, D19), and `scale`.
- `list_captures {limit?, kind?}` takes `limit` from 1 to 200 (default 20) and `kind` of `screenshot` or `recording`.

### D49. `extract_frames` reads only Pinakin's recordings
*Amended by D138: it now takes only what `list_captures` lists as a recording, not any file inside `video_dir`.*
The path must resolve (symlinks followed) to a file inside the configured `video_dir`. Otherwise the error is `path_not_allowed`, or `not_found` if there is no such file. Without this, an agent could use the decoder to read any file the user can.

### D50. `list_captures` scans the output folders
There is no index. The configured screenshot and video folders are listed, taking files named `pinakin-*` ending in `.png` or `.jpg` (screenshots) or `.mp4` (recordings), newest first by modification time. Each entry has `id`, `kind`, `path`, `size_bytes`, `modified` (RFC 3339, local offset), and `width` and `height` for screenshots. Files saved elsewhere with `--dir` are not listed. The gallery's "filter by source" (5.6) needs the M5 audit log, so it waits.

### D51. IPC: `list_displays`, `list_captures`, `extract_frames`
- `{"cmd":"list_displays"}` replies `{"ok":{"kind":"displays","displays":[{"name","logical":{"x","y","width","height"},"scale"}]}}`.
- `{"cmd":"list_captures","limit"?,"kind"?}` replies `{"ok":{"kind":"captures","captures":[...]}}`.
- `{"cmd":"extract_frames","path","timestamps","max_edge"?}` replies `{"ok":{"kind":"frames","frames":[{"timestamp_secs","width","height","png_base64"}]}}`.

New error codes: `path_not_allowed`, `not_found`, `invalid_timestamp`, `media_error` and `image_error`. Replies are not size-capped, because the daemon is the user's own process; requests keep the 64 KiB cap.

### D52. MCP tests at two levels
- `crates/mcp/tests/tools.rs` drives the server in-process with an rmcp client over a pipe, against a daemon and the mock portal (R14).
- `crates/cli/tests/mcp.rs` runs the `pinakin mcp` binary as a child process. It checks that the first tool call starts the daemon, that the daemon outlives the server, that stdout carries only JSON-RPC even with `--verbose`, and that closing stdin ends the server.

## M5

### D53. Requests name their client
A request may carry `"client": {"kind": "user" | "agent", "name", "tool"?}` next to `cmd`. `pinakin mcp` sends `agent`, with the MCP client's own name from the handshake (e.g. `claude-code`, `codex-mcp-client`) and the tool. The CLI sends `user` named `cli`. A request without a client counts as the user, so scripts and older clients keep working. The client is self-declared: the socket is user-only (section 6), so every client is one of the user's own programs. The rules below govern agents acting through Pinakin; they are not a boundary against other programs running as the user.

### D54. Private mode
- It is held by the daemon. It starts from `[privacy] private_mode` (5.5) and is switched with the IPC command `set_private_mode {on?}`, where no value toggles it.
- `pinakin private [on|off]` is a new CLI command, so a keybind can switch it. Without an argument it toggles. Section 4 lists the CLI commands without it, but 5.4 needs a switch before the M6 UI exists.
- While it is on, every agent request fails with `private_mode` (5.3: "a clear error, not an empty result"). The user's `screenshot` and `record_start` fail the same way. The user can still list, read status and stop recordings.
- Switching it on stops and saves a running recording, and the reply includes that recording.
- A screenshot or recording that was already waiting for the portal when it came on is discarded.
- 5.3's "if the daemon is paused" is read as private mode. There is no other pause.
- The runtime state is not saved: a restarted daemon starts from the config value again.
- Agents cannot switch it (`agent_not_allowed`).

### D136. Private mode with a time
`pinakin private on --for 10m` sends `for_secs` with `on: true`, at most a day. `status` and the reply give the seconds that are left.
- **No timer runs.** The daemon keeps the time at which private mode ends, and compares it with the clock whenever something asks: a request, a capture that waited, or `status`. So there is no old timer that could end a newer private mode, and nothing to cancel. Every switch, from anybody, replaces the state and its time together.
- **Late, but never early.** It counts on the monotonic clock, which nobody can set. On Linux that clock stands still during a suspend, so private mode can last longer than asked.
- **The app and the tray** poll `status` every second, so they follow by themselves. They don't show the time yet.
- **A restart** starts from the config, as in D54, and forgets the time.
- **An older daemon** refuses the unknown field, so private mode is not switched at all. The CLI says so. Without `--for` the field isn't sent, and nothing changes for it.

### D55. Scope for agents (R4)
An agent's `screenshot` or `record_start` without a `display` or `region` fails with `scope_denied`. `[privacy] agent_full_display = true` (a new key) allows it, as R4 asks. "Full display" is read as "everything": all monitors for a screenshot, or the monitor picked in the dialog for a recording. Passing a whole monitor by name is always allowed. The user's own captures have no scope rule.

### D56. Approval: desktop notifications, per client name (R3)
Approval uses the README's values: `ask-once` (the default), `always` or `never`. 5.4's "per agent session" is covered by `ask-once`, since an agent's name stays the same across sessions.
- **What needs approval:** agent requests that capture or show captures: `screenshot`, `record_start`, `list_captures` (which also backs `latest_screenshots`) and `extract_frames`. `list_displays`, `record_status` and `record_stop` don't.
- **How Pinakin asks:** a desktop notification titled "Allow <name> to see your screen?", with Allow and Deny buttons. Until M6 there is no UI to ask in.
- **Answers:**
  - Allow lets the request run.
  - Deny or dismissing the notification gives `consent_denied`. A refusal isn't remembered, so the next request asks again.
  - No answer within 60 s gives `approval_timeout`, and the notification is closed.
  - A notification server without action buttons, or none at all, gives `approval_unavailable`. The message points to `agent_approval = "never"`.
- **Remembering:** `ask-once` keeps the names it allowed in `$XDG_STATE_HOME/pinakin/approvals.json` (0600). Deleting the file, or a name in it, makes Pinakin ask again. M6 can show and revoke these.
- **One prompt at a time:** prompts are serialized, so a new agent's parallel requests show one prompt.
- **Allow before close:** servers send ActionInvoked, then NotificationClosed. The daemon reads actions first, and after a close it waits 200 ms for an action that may still arrive. An Allow therefore never reads as a dismissal.

### D57. The indicator is data in `status` until M6
`status` gains `private_mode`, plus `active`: one entry per capture in progress, giving its kind, client and target, such as "display eDP-1" or "region 0,0 800x600". `pinakin status` prints them. The M6 tray and UI show them. A screenshot appears in `active` from its portal call until the file is saved.

### D58. Audit log
- **Where:** `$XDG_STATE_HOME/pinakin/audit.jsonl` (0600, in a 0700 folder), one JSON object per line.
- **Format:** `{"time", "kind", "client", "tool", "args", "result": {"ok": {...}} | {"error": {"code", "message"}}}`.
- **What `tool` holds:** the MCP tool name for agents, and the IPC command for users.
- **What `args` holds:** the request's fields without unset values.
- **What `result` holds:** paths, sizes, ids and counts. It never holds image data: `extract_frames` logs only the number of frames.
- **What is logged:** every request is logged, including refused ones, except the user's `status`, which the app will poll. Every agent call is logged (5.3, the M5 exit criterion).
- **Retention:** entries older than `audit_log_days` are dropped when the first request after start is logged, then at most once a day. 0 keeps everything.
- **Write failures:** a failed write is logged as a warning and does not fail the request, which has already run.

### D59. Recording regions are at least 32×32 (fixes an M3 bug)
The VA-API H.264 encoders on the build machine refuse frames under 32 pixels on a side, while x264 accepts them. Since M3, a smaller region started and then failed at stop with `recording_failed`. `record_start` now refuses such regions up front with `invalid_region`. The limit is in logical units, which is at least as many pixels at scale 1 or more. Screenshots have no minimum.

## M6

### D60. The app is a workspace member, built on demand
`app/src-tauri` (package `pinakin-app`) is in the workspace but not in `default-members`, so `cargo build` and `cargo test` still work without WebKitGTK. Build it with `cargo build -p pinakin-app`, or `--workspace`. Tauri 2.13 needs Rust 1.92, so only this crate sets `rust-version = "1.92"`; the other crates keep 1.89. *Since D25 was corrected, all of them need 1.92.*

### D61. A plain frontend, with no npm
The window is plain HTML, CSS and JavaScript modules in `app/ui`, loaded through Tauri's global API (`withGlobalTauri`). There is no bundler, no framework and no `node_modules`, so building the app needs only Cargo. `custom-protocol` is always on, so the window is always served from the files built into the binary.

### D62. Fonts come from the system
Inter (the mock's font) isn't bundled. The font stack is Inter, then Adwaita Sans (GNOME's build of Inter), Cantarell and `system-ui`. JetBrains Mono falls back to Adwaita Mono, then `monospace`.

### D63. The window reads files; captures go through the daemon
Captures, recordings and private mode go through the daemon as the user client `app`, so they are audited like the CLI. The gallery lists the output folders itself, and the activity page reads the audit log itself. If they went through the daemon, every refresh would add an audit entry. Settings edit `config.toml` directly (5.5: "the UI edits the same file").

### D64. A capture's source comes from the audit log
The gallery's You/Agents filter uses the first audit entry whose result names the file's path. A capture whose entry was pruned (`audit_log_days`), or that was made before M5, has no source: it shows under "Everyone" only, without a badge. The gallery shows the newest 200 captures, the daemon's list limit, and says so when it hits it.

### D65. Live updates by polling
The backend polls the daemon's `status` every second, and checks the output folders and the audit log every 2 seconds, using names, sizes and times. When something changes, it sends the window an event (`status`, `captures-changed`, `activity-changed`) and updates the tray. An action in the window or the tray wakes the loop at once. Polling avoids a file-watcher dependency, and a status call is cheap and unaudited (D58).

### D66. Thumbnails are cached JPEGs
A thumbnail is at most 480 px on its long side, saved as JPEG (quality 80) in `$XDG_CACHE_HOME/pinakin/thumbs` (0700). Its name is a hash of the path, size and modification time. Recordings use the frame at 0.5 s. At most 4 are made at once, and only for tiles on screen. The webview loads them through Tauri's asset protocol, which is scoped to that folder only.

### D67. Only Pinakin's own captures can be opened, copied or deleted
Every file action from the window checks the path first. It must resolve to a `pinakin-*.png|jpg|mp4` file directly inside one of the configured output folders. Delete removes the file after a confirmation dialog, without using the Trash (the mock's choice 4). Copy image puts the PNG on the clipboard through GTK.

### D68. Folders are typed, not picked
5.5's output folders are text fields (`~` allowed), each with an Open button. A folder picker would need a dialog plugin. An invalid value is refused before anything is written, and the field shows the error.

### D69. Settings are edited in place
An edit changes one key with `toml_edit`, so comments and layout survive. It checks the result with the same parser the daemon uses, then writes it atomically (through a symlink if the config is one). Frame rate and audit log retention offer common values, plus the current one if it is different.

### D70. Shortcuts are shown, never installed
*Amended by D80: on niri, Pinakin can write its own `pinakin.kdl`, but still never edits `config.kdl`.*
Wayland apps can't grab global keys, so the Shortcuts tab only shows binds to paste for niri and Hyprland, and steps for COSMIC. It detects the compositor from `XDG_CURRENT_DESKTOP`, `NIRI_SOCKET` and `HYPRLAND_INSTANCE_SIGNATURE`. The keys can be edited there; they are saved in `[hotkeys]` as a reference only (5.5), and the text to paste follows them. The defaults are Super+Shift+S (screenshot), R (record), X (private mode) and O (show or hide the window). D80 and D98 changed some of them since. Pinakin never writes compositor configs.

### D71. `pinakin-app --toggle` shows or hides the window
This is a new flag, for the show/hide keybind (the mock's choice 2). A second `pinakin-app` hands its arguments to the running one (single-instance plugin): `--toggle` shows or hides the window, and anything else shows it.

### D72. Connecting agents
The Connect agents tab follows the mock's choice 1:
- **Claude Code:** Connect runs `claude mcp add --scope user pinakin -- <pinakin> mcp`, and Remove runs `claude mcp remove --scope user pinakin`. The status comes from `claude mcp get pinakin`.
- **Codex:** Connect adds `[mcp_servers.pinakin]` to `~/.codex/config.toml` (or `$CODEX_HOME`), keeping the rest of the file. Remove deletes that table.
- **Any MCP client:** a JSON snippet to copy.

`<pinakin>` is `pinakin` when that is on `PATH`, else the full path of the binary next to the app. The search adds `~/.local/bin` and `~/.cargo/bin`, since apps started by a compositor often have a shorter `PATH`.

### D73. Revoking an approval edits `approvals.json`
The Privacy tab lists the agents remembered under "Ask once" and can revoke each one (the mock's choice 3). Revoke removes the name from the file; the daemon reads the file on every check, so it asks again next time. If the daemon writes a new approval at the same moment, one of the two changes can be lost. The worst case is one extra prompt.

### D74. The tray, and what closing the window does
The tray icon is grey when idle or the daemon is stopped, red while recording, and violet in private mode. Its menu has a status line, Take screenshot, Start/Stop recording, Private mode (a check item), Open Pinakin and Quit. Closing the window hides it while a tray host (a StatusNotifierWatcher) is running; without one, closing quits, so the app is never left unreachable. Quitting the app never stops the daemon or a recording, since the daemon runs in its own process group (section 6). On Linux the tray has no tooltip, so the status line is in the menu.

### D75. The window starts the daemon only when asked
*Replaced by D79.*
Opening the window doesn't start the daemon. A capture button, a tray action or "Start daemon" starts it, running `pinakin daemon` from beside the app, or else from `PATH`. The spawn code is now shared by the CLI and the app (`client::spawn_daemon`).

### D76. The theme follows the desktop
The theme comes from the portal's `org.freedesktop.appearance color-scheme`, and the window follows changes live. Without a preference it follows the webview's `prefers-color-scheme`. Colors use CSS `light-dark()` with the mock's tokens.

### D77. Keyboard use and reduced motion (5.6)
- Every control is reachable with Tab, and a visible focus ring shows where you are.
- Ctrl+1 to Ctrl+4 switch pages.
- Gallery tiles move with the arrow keys. Enter opens, Shift+F10 or the Menu key shows the actions, Delete deletes, and Ctrl+C copies the image (Ctrl+Shift+C copies the path).
- Filter chips and settings tabs move with the arrow keys.
- Menus close with Escape, and dialogs keep the focus inside.
- `prefers-reduced-motion` turns off animations and transitions.
- Live updates keep the focus where it was.

### D78. Install script, contributing guide and labels (asked for on 2026-12-22)
At the user's request, ahead of M7:
- `packaging/install.sh` installs from source in one command. It installs the distro packages for Arch, Fedora, Debian/Ubuntu or openSUSE, Rust through rustup if needed, and the portal backend for the running compositor. It then builds both binaries, puts them in `~/.local/bin`, and adds a menu entry. It lives in `packaging/` because section 4 has no root-level scripts. M7's distro packages, systemd unit and autostart entry are still to come.
- The contributing guide is `docs/CONTRIBUTING.md`, inside section 4's `docs/` folder; GitHub finds it there.
- `.github/` holds the label definitions (`labels.yml`, synced with `sync-labels.sh`), issue templates and the pull-request template. Section 4 doesn't list it; it holds GitHub metadata only.

## M6 fixes on Fedora and niri (2026-12-22)

After the user installed the app on Fedora 44 with niri 26.04, they reported that buttons didn't work, the UI felt rough and the overhead was high. Everything below was checked on that machine (Intel graphics, with an NVIDIA GPU also present).

### D79. The window starts the daemon when it opens
The Home page said "The Pinakin daemon isn't running" on every launch, and the first capture waited for the daemon to start. The app now starts it in the background as it opens. Idle cost: about 14 MB and no CPU.

### D80. On niri, Pinakin reads the config and can write its own binds file
The Home cards showed shortcut keys that weren't bound to anything, and the default record key (Super+Shift+R) is already used in niri's default config. Now:
- The app reads niri's `config.kdl`, following `include` lines. It marks each Pinakin bind as set up (and shows the keys it's really bound to), not set up, or clashing with an existing bind (and shows what that bind does).
- Settings › Shortcuts can save the binds to `~/.config/niri/pinakin.kdl`. The user adds `include "pinakin.kdl"` to `config.kdl` once. Pinakin refuses to replace a `pinakin.kdl` it didn't write (it checks the first line), and it never edits `config.kdl`. `niri validate` accepts the generated file. On a clash, niri lets the later include win and replace the user's bind, so the app warns before saving.
- Home shows the real bound keys. On niri, an action with no bind shows "Add shortcut", which links to the setup.
- The default record key is now Super+Alt+V.
- Hyprland and COSMIC still get text to paste, as before.

### D81. Recording on niri goes through GL, with two repairs
On niri with an Intel GPU, every recording failed with "the pipeline did not start". The causes, and the fixes:
- niri offers only DMA-BUF frames (BGRx with modifiers, variable frame rate), and `videoconvert` can't take DMA-BUF. A PipeWire source is now `pipewiresrc ! glupload ! glcolorconvert ! (NV12) ! gldownload`, which also still accepts shared memory. VA-API's `vapostproc` was tried first, but it can't import XR24.
- niri marks each DMA-BUF chunk as 1 byte long, so `glupload` can't import it and its fallback copy crashed the daemon. A probe on `pipewiresrc` rewraps each such memory at the fd's real size (from `lseek`). It holds the original buffer through a `ParentBufferMeta`, so PipeWire can't reuse the frame while it's still being read.
- Every frame arrived with timestamp 0, so `videorate` collapsed a 5 s recording to 2 frames. The same probe stamps each frame with its arrival time in the pipeline's running time.
- The colour conversion to NV12 runs on the GPU before the download. The daemon went from about 49% to 11–24% of one core while recording 1080p30 with `vah264enc`.
- A recording that fails to start no longer leaves a 0-byte file behind.

### D82. Dropdowns are drawn by the app
WebKitGTK draws a native `<select>` popup in GTK's light theme, which clashed with the app. `select()` in `ui.js` is now a button plus a `listbox` styled with the app's tokens. It supports arrow keys, Home/End, type-ahead, Enter/Space and Escape, returns focus to the button, and keeps the `value` property and `onChange(value, el)` callback its callers used.

### D83. No CSS animation runs for long
The pulsing red recording dot was an infinite CSS animation. WebKit repainted the whole window at the display's refresh rate for the length of every recording, which cost the app about 36% of a core. The dot now changes on the app's existing one-second tick: 1% of a core.

### D84. A recording in progress isn't in the gallery
The growing MP4 changed the folder fingerprint every 2 s. That reloaded the gallery and rebuilt the thumbnail of a half-written video each time. The fingerprint and the capture list now leave out files the daemon is recording into. The file shows up when the recording ends.

### D85. Errors in plain words
Error codes people are likely to meet (a cancelled or refused share dialog, a missing portal or encoder, private mode, and so on) now get a sentence written for people. Other messages are shown as a capitalised sentence. While the share dialog may be open, a toast tells the user to pick a screen, since the dialog can end up behind other windows.

## M7

Built on 2026-12-23 from the user's M7 brief, which settled four things up front: the licence is `MIT OR Apache-2.0`; packages come in the order .rpm, PKGBUILD, .deb; GStreamer and x264 are never bundled; and openh264enc is the last encoder fallback if it works in the pipeline. Package names below were checked in each distro's repositories on 2026-12-23, in containers: Fedora 44, openSUSE Tumbleweed and Leap 16.0, Arch, Debian 13, Ubuntu 24.04 and 26.04. RPM Fusion and Packman were checked by adding them to a container.

### D86. CI checks formatting, clippy, the API docs and every test
`.github/workflows/ci.yml` runs on every pull request and every push to `main`, on Ubuntu 24.04: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked` with `RUSTDOCFLAGS="-D warnings"`, and `cargo test --workspace --locked`, the app included. The tests already needed only a private D-Bus, GStreamer's test pattern and ffprobe, so the runner installs `dbus-daemon`, `ffmpeg`, the GStreamer plugin sets and the WebKitGTK headers.

The code had never been run through rustfmt: the defaults would have changed 567 places. `rustfmt.toml` uses the settings that changed the least of the ones tried (`max_width = 110`, `use_small_heuristics = "Max"`: 181 places), and that reformat is its own commit with no code changes.

### D87. Licence: MIT OR Apache-2.0
`LICENSE-MIT` and `LICENSE-APACHE` are at the root, and every `Cargo.toml` sets `license = "MIT OR Apache-2.0"` through the workspace. The copyright line names "The Pinakin contributors", so it needs no change as people join. The Apache text is the one most Rust crates ship (the terms, without the appendix).

### D135. What a crate has to be like to get in
The packages don't bundle GStreamer or encoders, but every Rust crate is compiled in. `cargo deny check` runs in CI and reads `deny.toml`:

- **Licences.** The ones on the list are permissive, so they fit `MIT OR Apache-2.0`. MPL-2.0 covers only a crate's own files, whose source has to stay available. For an unchanged crate that is crates.io, so it is allowed, but for each crate by name. GPL, LGPL and AGPL crates don't get in, unless they offer one of the listed licences as well.
- **Advisories.** A known flaw, an unmaintained crate or a yanked version stops the build. The first answer is `cargo update -p CRATE`. If there is no fixed version, the advisory goes into `ignore` with its ID, the reason, and what would let us remove it.
- **Two versions of one crate** are only a warning: most of them come from Tauri and the `windows` crates, and we can't choose them.
- **Sources.** Crates come from crates.io only.

An advisory can stop a pull request that has nothing to do with it. That is on purpose: then `main` has the problem too, and a small pull request for it goes first.

### D88. OpenH264 is the last encoder fallback
The order is now `vah264enc`, `vah264lpenc`, `x264enc`, `openh264enc`. OpenH264 was checked in the recorder's own pipeline before it was added: a 1080p test pattern at 30 fps encoded in real time, and the MP4 played back at the right frame count. A new test records 2 s through `Recorder` with it and checks the file with ffprobe; it skips itself where openh264enc isn't installed.

OpenH264 takes different settings: `bitrate` is in bit/s rather than kbit/s, the keyframe interval is `gop-size`, and it is set to `rate-control=bitrate`, `usage-type=screen` and `complexity=low`. It only takes I420, which the existing `videoconvert` before the encoder provides. It is the slowest of the four: in the check above it used a bit over one core at 1080p30, so it stays last.

It matters most on Fedora and openSUSE, whose default repositories have no x264, and on Debian and Ubuntu, where it comes with `gstreamer1.0-plugins-bad`.

### D89. `encoder_unavailable` names the package to install
The message now reads `/etc/os-release` and names the package for that distro, with the command:

| Family | Named first | Also named |
| --- | --- | --- |
| Fedora | `gstreamer1-plugin-openh264` (Fedora's repos; its library is in Fedora's Cisco repo, on by default) | `gstreamer1-plugins-ugly` from RPM Fusion, for x264enc |
| Arch | `gst-plugins-ugly` (x264enc) | |
| Debian, Ubuntu | `gstreamer1.0-plugins-ugly` (x264enc) | |
| openSUSE | `libopenh264-8` from openSUSE's openh264 repository (the one in the main repository is a stub) | `gstreamer-plugins-ugly-codecs` from Packman, for x264enc |
| Other | the plugin set that has x264enc or openh264enc | |

`install.sh` gives the same advice when it finds no encoder after installing.

### D90. The daemon has a systemd user unit, used when it can serve the client
`packaging/systemd/pinakin.service` runs `pinakin daemon` as a simple service, `PartOf` and `After` `graphical-session.target`, with `Restart=on-failure` and 20 s to stop (a recording gets 10 s to finish its file). It isn't enabled by default; `systemctl --user enable pinakin` starts it with the session. Packages install it in `/usr/lib/systemd/user/`, and `install.sh` in `~/.local/share/systemd/user/` with `ExecStart` pointing at its own copy of `pinakin`.

When the daemon isn't running, the CLI, the MCP server and the app now call `client::start_daemon`. It runs `systemctl --user start pinakin.service` when all of these hold, and otherwise starts the daemon detached as before (D15):
- the unit is loaded (`LoadState=loaded`);
- the user manager's environment has `WAYLAND_DISPLAY`, the same one as the client's when the client has one;
- the manager's `XDG_RUNTIME_DIR` is the client's, since that is where the client looks for the socket. This also keeps the integration tests, which use a temporary runtime folder, on the detached start.

`systemctl start` waits for the job, which for a simple service ends as soon as the process runs. A unit that fails to run therefore falls back to the detached start, rather than leaving the client waiting 5 s.

Under systemd, stderr goes to the journal: the daemon sees `JOURNAL_STREAM` and logs at `info` without colours or its own timestamps. This closes O2 wherever the unit is used. `--verbose` doesn't reach a daemon started by systemd; set `RUST_LOG=debug` in a drop-in instead.

Checked on Fedora 44 with niri, with the unit pointing at a debug build: `pinakin private off` started the daemon through systemd in 0.11 s; the journal showed its log lines; `systemctl --user stop` stopped it cleanly; and with the unit removed, the same command started it detached again.

### D91. The window hides while it takes a screenshot (closes O12)
A screenshot from the window, or from the tray while the window is open, now hides the window, waits 250 ms for the compositor to redraw, captures, and shows the window again. A drop guard shows it again on success, on error, and if the capture is cancelled. A window that is hidden or minimized is left alone. Unit tests cover the order and all three endings with a fake window. Recordings don't hide the window: it shows the timer and the Stop button, and a recording of the window's own monitor is what the user chose.

Not yet checked on screen; see the release checklist.

### D92. Starting in the tray at login is a switch, off by default
Settings › General › Startup writes or removes `~/.config/autostart/io.github.youngoat911.pinakin.desktop`, which runs `pinakin-app --hidden`. The file is the setting; it isn't in `config.toml`, because the desktop reads it and other tools may remove it. An entry with `Hidden=true` counts as off.

`--hidden` starts the app without showing its window. The window is now created hidden and shown in `setup`, unless `--hidden` was given and a tray host is running. Without a tray, the window shows anyway, so the app can't start unreachable. A second `--hidden` launch leaves the running app alone.

niri runs XDG autostart entries through systemd's generator (its unit wants `xdg-desktop-autostart.target`). Hyprland doesn't by itself; the docs and `config/hyprland.conf` give `exec-once = pinakin-app --hidden`. COSMIC isn't checked yet.

### D93. Every package installs the same files
`packaging/stage.sh` installs a release build into a staging root, and the spec, the PKGBUILD and the .deb builder all call it:

| Path | What |
| --- | --- |
| `/usr/bin/pinakin`, `/usr/bin/pinakin-app` | the programs |
| `/usr/share/applications/io.github.youngoat911.pinakin.desktop` | the menu entry (`Exec=pinakin-app`) |
| `/usr/share/icons/hicolor/{32x32,128x128,256x256,512x512}/apps/pinakin.png` | icons |
| `/usr/lib/systemd/user/pinakin.service` | the daemon's unit (D90) |
| `/usr/share/pinakin/examples/` | `niri.kdl`, `hyprland.lua`, `hyprland.conf` and `portals/*.conf` (D96, D99) |

The examples are not in `/usr/share/doc`, which minimal Debian and Ubuntu systems leave out. Licences go where each format expects them: `%license` for rpm, `/usr/share/licenses/pinakin/` for Arch, and `/usr/share/doc/pinakin/copyright` (machine-readable format) for the .deb. Release builds carry no debug info, so the rpm has no debuginfo package.

### D94. Package dependencies
GStreamer, its plugins and the encoders come from the distro (the brief). The rule: the plugins the pipeline needs, the portal, and the tray library are hard dependencies. An encoder is a hard dependency only where the default repositories have it and the format has no weak dependencies (Arch). Elsewhere it is a weak one (`Recommends`), which dnf, zypper and apt install by default but which never blocks an install. Encoders outside the default repositories are left to the docs.

Libraries the programs link come from each format's own tools (rpm's automatic requires, `dpkg-shlibdeps`), except on Arch, where they are listed. The tray library is loaded at run time, so it is listed everywhere.

| Needed for | Fedora | openSUSE | Arch | Debian, Ubuntu |
| --- | --- | --- | --- | --- |
| convert, rate, GL, test pattern, decodebin | `gstreamer1-plugins-base` | `gstreamer-plugins-base` | `gst-plugins-base-libs` | `gstreamer1.0-plugins-base`, `gstreamer1.0-gl` |
| `mp4mux`, `videocrop` | `gstreamer1-plugins-good` | `gstreamer-plugins-good` | `gst-plugins-good` | `gstreamer1.0-plugins-good` |
| `h264parse`, VA | `gstreamer1-plugins-bad-free` | `gstreamer-plugins-bad` (also openh264enc) | `gst-plugins-bad` (also openh264enc) | `gstreamer1.0-plugins-bad` (also openh264enc) |
| `pipewiresrc` | `pipewire-gstreamer` | `gstreamer-plugin-pipewire` | `gst-plugin-pipewire` | `gstreamer1.0-pipewire` |
| tray | `libayatana-appindicator-gtk3` | `libayatana-appindicator3-1` | `libayatana-appindicator` | `libayatana-appindicator3-1` |
| encoder, weak or hard | Recommends `gstreamer1-plugin-openh264` | (through `-bad`) | depends `gst-plugins-ugly` | Recommends `gstreamer1.0-plugins-ugly`, `gstreamer1.0-libav` |
| optional | x264: RPM Fusion | x264: Packman | `gst-plugin-va`, `gst-libav`, portal backends | |

All of them also need `xdg-desktop-portal`. The portal backend isn't a dependency: which one is right depends on the compositor, and the README lists them.

### D95. Packages are built and install-tested in clean containers
`packaging/build-package.sh rpm|arch|deb OUTDIR` builds a package as root in a clean container of the target distro, from a copy of the source without `target/`. `packaging/test-install.sh PACKAGE` installs it in another clean container, checks it and removes it. `.github/workflows/packages.yml` runs both with docker on every pull request; the same commands work locally with podman.

- **rpm** builds on Fedora 44, openSUSE Tumbleweed and openSUSE Leap 16.0, from one spec with `%if 0%{?suse_version}` blocks. Each rpm installs only on the distro it was built on. *Since D102, also on Fedora 45, and each rpm's name says which release it is for.*
- **Arch** builds with `makepkg -s` as an unprivileged user. The PKGBUILD's source is the GitHub release tarball with `sha256sums=('SKIP')`; CI puts a tarball of the current source under that name, so makepkg doesn't download it. The real checksum goes in at release. *Since D104, the source is the tarball the release attaches, and the PKGBUILD that CI builds from has its real sum.*
- **deb** builds once, on Ubuntu 24.04, the oldest supported release, so its glibc and library versions are the lowest. It is tested on Debian 13 and Ubuntu 24.04 and 26.04. Debian 13 has Rust 1.85 and Ubuntu 24.04 has 1.75, both older than the app's 1.92, so the build installs Rust with rustup when the distro's is too old. *Replaced by D102: a .deb is built on each release.*

The install test checks that the package installs with only the distro's repositories, that `pinakin --version` and `pinakin-app --version` run, that `ldd` finds every library, that the tray library is present, that the files from D93 are there, that every GStreamer element Pinakin creates exists, that a software H.264 encoder encodes a test pattern to MP4 and that the file decodes again, and that removing the package removes the files. The test pattern is NV12, as the recorder hands every encoder: with no format, Arch's x264, built for 10-bit, picked High 4:4:4 10-bit, which only `gst-libav` decodes. Pinakin's own output, High profile 4:2:0 8-bit from x264 and Constrained Baseline from OpenH264, decodes on Arch with `openh264dec` from `gst-plugins-bad`, so `gst-libav` stays optional there. It cannot check screen capture: a container has no compositor, portal or screen. Capture is never reported as tested from a container.

### D96. The `config/` examples
`config/niri.kdl` and `config/hyprland.conf` (and, since D99, `config/hyprland.lua`) hold the app's default binds (Super+Shift+S, Super+Alt+V, Super+Shift+X, Super+Shift+O; D98 added and changed some), in the same lines Settings › Shortcuts writes; a test fails if they drift. `config/portals/` has `niri-portals.conf`, `hyprland-portals.conf` and `cosmic-portals.conf` with the contents those compositors' packages ship (read from openSUSE Tumbleweed's niri 26.04, hyprland 0.57.2 and xdg-desktop-portal-cosmic), plus comments on when a copy is needed. They are named as xdg-desktop-portal looks for them (`<desktop>-portals.conf`), replacing the README's old `portals.conf.example`.

### D97. Docs
`docs/install.md` (packages, encoders per distro, how the daemon starts, autostart), `docs/compositors.md` (portals and binds), `docs/mcp.md` (connecting agents, tools, the errors agents see) and `docs/privacy.md`. The privacy page says, as the brief asks, that approval is a guardrail and not a security boundary: client names are self-reported, and a program running as the user can call the CLI or edit the config. It states exactly what `agent_approval = "never"` does: it never prompts and never reads or writes `approvals.json`, so any agent that passes the scope rule can capture; private mode, the scope rule and the audit log still apply. It also says that private mode resets to the config value when the daemon restarts. `docs/release-checklist.md` has one table per distro and compositor.

### D99. Hyprland 0.57 reads only Lua, so the binds come in both formats
Hyprland 0.57.0 (2026-10-28) removed its old config format ("config: remove legacy config support", hyprwm/Hyprland#15539); `example/` at the v0.57.2 tag holds only `hyprland.lua`. Arch and openSUSE Tumbleweed ship 0.57.2, while Ubuntu 26.04 ships 0.53.3, which reads only `hyprland.conf`. So `config/hyprland.conf` from D96 does nothing on current Hyprland.

Settings › Shortcuts now offers two Hyprland snippets: `hyprland`, in Lua, one `hl.bind("SUPER + ALT + V", hl.dsp.exec_cmd("pinakin toggle"))` per action, for a file `~/.config/hypr/pinakin.lua` loaded with `require("pinakin")` (as the v0.57.2 example config shows for split files), and `hyprland_conf`, the old `bind =` lines for 0.56 and older. The UI was left alone while it is being reworked, so the second chip shows its id, `hyprland_conf`, rather than a name (O23). `config/hyprland.lua` joins `config/hyprland.conf`, and the packages install both. The start-up commands move to `hl.on("hyprland.start", function() hl.exec_cmd(...) end)`, also from the v0.57.2 example. The test that keeps the examples in step with the app covers all three files. None of this has run on Hyprland yet.

### D134. Shell completions come from the program
`pinakin completions SHELL` prints the script, made by `clap_complete` from the same definitions as the parser. The other way was to write the files at build time. The command won because the script always fits the program it comes from, also for a `cargo install` or a build from source, and because the packages and `install.sh` can call it too (#50). It is hidden from `pinakin --help`: people need it once.

The shells are the ones `clap_complete` knows, so PowerShell comes along for Windows. Elvish does as well, but nobody has tried it.

## After M7

### D98. Drag-to-select, like the Snipping Tool (moves it into scope from review.md section 10)
Section 10 of review.md put a "selection overlay for drag-to-select regions" out of v1, which took coordinates instead. The user asked for it on 2026-12-23 ("capture should select by the user with crop like we have screenshot in windows"). review.md now lists it in 5.1 and 5.2 and strikes it from section 10. It is on its own branch and pull request after M7.

**The flow.** `pinakin-app --select` (or the tray, or Home's Select area) hides the main window if it is open and waits 250 ms (D91), then:

1. The app sends `select_freeze`. The daemon takes one screenshot of the whole desktop through the portal, as for any capture, and keeps it as a PNG in `$XDG_RUNTIME_DIR/pinakin/frozen/` (folder 0700, file 0600). It replies with an id, the path, the size and the monitor layout. The app never talks to the Screenshot or ScreenCast portal; its only portal call is still the Settings interface, for the theme.
2. A full-screen, always-on-top overlay opens on the focused monitor and shows that monitor's part of the frozen frame under a dark veil. The user drags a rectangle, which shows its size. Releasing it confirms. A click does nothing. Esc or a right click cancels, and Enter or Whole screen takes the monitor.
3. For a screenshot, the app sends `select_save` with the id, the display and the area in fractional logical pixels. The daemon cuts the area at exact pixels and saves it to the screenshot folder in the configured format, so the image is what the screen showed when the user asked, without the overlay. The app copies it to the clipboard while the overlay still has focus, since Wayland lets only a focused app set it. Then the overlay closes and the main window comes back if it was open.
4. For a recording (`--select-record`), the overlay closes and the app sends `select_discard`, then `record_start` with the area rounded outwards to whole logical pixels (D32). The window stays hidden while recording if there is a tray to stop the recording from.
5. The result is a toast if the window is open, or a desktop notification if not.

**The frozen frame is the daemon's.** The app reads it but never writes, crops or deletes it. The daemon removes it:
- when it is saved, even if saving fails;
- on `select_discard`;
- when private mode comes on;
- when a new selection starts;
- after 5 minutes (`FROZEN_TTL_SECS`), which covers an app that crashed;
- when the daemon stops;
- when the daemon starts, for frames left by a daemon that crashed.

Unlike other screenshots (D7), the portal's own copy is removed even when freezing fails, because a frozen frame is never worth keeping. An overlay closed by the compositor, or gone with its web process, makes the app discard the frame and bring the window back. The main window's close-to-tray handler no longer applies to the overlay, which it used to hide instead of closing.

**Checks, and who may select.** `select_freeze` and `select_save` count as captures for private mode, so private mode refuses them before the portal is asked. The app also checks its cached status first, so it doesn't hide the window for nothing. Agents get `agent_not_allowed` for all three commands: a selection is drawn by the person at the screen, and agents pass a display or region. A new error code, `selection_gone`, means the frame was cancelled, timed out or dropped by private mode.

**Sizes.** A screenshot needs an area of at least 4×4 logical pixels; anything smaller is a click or a slip of the mouse. The daemon refuses it with `invalid_region` and keeps the frame, so the user can draw again, and the overlay ignores it with a hint. A recording keeps its 32×32 minimum (D59), and the overlay says "A recording needs an area of at least 32 × 32 pixels. Drag again."

**Fractional scales.** Each edge of the area maps to the nearest image pixel (`geometry::area_to_pixels`), and the crop never reaches past the monitor. At 1.25, a pointer on physical pixel 126 reports logical 100.8, and the crop starts at pixel 126. At 1.5, physical 31 is logical 20.666…, and the crop starts at 31. Unit tests and daemon tests check both scales against pixel-coded images.

**Two monitors.** The overlay covers the focused monitor only, and an area can't span two, which matches regions in recordings (D32). The frozen frame is the portal's image of the whole desktop, so the overlay's part of it comes from the layout at freeze time. With two monitors at the same scale this is the same mapping as `--display` (D21). Since #20, scoped screenshots are refused when the displays' scales differ or are unknown, because that mapping assumes one scale (D21, O3). A selection needs the same mapping, both to lay out the overlay and to crop, so `select_freeze` refuses such a layout with `invalid_region` before the portal is asked: "selecting an area is unavailable when display scales differ or are unknown; `pinakin shot` still takes the whole screen". The check is `geometry::check_uniform_scale`, shared with scoped screenshots. Neither layout has run on a real second monitor.

**The audit log.** It records `select_freeze` as `{"frozen": true, width, height}`, with no path because nothing is saved, and `select_discard` as `{"saved": false}`. `select_save` is recorded with the display and the final area in its arguments, and the saved file's path and size in its result. A recording records the final region in `record_start`, as before.

**The UI.** Home's Region card, with its four number fields, becomes an Area card with Select area and Record area. The CLI and MCP keep `--region` and `region` for exact coordinates. The tray gains "Screenshot of an area…" and "Record an area…".

**Keys.** The defaults change to match Windows:

| Action | Keys |
| --- | --- |
| Area screenshot | Super+Shift+S |
| Whole-screen shot | Super+Shift+A (was Super+Shift+S) |
| Area recording | Super+Alt+A |

Super+Alt+R was the first choice for area recording, but the user's niri config binds it to another screen recorder. None of the three is bound in niri's default config, which a test checks when niri is installed, or in the user's config, checked by listing every bind. Hyprland's default config, in both its 0.53 `.conf` and 0.57 `.lua`, binds SUPER + SHIFT + S to "move window to special workspace"; the examples and docs say to remove that line or choose other keys.

A `pinakin.kdl` written before this keeps the old keys until it is saved again. Settings then shows the area shot's keys as taken by "Pinakin's older bind for “Screenshot of the whole screen”; save the file again". Save replaces the file, as before, because it starts with Pinakin's header. If `[hotkeys]` in `config.toml` gives two actions the same keys, the later one is marked as clashing and left out of every snippet, because niri refuses a config that binds a key twice. The Settings page itself is unchanged: the labels and keys come from Rust.

**What was checked.** Daemon tests (`crates/daemon/tests/select.rs`) cover the frozen frame's permissions and folder, the portal's copy, crops on a second monitor and at 1.25 and 1.5, cancel, private mode before and during a selection, mixed and unknown scales, the 4×4 minimum, a failed save, the timeout, the clean-up at start and at stop, a new selection replacing one, agents, a failed portal, and the audit log. Core and app unit tests cover the geometry and the recording minimum.

On Fedora 44 with niri, with one 1920×1080 monitor at scale 1, on 2026-12-23, a debug build of the first version was tried with a real mouse. In that version the app cropped the frame itself. The overlay opened full screen with the frame laid out exactly, a drag saved a 66×187 crop, and a record-mode drag recorded its region. The daemon-owned version then ran on the same machine, as a debug build against a daemon with its own runtime, config and state folders. Freezing left the frame in the daemon's `frozen` folder (folder 0700, file 0600), the portal's screenshot folder kept its file count, and the overlay showed the 1920×1080 frame. Esc, sent as a key event through the WebKit inspector, removed the frame and saved nothing; the audit log has `select_discard` with `saved: false`. A real mouse drag on the overlay drew the area x 609.85, y 116.52, 775.08×599.71, which saved a 775×599 PNG (edges 610 to 1385 and 117 to 716, as rounding each edge gives). It removed the frame and was logged as `select_save` with the display, the area and the path. Enter, the right click, the buttons, the size messages, record mode, two monitors and fractional scales have not run on screen in this version; see S14 to S16 in the release checklist.

## Releases (asked for on 2026-12-23)

### D100. A tag makes a draft release; started by hand, the workflow is a dry run
`.github/workflows/release.yml` runs on tags matching `v*`. Its jobs, in order:

1. `version` runs `packaging/check-version.sh` with the tag (D101).
2. `ci` and `packages` call `ci.yml` and `packages.yml`, which gained a `workflow_call` trigger, so a release runs exactly the checks a pull request runs: formatting, clippy, the API docs, every test, and every package build and install test.
3. `assemble` runs only if all of those pass. It collects the files from the run's artifacts, checks them, writes `SHA256SUMS` and the notes (`packaging/release/assemble.sh`; D102, D105, D106), and keeps them as the artifact `release-vVERSION`.
4. `attest` makes a build attestation for every file (D105).
5. `release` uploads the files to a new **draft** release with `gh release create --draft --verify-tag`. A person reviews and publishes it (`docs/releasing.md`).

**Permissions.** The workflow's default is none (`permissions: {}`). `version`, `ci`, `packages` and `assemble` get `contents: read`. `attest` gets `id-token: write` and `attestations: write`, as `actions/attest` documents; its README also lists `artifact-metadata: write`, but that is for storage records, which it makes only when pushing to a container registry, so it isn't asked for. `release` gets `contents: write`; it is the only job that can write to the repository.

**It never changes a release.** If a release exists for the tag, draft or published, the `release` job stops with an error instead of editing it; a stale draft is deleted by hand (`gh release delete TAG --yes`, which keeps the tag). After uploading, it compares the asset names GitHub kept with the files, since GitHub renames names it doesn't accept and the notes link to the files by name.

**A dry run.** Started from the Actions tab or with `gh workflow run release.yml` (`workflow_dispatch`), the workflow runs the same checks and builds and keeps the files as an artifact, but skips `attest` and `release`. An optional `tag` input also checks the versions against a tag. Attestations are left out because the public Sigstore instance records each signing certificate in a public transparency log, and a dry-run build is not a release. A pull request that changes `release.yml` or `packaging/release/` gets a dry run as well: GitHub starts a workflow by hand only once it is on the default branch ("workflow release.yml not found on the default branch", as `gh workflow run` answered on the branch that added it), so this is how changes to the release machinery are tested before they merge. Once that pull request's run had registered the workflow, starting it by its id from the branch worked: `gh workflow run 465704473 --ref release-pipeline -f tag=v0.1.0`.

**Concurrency.** `ci.yml` and `packages.yml` put `github.workflow` in their concurrency group. In a called workflow that is the caller's name (GitHub documents that the `github` context belongs to the caller), so a release run never cancels a run of the same workflow on `main`, or the other way round. Release runs never cancel each other.

### D101. One version, checked in every file
`packaging/check-version.sh [TAG]` reads the version from `[workspace.package]` in `Cargo.toml` and checks that these agree with it: `app/src-tauri/tauri.conf.json`, the five `pinakin-*` entries in `Cargo.lock`, the spec's `Version` and newest `%changelog` entry, and the PKGBUILD's `pkgver`. It also checks that the spec's `Release`, its newest `%changelog` release and the PKGBUILD's `pkgrel` agree, since the .deb's revision is taken from the spec (D103). Given a tag, the tag must be `v` followed by the version. The release workflow runs it first, and `docs/releasing.md` lists the files to change.

### D102. One tarball, and one package per distro release, named for it
**The source tarball.** `packaging/make-source.sh` makes `pinakin-VERSION.tar.gz` with `git archive HEAD | gzip -9n`, so the same commit always gives the same bytes (two runs on 653b65a gave the same sha256). Every package in CI and in a release is built from it: `build-package.sh KIND OUTDIR SOURCEDIR` unpacks it and builds there, and the rpm's spec comes from inside it. So the release's tarball is exactly what the packages were built from. Without a SOURCEDIR, `build-package.sh` tars the working tree instead, for local builds with uncommitted changes.

**The releases.** One package per release, each built in a clean container of that release and install-tested in another (`packages.yml`, one job each):

| Release | Image | File (0.1.0) |
| --- | --- | --- |
| Fedora 44 | `fedora:44` | `pinakin-0.1.0-1.fc44.x86_64.rpm` |
| Fedora 45 | `fedora:45` | `pinakin-0.1.0-1.fc45.x86_64.rpm` |
| openSUSE Tumbleweed | `opensuse/tumbleweed` | `pinakin-0.1.0-1.suse.tw.x86_64.rpm` |
| openSUSE Leap 16.0 | `opensuse/leap:16.0` | `pinakin-0.1.0-1.suse.lp160.x86_64.rpm` |
| Arch Linux | `archlinux:latest` | `pinakin-0.1.0-1-x86_64.archlinux.pkg.tar.zst` |
| Debian 13 | `debian:trixie` | `pinakin_0.1.0-1+deb13_amd64.deb` |
| Ubuntu 24.04 | `ubuntu:24.04` | `pinakin_0.1.0-1+ubuntu24.04_amd64.deb` |
| Ubuntu 26.04 | `ubuntu:26.04` | `pinakin_0.1.0-1+ubuntu26.04_amd64.deb` |

Fedora gets every release Bodhi listed as current on 2026-12-23: 44 (end of life 2027-06-02) and 45 (2027-12-08). 43 had reached its end of life, and 46 was pending. The list is kept by hand, in `packages.yml`, `assemble.sh` and `docs/install.md`; `docs/releasing.md` says to check Bodhi before each release.

**rpm names.** openSUSE leaves `%dist` empty, so the Tumbleweed and Leap rpms were both `pinakin-0.1.0-1.x86_64.rpm`. When `%dist` is empty on openSUSE, the spec now sets it from `/etc/os-release` to the tags mock gives its openSUSE chroots: `.suse.tw` for Tumbleweed (mock adds the snapshot's date, left out here so that a name doesn't change between rebuilds) and `.suse.lp160` for Leap 16.0. Inside COPR, mock's own `%dist` applies. `rpmspec` in each image gave the four names above.

**One .deb per release.** Each is built on its release, against its own libraries, with the version `0.1.0-1+deb13`, `0.1.0-1+ubuntu24.04` or `0.1.0-1+ubuntu26.04`, from `/etc/os-release`. This replaces D95's single .deb built on Ubuntu 24.04: one file can't name three releases. Ubuntu 26.04 has Rust 1.93 and builds with it; Debian 13 and Ubuntu 24.04 still use rustup (D95).

**Arch.** makepkg names the package `pinakin-0.1.0-1-x86_64.pkg.tar.zst`, which doesn't say Arch, so the copy in the release is renamed `…-x86_64.archlinux.pkg.tar.zst`. pacman reads the package, not its file name: a test package renamed this way installed with `pacman -U ./FILE`. pacman can't install it from a link, though: given a URL, it also fetches `FILE.sig`, and fails when there is none (checked against a local web server). So the notes download it first. Arch's default `makepkg.conf` turns on `debug`, so makepkg also made a `pinakin-debug` package, which CI had uploaded unnoticed next to the real one; its log shows `gdb-add-index` finding no debug symbols to put in it. The PKGBUILD now sets `options=('!debug')`, as the spec sets `debug_package` to nothing (D93), and `build-package.sh` fails unless makepkg made exactly one `pinakin-VERSION` package.

**Safe names.** File names may use only letters, digits and `. _ + -`; `assemble.sh` refuses anything else, and two files with one name. GitHub's REST API docs say it renames asset names with "special characters"; softprops/action-gh-release#446 lists the characters it keeps as letters, digits and `@ - _ + .`. The Debian names use `+`. If GitHub renamed it after all, the `release` job's check (D100) fails before anything is published.

### D103. The .deb passes lintian (closes O16)
lintian 2.122 on Debian 13 found 4 errors in the .deb that `main` built (the Packages run on 653b65a):

| Error | Fix |
| --- | --- |
| `malformed-contact`: the Maintainer field held a URL | The Maintainer is Ankit Kumar, with the user's git commit email, as asked on 2026-12-23 (`packaging/deb/build-deb.sh`) |
| `no-changelog`: no `changelog.Debian.gz` | `build-deb.sh` writes one entry, dated from `Cargo.toml`'s time in the tarball (the commit's time), with the release's codename |
| `unstripped-binary-or-object`, for both programs | `strip --remove-section=.comment --remove-section=.note --strip-unneeded`, as `dh_strip` does |

It also adds `DEBIAN/md5sums` (lintian's `no-md5sums-control-file`, an info tag). The new Debian 13 .deb has no errors. What remains: `no-manual-page` warnings for both programs, and `hardening-no-fortify-functions` notes, which are expected for Rust programs, since they don't use glibc's fortified functions. Each .deb build now runs `lintian --fail-on error` with its own release's lintian, and each Arch build runs namcap and fails on any `E:` line. In the dry runs, Ubuntu 24.04's and 26.04's lintian found no errors either.

namcap found no errors in the Arch package. It warned that five libraries the programs link weren't listed (glibc, libgcc, gdk-pixbuf2, cairo and dbus), nor hicolor-icon-theme, which owns the icon folders. It also warned that gcc-libs might not be needed: it is now a meta package that pulls in all of GCC's runtime libraries, and the programs link only `libgcc_s` from libgcc. The PKGBUILD now lists those six, with libgcc instead of gcc-libs. Its other warnings are about the GStreamer plugins, the portal and the tray library, which Pinakin loads at run time, where namcap can't see them. It also calls `ld-linux-x86-64.so.2` an unused library: both programs list the dynamic loader as needed (`readelf -d`) but call nothing in it, and every dynamic program loads it anyway.

### D104. The PKGBUILD downloads the release's own tarball (closes O17)
The PKGBUILD's source is `$url/releases/download/v$pkgver/$pkgname-$pkgver.tar.gz`, the tarball from D102, not GitHub's generated archive. The repository's copy can't hold the sum, since the tarball contains that file and is made after the tag, so that copy keeps `SKIP`. `make-source.sh` writes a PKGBUILD with the tarball's real sha256 next to the tarball. CI builds the Arch package from that copy, so makepkg checks the sum; the release attaches it; and the AUR gets it (D109). The `# Maintainer:` line spells the email out with "at" and "dot", as the AUR submission guidelines ask.

### D105. SHA256SUMS and build attestations, but no signing key yet
`SHA256SUMS` lists the sha256 of every other file. `actions/attest@v4` makes a signed SLSA build provenance attestation for every file, `SHA256SUMS` included. Anyone can check that a file came from this repository's release workflow at the tagged commit: `gh attestation verify FILE --repo youngoat911/pinakin --signer-workflow youngoat911/pinakin/.github/workflows/release.yml`. The packages themselves are still not signed with an OpenPGP key, so O15 stays open for that.

### D106. Release notes come from a template
`packaging/release/notes.md` holds the notes, with `@VERSION@` and `@INSTALL@`. `assemble.sh` fills in the install commands from the real file names, one per release: `dnf install URL`, `zypper install --allow-unsigned-rpm URL`, `curl -LO URL && pacman -U ./FILE` (D102), and `wget URL && apt install ./FILE`, since apt takes no URLs. wget is in Debian's and Ubuntu's standard installs (priority `standard`, and `ubuntu-standard` depends on it), while curl is optional there; pacman depends on curl. The notes also say what Pinakin does, how to check a download (D105), and the known limits, naming Hyprland and COSMIC as untested. "Changes in this release" and "Known limits" are updated by hand for each release (`docs/releasing.md`).

### D107. README, install docs and the Settings strings (closes O23)
The README's status line no longer says M7 is in review. Installation starts with the packages, then the install script, then building by hand. The `curl … | bash` line no longer waits for the repository to be public, since it is. `docs/install.md` lists each release's file. Two strings in `app/ui/js/pages/settings.js` change, the only UI file touched while the UI is being reworked: the `hyprland_conf` chip reads "Hyprland 0.56 or older", and the "Start in the tray" caption points to `hl.on("hyprland.start", …)` in `hyprland.lua`, with `exec-once` for 0.56 and older.

### D108. COPR: prepared, not set up
COPR can build the same spec for Fedora and openSUSE and serve the rpms as a signed repository that updates with the system. `.copr/Makefile` implements COPR's "make srpm" method, which runs as root in a Fedora chroot with network. It calls `packaging/rpm/make-srpm.sh`, which makes the tarball, runs `cargo vendor --locked` into a second tarball, and builds a source rpm with the spec's `vendored` switch on. The builds themselves then need no network: a COPR project has none unless it is created with `--enable-net on` (copr-cli's default is `off`). The crates come to 509 folders: 768 MB unpacked, 57 MB as `.tar.xz`. The chroots are `fedora-44-x86_64`, `fedora-45-x86_64`, `opensuse-tumbleweed-x86_64` and `opensuse-leap-16.0-x86_64`, all offered by COPR on 2026-12-23. The steps that need an account are in `docs/releasing.md`.

### D109. The AUR: prepared, not submitted
The AUR has no `pinakin`, `pinakin-bin` or `pinakin-git`, and Arch's repositories have no `pinakin` (checked 2026-12-23). The package builds a fixed version from source, so its name has no suffix, as the AUR submission guidelines say. `packaging/aur/prepare.sh VERSION OUTDIR` downloads the release's PKGBUILD (D104), writes `.SRCINFO` with `makepkg --printsrcinfo` (in an Arch container when not on Arch, since makepkg won't run as root), adds `LICENSE`, and runs namcap. `LICENSE` is 0BSD, which the guidelines encourage for an AUR repository's files, with the text from Arch's devtools. The steps that need an account are in `docs/releasing.md`.

### D110. A signed apt repository: proposed, not built
`docs/apt-repository.md` proposes one suite per Debian and Ubuntu release, made with reprepro, signed with a key used only for it, hosted as static files, and added by users as a deb822 `.sources` file whose `Signed-By` points into `/etc/apt/keyrings/`. All three releases package reprepro and have `/etc/apt/keyrings`. Nothing is built.

## A shorter README (asked for on 2026-12-24)

### D111. The README is for setting up; the details live in docs/
The README now holds only what a new user needs:
- what Pinakin is, and its status;
- installing, in four steps: the package, the portal backend, opening the app, keybinds;
- the main commands with their suggested keys;
- connecting an agent;
- a privacy summary and the known limits;
- removing Pinakin, building from source, contributing and the licence.

It went from 304 lines to about 150. Each distro's install command is the one from the release notes, in a collapsed block, so readers see only their own. The rest moved, word for word where it could:

| What | Now in |
| --- | --- |
| The commands, capture options, the app's pages, the tray, the config file | `docs/usage.md` (new) |
| Keybinds for each compositor, portal backends | `docs/compositors.md` (already there) |
| The GNOME notes and the session check | `docs/compositors.md`, in a new GNOME section |
| What the install script does, building by hand and what that needs | `docs/install.md` |
| The install script's options | `install.sh --help` |
| The MCP tools | `docs/mcp.md` (already there) |
| The privacy details | `docs/privacy.md` (already there) |
| The development commands and the code layout | `docs/CONTRIBUTING.md` (already there) |

The roadmap is gone: every milestone is merged and 0.1.0 is out. The "Supported platforms" table listed the same three compositors for every distro; the install list and the status line now say this.

The install commands name the version. So `packaging/check-version.sh` now also requires every release link and package name in the README to carry the current version, and `docs/releasing.md` lists the README among the files to bump.

CONTRIBUTING's code map no longer says distro packages come later. It also no longer links `review.md`, which isn't in the repository.

## Social Winter of Code (asked for on 2026-12-25)

### D112. SWoC27 labels and how issues are claimed
Pinakin is listed in Social Winter of Code, Season 7, whose coding period runs from 1 January to 30 March 2027. swoc.in grades each merged pull request as Easy (+20), Medium (+30) or Hard (+40), and calls the season `#SWoC27`. It doesn't publish label names (checked 2026-12-25). The programme's creator labels issues in their own repository (`praveenscience/One-File-Tools`) `SWoC27` plus one of `Easy`, `Medium` and `Hard`, so Pinakin uses those names and colours, in `.github/labels.yml`. It also adds `area: ci`, for the workflows and repository checks.

How SWoC issues are claimed is in CONTRIBUTING:
- Contributors comment on an issue and wait to be assigned.
- They work on one issue at a time.
- An assigned issue with no activity for 7 days may be reassigned.
- A maintainer adds the issue's labels to the pull request when merging it.

The `out of scope` label's description, CONTRIBUTING and the feature request template pointed to the build plan or to the README's old "Out of scope (v1)" heading. They now point to "Not planned for v1" under the README's Known limits.

## Windows and macOS (asked for on 2026-12-25)

### D113. Windows and macOS: the groundwork now, capture later
The user wants Pinakin on Windows and macOS too, Windows first. Nobody here has a Windows PC or a Mac to test on. So the shared groundwork is done here, and the parts that need a real machine become SWoC27 issues.

**Linux is unchanged.** The portal, Wayland, PipeWire and GStreamer code is the same, and Linux-only. Its crates (`zbus`, `wayland-client`, `wayland-protocols`, `futures-util`, the `gstreamer` crates, and core's `serde_json`) moved to `[target.'cfg(target_os = "linux")'.dependencies]` sections. So Windows and macOS build without D-Bus, Wayland or GStreamer. Other Unix systems, such as FreeBSD, count as "elsewhere" too.

**Capture elsewhere fails cleanly.** Screenshots, selections, recordings, listing displays and extracting frames fail with the new error code `unsupported_platform` ("taking screenshots is not supported on windows yet…"). Everything else works there: the config, the capture list, private mode, status, the audit log, the MCP server and the CLI. *Windows lists its displays since D125, takes screenshots since D126, records since D130 and reads frames since D131.*

**The seam.** `pinakin_core::Desktop` is the session a capture goes through: on Linux, the session bus. `take_screenshot`, `freeze` and the approval prompt take a `Desktop` instead of a `zbus::Connection`. Elsewhere `Desktop::connect` fails with `unsupported_platform`. A Windows backend makes it succeed and fills in the capture. Modules that exist only on Linux (`portal`, `screencast`, `recorder`) are left out elsewhere, and `displays` has a stub in `crates/core/src/unsupported/`. There is no backend trait yet: with only one real backend, it would be drawn from Linux alone. The first Windows backend should shape it.

**The daemon's channel** is in `crates/daemon/src/transport.rs`:
- Linux and macOS: the Unix socket, as before.
- Windows: a named pipe, `\\.\pipe\pinakin-` followed by a 64-bit FNV-1a hash of the runtime folder. The hash is fixed, unlike std's hasher, so the CLI and the app compute the same name even when built apart. The folder is in the user's profile, so each user and each test gets its own pipe.
- The pipe takes local clients only: tokio's `reject_remote_clients` is on by default (checked in tokio 1.54.2).
- The first instance fails if any other process already holds the name.
- Windows' default pipe permissions give full control to the creator, administrators and SYSTEM, and only read access to everyone else ("Named Pipe Security and Access Rights", Microsoft Learn, checked 2026-12-25). So other users can open the pipe but can't send a request.
- The daemon opens a new pipe instance as each client connects. A client that finds every instance busy retries for up to 2 s.

**Folders.**
- Runtime folder (lock file, socket, frozen frames): `$XDG_RUNTIME_DIR/pinakin` on Linux, as before. Elsewhere it is `pinakin/run` in the cache folder (`%LOCALAPPDATA%`, `~/Library/Caches`), because `dirs::runtime_dir()` is `None` there.
- State folder (audit log, approvals, restore tokens): `$XDG_STATE_HOME/pinakin` on Linux, through the new `pinakin_core::paths::state_dir`. Elsewhere it is `pinakin` in the local data folder. `dirs::state_dir()` is Linux-only too. Without this, Windows and macOS would silently keep no audit log.
- `dirs` 6.0.0 was checked for each of these.
- `pinakin_core::private` creates these folders with mode 0700 and files with 0600 on Unix. Windows gets no extra permissions: these folders are in the user's profile, which other users can't open.

**Approval fails closed.** The prompt is a Linux notification. Elsewhere asking fails with `approval_unavailable`, so an agent never gets in unasked. *Windows has a prompt since D127.*

**Starting and stopping the daemon.** systemd is tried only on Linux. On Windows the detached daemon gets its own process group (`CREATE_NEW_PROCESS_GROUP`), so Ctrl+C in the caller's console doesn't reach it, and no console window (`CREATE_NO_WINDOW`). The values come from windows-sys 0.61.2. It stops on Ctrl+C, Ctrl+Break, the console closing or Windows shutting down.

**Tests and CI.**
- The integration tests with the mock portal need `dbus-daemon`, so they are Linux-only (`#![cfg(target_os = "linux")]`).
- A new test, `crates/daemon/tests/ipc.rs`, runs the daemon over its real socket or pipe on every system:
  - status, eight clients at once, displays and the capture list;
  - a second daemon refused, private mode, shutdown and a restart;
  - elsewhere, `unsupported_platform` for screenshots, recordings and selections. *On Windows for none of these since D130.*
- CI gains a job that runs clippy and the tests on `windows-2025` and `macos-26`. These labels come from GitHub's runner list, checked 2026-12-25. The release workflow calls CI, so releases wait for this job too.
- These jobs prove the build and the portable tests. They don't prove that anything works on a real Windows or Mac desktop.

**Not done here:**
- Capture, recording and the approval prompt on Windows and macOS. *On Windows, screenshots are done in D126, the prompt in D127 and recording in D130.*
- Packaging for Windows and macOS.
- The desktop app, which stays Linux-only while its UI is reworked.
- O25: checking who serves the pipe. *Done in D146.*

## Showcase video (asked for on 2026-12-25)

### D114. A showcase video in the README
The README opens with a 30-second tour of Pinakin. The user chose the length and the look, and asked for only the finished video in the repository, not its source.

**Two files, in `media/`:**
- `pinakin-showcase.gif` (800 px wide, 12 frames a second, 9.1 MB) plays in the README, silently. Clicking it downloads the MP4: GitHub's own page for the file says it is too big to show, so the link uses `?raw=true`.
- `pinakin-showcase.mp4` (1080p, H.264, 5.4 MB) is the full version, with sound.

**Why a GIF.** GitHub's Markdown renderer removes a `<video>` tag that points at a file in the repository (checked with its `/markdown` API on 2026-12-25). Repository images do show.

**What it shows.** Everything on screen is drawn, not recorded. The commands, their output, the approval prompt, the error code and the shape of the audit lines were checked against the code. Since 2026-12-29 it also shows what 0.2.0 added: the capture bar, the preview in the corner and drawing on a screenshot. Those are redrawn from the CSS, icons and wording in `app/ui`, larger than they are on a screen. The first version left the app's window out, because its UI was being reworked.

**How it was made.** With Remotion 4.0.551, which is free for individuals and companies of up to three people. Every sound was synthesised with SoX, so there is no third-party audio. The source is on the maintainer's machine only, so changing the video needs that copy.

**Releases don't carry it.** `.gitattributes` marks `media/` as `export-ignore`. Without that, `git archive` would add about 15 MB to every source tarball.

## A smaller window, one capture card and a viewer (asked for on 2026-12-25)

The user asked for six changes to the window: one card for screenshots and recordings, a Settings icon in place of the daemon card, a button that folds the sidebar, a small centred window, captures that open in the app, and a capture that starts at once instead of opening "a window again".

### D115. A 900×600 window with one capture card
**The card.** Screenshot or Record, then a list with Select area (the default), All displays and each display, then one button. The choice is remembered. While a recording runs, the button in Record is Stop. The key beside it is the one that does the same thing; no key captures a single display, so then there is none.

**The sidebar.** Settings moves to the bottom. The menu button folds the sidebar to its icons, and the choice is remembered. Until it is used, windows narrower than 720 px start folded.

**The daemon card is gone.** What it said when something needed attention (stopped, private mode, recording) is now a banner above every page, with its Start, Turn off or Stop button. It was on Home only. "Daemon running" isn't shown any more, and the version is at the bottom of Settings › General.

**The size.** 900×600, at least 560×420. An app can't place its own window on Wayland, and niri tiles windows by default, so the niri file that Settings › Shortcuts writes gains a window rule with `open-floating true`. niri opens floating windows in the middle of the screen at the size they ask for. People who saved that file before have to save it again. There is no rule for Hyprland or COSMIC, because nobody has tested one there.

### D116. The overlay is made ahead, and the window comes back
**What was wrong.** Rapid pictures of the screen while selecting (nested niri, a stand-in portal, three selections) showed a blank white window fading in first. The frozen picture replaced it 0.6 to 0.8 s after the key press. It looked like another window opening.

**Now** the overlay's window is made hidden, 2 s after the app starts, and is kept between selections. It loads the frozen frame while hidden and is shown only once the picture can be drawn. In the same test, the picture was fully on screen after about 0.35 to 0.4 s. The first selection after a start is different: its window is on screen about 0.1 s before the page has drawn. That flashed white, so the window's background is now black. Making it transparent didn't help, because niri paints black behind a full-screen window.

**The cost** is a second web process: about 97 MB in the same test.

**The picture of the screen** is dropped from the page when the selection ends, as well as by the daemon (D98). If the overlay can't load within 10 s, its window is thrown away, the frame is discarded and the user is told.

**The window comes back,** as before (D91, D98). The first version of this change left it in the tray after a capture that worked. The user tried it on 2026-12-26 and reported that "the app get closed", so that was undone.

**After an area recording it comes back too,** which is new. It stays in the tray while recording, so that it isn't in the video, and used to stay there afterwards. Now it returns when the recording ends, however it was stopped, if it was open at the start.

**A notification is clickable.** When the window wasn't open, as with a keybind, a notification says what was saved. Clicking it opens the capture in the viewer, for up to 5 minutes.

**What stays.** The 250 ms wait after hiding the window (D91) is still needed, and the overlay is still an ordinary full-screen window that compositors may animate (O22). The `gtk-layer-shell` crate would avoid that, but it is unmaintained and needs GTK bindings older than Tauri's.

### D117. Captures open in the window
A click on a capture shows it over the whole window, with copy, show in folder, open in another app and delete. The arrow keys step through the others. `xdg-open` is still there as "Open in another app".

**Screenshots** load through the asset protocol. `view_capture` checks the path first (D67) and allows that one file.

**Recordings** play from a `file:` URL. On Linux, WebKit can't play anything from Tauri's asset protocol without a GStreamer plugin. Tauri 2.13 ships one, but loads it only in packages made by its own bundler, and ours aren't (D93). Loading the recording into memory first didn't play in a test, and would limit the length. WebKit gives files only to pages of a "local" scheme, so the app registers `tauri:` as one.

**What that allows.** The content security policy still limits the page: `media-src file:` lets it play files, but not read them or show them as images. The page is Pinakin's own code and loads nothing from the network.

### D118. WebKit draws on a timer, not on the display's vblank
On a 144 Hz display, scrolling Agent activity or the Gallery could freeze the window's picture. Clicks still reached the page and changed it, but nothing new was drawn, except while scrolling or after a resize. The page was waiting for the compositor, and the compositor had nothing scheduled. This is in WebKitGTK (seen with 2.54.3), not in Pinakin's page.

Measured in the real app on niri with scripted scrolling: it froze on the first scroll in 5 of 5 runs at 144 Hz, and in none at 72 or 48 frames a second. `WEBKIT_DISABLE_ASYNC_SCROLLING`, `WEBKIT_SKIA_CPU_PAINTING_THREADS=0` and `WEBKIT_SKIA_ENABLE_CPU_RENDERING` didn't help. With `WEBKIT_FORCE_VBLANK_TIMER=1` it survived 44 rounds of scrolling and page changes.

So the app sets `WEBKIT_FORCE_VBLANK_TIMER=1` before GTK starts, unless the variable is set already. `WEBKIT_DISPLAY_REFRESH_THROTTLE_FPS` would need a factor of each display's own rate. The cost: the window draws at 60 frames a second at most. To check whether a newer WebKitGTK still needs this, run `WEBKIT_FORCE_VBLANK_TIMER=0 pinakin-app` on a fast display and scroll Agent activity.

## Closer to the Snipping Tool (asked for on 2026-12-27)

### D119. The overlay's bar switches modes
The bar over the frozen screen (D98) has Screenshot and Record, Area and Full screen, and Close, as in the Snipping Tool. The mode an overlay was opened with is only where the bar starts: the page sends the mode with the finished selection, and `select_done` uses that. Full screen captures at once, as in Windows. "Whole screen" became "Full screen". Space presses a button; Enter always takes the full screen, except on Close.

### D120. A preview after each capture
**What it is.** A window of 304×252 in the bottom right corner with the capture's thumbnail, for 6 s, or for as long as the pointer is on it. A click opens the capture. Copy and Delete are on it; Delete asks once more, because it can't be undone. `[output] preview` turns it off, as does Settings › General. Off means the old toast or notification.

**Placing it.** Wayland apps can't place their own windows. A layer-shell surface would work on niri, Hyprland and COSMIC, but needs `gtk-layer-shell`, a new dependency for every package. So it's an ordinary window, and niri's rules put it in the corner without giving it the keyboard. The rule is in `config/niri.kdl` and in the file Settings writes. A niri without the rule would tile the preview among the user's windows, so the app looks for the rule first (`niri_places_preview`). Without it, and on every other compositor, the capture is announced in a notification that carries the thumbnail (`image-path`), or in a toast with it when the window is open. Settings says when the niri file is an old one.

**Keybinds.** `pinakin shot` and `pinakin toggle` have no window, so the app reads what the `cli` client adds to the audit log, once a second (`recent.rs`). Agents' captures are left out: there can be many a minute.

**Limits.** The app takes the preview away before its own captures. `pinakin shot` doesn't know about it, so a second keybind screenshot within 6 s has the first one's preview in it. The window is made for each preview and destroyed after it, rather than kept like the overlay (D116), to save a web process.

### D121. Drawing on screenshots
The viewer (D117) has a pen, a highlighter, an eraser and a crop. The eraser removes whole strokes, as in the Snipping Tool. The build plan left annotation out of v1; the user asked for it on 2026-12-27. Editing recordings stays out.

**The page never reads the screenshot's pixels.** The image comes from the asset protocol, another origin, so a canvas with it in couldn't be exported. The strokes are drawn on a transparent canvas over the image instead. On save, the page sends that canvas as a PNG, with the crop, and Rust puts it over the original file (`screenshot::draw_on`). Pixels nobody drew on stay exactly as captured, in PNG.

**Saving makes a new file** beside the original, in its format, and never changes the original. The app writes it, not the daemon: it isn't a capture of the screen, so private mode and the audit log don't apply, and the gallery shows no source for it. Copy works without saving.

### D122. The window opens small
Pinakin opens as a bar of 500×172 with New, the mode, area or full screen, and a delay. Home, Gallery, Agent activity and Settings are in the full window, one click away; the viewer grows the window and shrinks it again. Closing to the tray resets it to small, unless a drawing is open. Showing and hiding it with `--toggle` doesn't.

**Resizing means reopening.** On niri, resizing a floating GTK 3 window does nothing, because niri's configure events name its size. So `desktop::reopen` hides the window, resizes it and shows it, and it blinks when it changes size. niri then puts it in the middle again. Three things to know before changing this:

- With `prefer-no-csd`, niri calls the window tiled, and GTK then keeps the old size even through a hide. The mark is cleared while the window is hidden.
- Unrealizing the window also forgets the size, and works in a small GTK program, but WebKit's picture stays black afterwards on a real GPU.
- Sizes are measured only while the window is on screen (`desktop::Sizes`). GTK's answers for a hidden window mix the old size with the new one. Tauri's size includes the title bar and shadow, so restoring it made the window grow each time.

**The delay** counts down in the page, before anything is hidden or frozen, so a menu opened meanwhile is in the picture.

**Checked for D119–D122** (niri 26.04, one monitor at scale 1). In a nested niri with real clicks: the bar, the preview and all its buttons, every drawing tool, the delay, and the window's sizes with and without title bars, also after starting hidden. In the installed app on a 144 Hz screen: the window's sizes, switching to Record in the bar, and drawing and saving. The corner preview hasn't been seen on that screen. Hyprland, COSMIC, GNOME, several monitors and fractional scales are unchecked.

## Versions (2026-12-27)

### D123. How a version number is chosen
PATCH for fixes only, MINOR for features and for anything users have to change after upgrading, and MAJOR, from 1.0.0 on, for changes that break config files, commands or MCP tools. Before 1.0.0 such a change raises MINOR. There are no beta versions: an rpm version can't contain `-`, `check-version.sh` doesn't read such names, and a dry run already gives testers every package. Each release's notes have the same parts: What's new, Fixes, Upgrading and For developers. The rules are in [releasing.md](releasing.md#choosing-the-version).

## The website (2026-12-30)

### D124. A website with the downloads and three pages of docs, in Next.js
The user asked for a website where people can download Pinakin and share it, with detailed docs, and then for it in Next.js rather than Python, with only a few pages. It's a Next.js site in `website/`, exported as static files and published on GitHub Pages by the Website workflow, on each push to `main` that changes the docs or the site. Pinakin has no server, so neither does the site. Its npm packages are the site's own: building the app still needs only Cargo (D61).

**Pages.** The home page, and three docs pages made at build time from the Markdown in `docs/`: Install (`install.md`), Use Pinakin (`usage.md`, then `compositors.md`) and AI agents (`mcp.md`, then `privacy.md`). So the docs are still written in one place, and read the same on GitHub. The files for contributors and maintainers (CONTRIBUTING, releasing, the release checklist, the apt repository and this one) get no page: links to them go to GitHub, as do links to files outside `docs/`. Every page has the sidebar, search (Ctrl+K, over an index made at build time), "On this page", "Edit on GitHub", and Previous and Next.

**The look** is the app's: a dark sidebar with a brand block in the accent colour, a white reading column, a dark theme that follows the system, and the showcase video's fonts (Space Grotesk, Inter, JetBrains Mono, cut down to Latin, served with the site under the OFL). The home page shows the showcase GIF, not the video: it plays by itself, like the README's. Readers who ask for reduced motion get a still and a play button. Four stills cut from the video are kept in `website/public/img/`, so they show the current app even before a new video reaches `main`.

**Downloads.** The home page has a distro picker with each package's command and link. The version comes from `Cargo.toml` at build time, so a release changes nothing here; its links work once the release is published, as the README's do. The address follows the choice (`#arch`), so a link can open the page on one distro.

**Sharing** is plain links to each site's share page, Copy link and, where the browser has one, the system's share sheet. The site loads nothing from other sites and has no analytics or cookies: Pinakin promises no telemetry, and its site shouldn't track either. The workflow turns off Next.js's own telemetry for the build.

**Checks.** The build stops at a link between the docs to a page or heading that doesn't exist, so such a link fails the pull request. The site is left out of the source tarballs, like `media/`.
## The Library (asked for on 2026-12-29)

### D132. A Library and basic image editing are in v1; `[library] folders` says where it looks
**Scope.** The build plan left editing in the app out of v1. Now in: a Library of the photos and videos already on the computer, next to the Gallery of captures, and basic image editing (drawing on screenshots is already there, D121). Editing recordings stays out.

**The setting** comes first, and only the setting (#146): no page, scanning or thumbnails yet. `[library] folders` follows the other folder settings: `~` is expanded and anything else must be absolute. One bad entry makes the config invalid.

**Defaults.** The system's Pictures, Videos and Downloads folders, as `dirs` reports them, so their names are right in any language. Ones that don't exist are left out, and no English name or home folder stands in for them. One that points at the home folder is left out too, or the Library would hold every file.

**Your list is taken as written.** A folder that doesn't exist yet is kept, as for the output folders, and `folders = []` stays empty and turns the Library off. It is never refilled with the defaults.

### D138. What a Library file is, and what `extract_frames` reads
**A Library file** (`library::library_file`, #148) is a `.png`, `.jpg`, `.jpeg` or `.mp4` file, in any case, that lies inside a chosen folder or its subfolders once links are resolved. These are the formats Pinakin itself writes and reads; others can be added when the Library can show them. The type comes from the name, so the check never opens the file. It is separate from the gallery's check (D67).

**`extract_frames`** took any file anywhere under the video folder, so an agent could read a video that wasn't a capture, such as one of the user's own in a folder that is also in the Library. It now takes only what `list_captures` lists as a recording: a `pinakin-*.mp4` directly in the video folder, after links are resolved. A recording the user renames is refused.

### D139. How the Library is scanned
**A crate of its own.** `crates/library` uses the standard library only, so it builds and tests without Tauri or WebKit. It takes the list of folders, not the config. It owns the one list of file types (`kind_of`), which `library_file` (D138) uses too.

**The walk** reads names and metadata, and opens no file. Below a chosen folder it leaves out hidden folders, `node_modules`, `target` and every symbolic link. Links to folders could lead outside or in circles; a link to a file is either refused by `library_file` or a second name for a file elsewhere. A chosen folder itself may be a link, or have a skipped name.

**Overlapping folders.** Chosen folders are resolved first, and each folder is read once however it is reached, so no file is listed twice. Two hard links are two files.

**Pages** are slices of one sorted result, so turning a page doesn't walk the disk again. By date is newest first; by folder is the folder, then newest first. The path breaks ties.

**Problems** (a folder that can't be read, or isn't there) are collected with their paths, and the scan goes on.

## The daemon's pipe on Windows (2026-12-27)

### D146. A Windows client checks who serves the pipe (closes O25)
Pipe names are global on Windows, so another user on the PC can create the daemon's pipe before the daemon does. Right after a client opens the pipe, and before it sends anything, it now checks that the process serving it runs as the same user. The check is in the Windows `connect` in `crates/daemon/src/transport.rs`, the only place that opens the pipe, so every client goes through it.

**How it works.** `GetNamedPipeServerProcessId` names the process that created the pipe. The client opens that process (`PROCESS_QUERY_LIMITED_INFORMATION`) and its token (`TOKEN_QUERY`), and reads the user from it (`GetTokenInformation` with `TokenUser`). It does the same for itself, and compares the two with `EqualSid`. The calls come from `windows-sys` 0.61.2, which tokio already brings in.

**When it fails.** If the users differ, or any step fails, the client sends nothing and returns the new error code `daemon_untrusted`. The message names the process. This doesn't count as "not running", so no client starts a daemon because of it. Without administrator rights, Windows doesn't let you open another user's process, so the step that fails is usually `OpenProcess`. A pipe that can't be opened at all ("access denied") gets the same code. That happens with another user's pipe that has default permissions, and with a daemon started as administrator when the client wasn't.

The CLI and the MCP server show the code as it is. The app is Linux-only for now: its requests pass the code on, but its status shows every daemon it can't talk to as stopped. A Windows app should tell these two apart.

**A reused pid doesn't fool it.** The pid is that of the pipe's creator, even when the creator has handed its end to another process and exited. On Windows 11 the pipe holds on to the creator until that end is closed: the exited process can still be opened and its user read, so its pid isn't free for another process (tried by hand; Microsoft doesn't document it). If that end closes between two steps, nobody is left to read a request.

**What it doesn't cover.** Any program running as you passes, as on Linux ([privacy.md](privacy.md)). The other process also sees that you connected, but it can't act as you: tokio opens the pipe with `SECURITY_IDENTIFICATION`.

**No security descriptor for the daemon's own pipe.** #94 suggested limiting that pipe to the current user. It wouldn't help with O25, where someone else creates the pipe. On our own pipe, the default permissions already give other users read access only (read back on Windows 11), so they can't send a request or add an instance of their own. All it would stop is an idle connection, for a hand-built descriptor and three more `unsafe` calls.

**Checked** on Windows 11 (build 26300), without administrator rights. In the tests, `\\.\pipe\ntsvcs` is refused; the Service Control Manager serves it as LocalSystem. By hand, a process that nobody may open served the daemon's pipe name: `status`, `shot`, `toggle`, `private on` and an MCP tool call all gave `daemon_untrusted`, sent it 0 bytes and started no daemon. Not checked: a real second account, and a daemon started as administrator.

## Monitors on Windows (2026-12-28)

### D125. How Windows monitors are named and measured
On Windows, `displays::query` is in `crates/core/src/windows/displays.rs`. `EnumDisplayMonitors` lists the monitors, `GetMonitorInfoW` gives each one's name and place, and `GetDpiForMonitor` its dpi. macOS keeps the stub (D113).

**The crate** is `windows-sys` 0.61.2. tokio already brings it in, so there is nothing new to download. #93 suggested `windows`, but these are a few plain C calls that don't need its wrappers.

**Names.** `DISPLAY1`, from Windows' `\\.\DISPLAY1`. No two monitors share a name, but Microsoft doesn't promise that a monitor keeps its number, for example after it was unplugged or the driver restarted. So a name is good for the next request, not for a config file. The model name wouldn't be better: two monitors of the same model have the same one.

**Logical coordinates.** Windows lays out the desktop in physical pixels, and each monitor has its own scale: its dpi divided by 96. Position and size are the physical ones divided by that scale, each rounded. So 2560×1600 at 125 percent is 2048×1280 with scale 1.25.
- With one scale everywhere, two monitors side by side still touch. If their tops are level, a crop of one is exact when both have the same size, and at most one pixel off otherwise. A unit test goes through every pair of five common sizes at 100 to 225 percent. If the tops are not level, a crop can be one pixel off for equal sizes too, and two pixels at 225 percent for different ones (calculated). With three in a row, neighbours can overlap or leave a gap of one logical pixel, and a crop can be up to 3 pixels off (calculated for the same sizes).
- Rounding the edges instead would keep three monitors together. But the second of two 2560×1440 monitors at 150 percent would then be cropped to 2559 pixels, and two equal monitors are more common.
- With different scales, a second monitor sits at its physical position divided by its *own* scale, not by the primary's. So on paper the two can leave a gap or overlap. A 1920×1080 monitor at 100 percent to the right of a 2560×1600 one at 125 percent is listed at 2560,0, although the first one ends at 2048. A 2560×1440 one at 150 percent to the right of a 1920×1080 one at 100 percent is listed at 1280,0, inside the first one. Position times own scale gives the real place back. Screenshots of a display or a region are refused there anyway (O3).

**The thread's DPI setting.** `pinakin.exe` doesn't tell Windows that it handles scaling, so Windows gives it scaled numbers: 2048×1280 and 96 dpi for the monitor above, which would be listed with scale 1.0. During the calls the thread is therefore set to `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` (Windows 10 version 1703 or later), and then set back, because tokio uses it again. A manifest would do the same for the whole program, but not for the tests or anything else that uses this crate.

Microsoft's page on `GetDpiForMonitor` says that a per-monitor aware program gets the real value, but also that a per-monitor aware thread should ask `GetDpiForWindow` instead. There is no window here. With the thread set as above it gave the right 120 dpi.

**Order.** The primary monitor is first. It is always at 0,0. The others follow by x, then y.

**When something fails.** If a monitor is gone before Windows is asked about it, the whole list fails with `no_display`. Leaving it out would make the desktop look smaller than it is, and a crop could show another monitor. If only the dpi is unknown, the size stays in pixels and the scale is 0, so scoped screenshots are refused, as on Linux. No monitors at all is `no_display` too.

**Checked** on Windows 11 26H2 (build 26300) with one 2560×1600 monitor at 125 percent: `list_displays` through `pinakin mcp` gave `DISPLAY1` at 0,0 with 2048×1280 and scale 1.25. Not checked: two monitors, different scales, plugging one in or out, and Remote Desktop.

## Screenshots on Windows (2026-12-28)

### D126. Windows screenshots use GDI
On Windows, `grab` reads the screen with GDI: one `BitBlt` into a bitmap in memory (`crates/core/src/windows/gdi.rs`). Cropping, formats and file names are the shared code. There were three ways to do it, tried on one PC (Windows 11 26H2, build 26300, one 2560×1600 monitor at 125 percent):

| | GDI | Desktop duplication | Windows.Graphics.Capture |
| --- | --- | --- | --- |
| Needs at least | Windows 2000 | Windows 8, a Direct3D device | Windows 10 version 1903, a Direct3D device |
| Several monitors | one call for all | one by one | one by one |
| Border around the screen | no | no | yes; from Windows 11 it can be left out, with the user's consent |
| Window with `WDA_MONITOR` | black | black | black |
| Window with `WDA_EXCLUDEFROMCAPTURE` | missing | missing | missing |
| One picture, median of 20 | 37 ms | 53 ms; 18 ms if the device is kept | 78 ms; 52 ms if the device is kept |

The first three rows are from Microsoft's docs, which mention a border only for the third way. The others were measured. A window that switched from `WDA_MONITOR` to `WDA_EXCLUDEFROMCAPTURE` while it was up stayed black in all three.

**Why GDI.** One call covers every monitor, so nothing has to be put together from parts. It draws no border, asks for nothing and needs no GPU. Duplication is faster with a device kept ready, but 19 ms don't matter for one picture. In all 20 runs Windows also marked its first frame as not updated (`LastPresentTime` 0), so it has to wait for the screen to change. And by default only four programs can use it at once. For recording it turned out differently (D130).

**HDR.** GDI gives 8 bits per colour. The other two can give more, but PNG and JPEG files here have 8 bits too. How an HDR screen looks in the picture is not checked.

**Physical pixels.** `pinakin.exe` doesn't tell Windows that it handles scaling, so it would get a picture of 2048×1280 here. The thread is set to `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` (Windows 10 version 1703 or later) while it captures, and set back after. The picture is the rectangle around all monitors. Parts of it that no monitor covers are black.

**Layered windows.** Microsoft's page on `BitBlt` says that they need `CAPTUREBLT`, so it is set. On this PC they were in the picture without it too. A menu and a half see-through window were checked as well: both were in the picture, the menu with exactly its colour and the window mixed with what is behind it.

**When the screen can't be read,** `BitBlt` fails with "Access is denied", and the error is `no_display`. That is so on the page for the PIN, which has a desktop of its own, and a test does the same with a thread on a desktop that isn't shown. The lock screen before that page has none: a screenshot works there, and shows the lock screen and nothing from behind it. *The last part was found out for D127.*

**The picture before it is saved** is a PNG in the temp folder, opened with `FILE_FLAG_DELETE_ON_CLOSE`. Windows deletes it when it is closed: after the shot, when saving fails, and when the daemon is killed (tried by killing it during a shot). The portal's file is kept when saving fails (D7), but nobody would look for this one.

**Agents** now get `approval_unavailable` for every tool that captures or shows captures. Before, `Desktop::connect` failed first, with `unsupported_platform`. With `agent_approval = "never"` they get in, as that setting says. *Since D127 Pinakin asks there too.*

**Selections.** `freeze` calls the same `grab`, so the daemon can freeze the screen on Windows as well, now that it can list the displays there (D125). A test does it with a fixed list. The app that shows the frozen frame is still Linux-only.

**Checked** on the PC above with small windows of known pixels. In the PNG every pixel was right, and in the JPEG flat areas were off by at most 1 of 255. `--display` and `--region` cut out exactly the right pixels. `pinakin shot` took 54 ms as PNG and 113 ms as JPEG (median of 10), and 30 shots left no handle open. Not checked: several monitors, HDR, Remote Desktop, a PC without a GPU, and that the mouse pointer is left out.

## Approval on Windows (2026-12-28)

### D127. Windows asks with a toast
On Windows, `ask` shows a notification with Allow and Deny (`crates/daemon/src/windows/toast.rs`). Windows calls it a toast. The answers mean what they mean on Linux (D56). There were three ways to ask:

| | Toast | Message box on top | Small window of our own |
| --- | --- | --- | --- |
| Can take the keyboard from what you type in | no | yes | no, with `WS_EX_NOACTIVATE` |
| Enter | nothing | Yes. With `MB_DEFBUTTON2`: No | nothing |
| "y" | nothing | Yes, with `MB_DEFBUTTON2` too | nothing |
| Nobody answers | is taken back | stays; `WTSSendMessageW` can close it | is closed |
| Needs | notifications to be on, a name in the registry | nothing | a thread for the window, and its own drawing, scaling and support for screen readers |

The keys in the second column were tried with `MessageBoxW` on a desktop that isn't on the screen. The rest is from Microsoft's docs.

**Why a toast.** The agent decides when Pinakin asks, so the prompt can come up in the middle of a word. A box that takes the keyboard would let an agent in by a stray key, and `ask-once` would remember it. `WTSSendMessageW` takes the same styles, so it has the same problem. With OK and Cancel, and Cancel as the default, neither Enter nor "o" was a yes. But those buttons don't say what they do, and the box still takes the keyboard. A window of our own could work like a toast, for a lot more code.

**What gets registered.** Windows knows the sender of a toast by an app ID, and shows the name that is registered for it. An installer would do that. A plain exe has none, so the daemon writes one key, for this user only and without administrator rights:

- Key: `HKEY_CURRENT_USER\Software\Classes\AppUserModelId\io.github.youngoat911.pinakin`. That is the ID the desktop app has in `tauri.conf.json`.
- Value: `DisplayName`, a `REG_SZ` with the text `Pinakin`. If there is one already, it stays, so an installer can set its own.
- When: right before a prompt, if the name isn't there. If no agent ever has to be asked, nothing is written.
- No `IconUri`: it takes the path of an image file, and a plain exe comes without one. So the toast has no icon of ours.
- No `CustomActivator`: with one, Windows starts a program for a click even when the sender is gone. An answer may only reach the daemon that asked.
- The key stays when `pinakin.exe` is deleted. [install.md](install.md#windows-preview) has the line that removes it, and Pinakin writes it again the next time it asks. Windows also keeps an entry of its own for an app that has shown notifications, under `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings`.

**Answers.**
- Only a press on Allow is a yes. Deny, a click on the text, closing the toast and clearing the notification centre give `consent_denied`. So does an Allow in the first half second. Nobody has read the prompt by then, and when two agents ask one after the other, it can be the second half of a double click on the first prompt.
- A toast that leaves the screen by itself waits in the notification centre, and can be answered there. `scenario="reminder"` asks Windows to keep it on the screen. Microsoft's page says that this is ignored unless a button starts something in the background, and ours don't, so `duration="long"` is set too.
- After a yes, Pinakin waits one second before it goes on. Windows slides the toast off the screen, which took up to 0.75 s, and without the wait the agent's first picture showed the prompt.
- After 60 s the toast is taken back, and the error is `approval_timeout`. A click that still comes reaches nobody.
- `approval_unavailable` is the answer when notifications are off (for the user, for Pinakin or by policy), when nobody can be asked (see below), and for every error.

**A locked PC.** Windows can show reminders on the lock screen, where somebody else might press Allow. So Pinakin doesn't ask while the PC is locked, and a yes counts only if it is unlocked at that moment. It also doesn't ask while another user is at the screen, or as a service. `WTSQuerySessionInformationW` tells all of that. `OpenInputDesktop` would not: it also works in a session that nobody sees.

**The texts.** The agent picks its name and part of what it asks for. In the prompt each is one line, of at most 32 and 80 characters: Microsoft's docs promise 4 lines of text below the title. Control characters, marks that turn text around and what XML doesn't allow become spaces, and a name with nothing left is `unknown-agent`. The Linux prompt has the same texts now. They go into the XML as text nodes, so a name can't add a button.

**Every toast has its own tag.** Windows replaces a toast by the next one with the same tag. With one tag for all, a prompt that is taken back late, or a second daemon, could have taken away somebody else's.

**No question without a use.** `record_start` and `extract_frames` don't work on Windows yet, so an agent gets `unsupported_platform` before the user is asked. A yes would have been for nothing, and it would have been remembered. *`record_start` works and asks since D130, and `extract_frames` since D131.*

**The crate** is `windows` 0.62.2, because toasts are WinRT, which `windows-sys` doesn't have. It was in `Cargo.lock` already.

**Checked** on Windows 11 26H2 (build 26300). The tests go through every event Windows can report, a late answer, a toast that comes up too late, and every character of Unicode, read back by Windows' own XML parser. One of them shows a real toast for a second, if notifications are on. With notifications off, an agent got `approval_unavailable` at once. Real toasts were answered with the mouse: Allow, Deny, the X and a click on the text did what is written above. One that nobody answered was gone after 60 s, and so was one whose daemon stopped. Enter and "y" went to the window in front and not to the toast. Not checked: a second user, Remote Desktop, a policy, Do not disturb and Windows 10. Also not checked is what Windows does with a toast whose daemon was killed. It is told that the toast is over after 70 s, a little later than the daemon's own 60 s, so that Windows never comes first.

The PC was also locked while a prompt was up. The lock screen showed a notification from Pinakin with only the word "Private" in it, and no buttons. How much it shows there is one of Windows' settings, so a yes from the lock screen still doesn't count. The agent got `approval_timeout` after 60 s, and the notification was gone. A second agent asked while the PC was locked and had to wait for the first prompt to end; then it got `approval_unavailable`, because the PC was still locked.

With Claude Code 2.1.334 as the agent, Deny gave it `consent_denied` and Allow gave it the picture. Its next request came through without a prompt.

## Recording on Windows (2026-12-29)

### D130. Windows records with Windows.Graphics.Capture and Media Foundation
On Windows, `Recorder` takes pictures of the monitor from Windows.Graphics.Capture and gives them to Media Foundation's sink writer, which encodes H.264 and writes the MP4 (`crates/core/src/windows/recorder.rs`). Both come with Windows, so there is nothing to install. The other candidate in #97, GStreamer, would have to be installed first. What Linux and Windows share is in `crates/core/src/video.rs`: the crop, the bitrate and the length of a fragment.

**Where the pictures come from.** There were three ways, tried on one PC: Windows 11 26H2 (build 26300), with one 2560×1600 monitor at 125 percent and 240 Hz on an Intel GPU, and an NVIDIA RTX 5060 without a monitor. Each ran for 10 s at 30 fps, while a small square on the screen kept changing.

| | Windows.Graphics.Capture | Desktop duplication | GDI |
| --- | --- | --- | --- |
| Needs at least | Windows 10 version 1903 | Windows 8 | Windows 2000 |
| One picture, median | 1.0 ms | 1.1 ms | 40 ms |
| CPU for the pictures, of one core | 3.4% | 4.5% | 42% |
| CPU with the Intel encoder | 11.9% | 10.5% | 54% |
| New pictures for 301 frames | 299 | 291 | 249 |
| When nothing changes | no new picture | no new picture | the same picture again |
| The last change before the screen goes still | in the picture, 40 of 40 times | in the picture, 40 of 40 times | not tried |
| The pointer | in the picture | in the picture here, but Windows can also hand it out apart from it, in three formats | missing |
| A monitor that is turned | not tried | the picture is sideways, and we would have to turn it | not tried |
| Border around the monitor | none on Windows 11, yellow on Windows 10 | none | none |
| From a desktop that isn't on the screen | works, and shows the user's desktop | "Access is denied" | "Access is denied" (D126) |
| With the NVIDIA GPU | works | no, only with the GPU that drives the monitor | uses no GPU |

The minimum versions, the formats of the pointer, the turned monitor, the border on Windows 10 and the GPU that duplication needs are from Microsoft's docs. The rest was measured.

**Why Windows.Graphics.Capture.** GDI is too slow: one picture takes longer than the 33 ms that a frame has. The other two cost about the same. But duplication would leave more to us: drawing the pointer when Windows hands it out apart, turning the picture of a turned monitor, and opening it again after every UAC prompt, lock and change of resolution. On this PC the pointer was always in the picture already, so the code that draws it couldn't have been tried. The price is Windows 10: there Windows draws a yellow border around the monitor while it is recorded, and nothing can switch it off. It isn't in the video. On Windows 11 Pinakin asks for none, and that works without a question to the user: 8651 of the 49,776 pixels at the edge of the screen were yellow without asking, and none after.

**Colours.** The sink writer turns the pictures into BT.709 with the limited range, on the GPU if it can, and the file says so. Left alone, it took BT.601 for a video of 640×360, and still wrote BT.709 into the file. So the type between the two steps is set by hand. A test compares red, green, blue, white and black in Y, Cb and Cr. Each is off by at most 3 of 255, with the GPU, with Windows' own encoder and without a GPU.

**Encoders.** The sink writer picks the encoder of the GPU that drives the monitor, so the pictures never leave it. If that one refuses, Windows' own encoder does it on the CPU. The settings are those of Linux (D33): 8000 kbit/s at 30 fps, and a key frame every 2 s. The bitrate may vary, though. At a constant one the Intel encoder used 3 MB for 4 s of a pattern that hardly changes, and at a variable one 21 KB. There are no B-frames: with them, Windows' own encoder started the video one frame late.

Both encoders refused 5120×2880 pixels. Windows' own one keeps to level 5.2 of H.264, which is 4096×2304 up to 56 fps, and refused anything above that. So the full size is tried first, and if nobody takes it, the video is scaled down to level 5.2: a 5120×2880 monitor gives 4096×2304. Windows' own encoder also refused frames of 32×32 pixels, so a region has to be at least 48×48 on Windows (D59).

The encoder of a GPU can need more than that. NVIDIA's took 146×50 pixels, but not 146×48 or 144×144. The sink writer then found "Microsoft AVC DX12 Encoder HMFT", which started and failed at the end, so there was no recording. Nobody can tell before the end, and other GPUs may have other limits. So a video with a side under 256 pixels always goes to Windows' own encoder. At that size it has little to do.

**Time.** Windows only reports changes. So at every step of the clock a frame is written, with the last picture if there is no new one. Frame `n` starts `n / fps` seconds after the first one. That is never added up, so nothing drifts. If a frame comes late, the ones it came too late for are left out, and the one before stays on longer. The sink writer has to be told how long that is. Otherwise a gap at the end of a fragment closes, and every frame after it is early. So each frame is written when the next one comes. The sink writer would also fill such a gap with frames of its own. That is switched off, because it gives an encoder that is too slow even more to do.

**A recording that is cut off** plays up to its last fragment of one second, as on Linux (D42). The daemon was killed 9.0 s after the start, and the file had 8.0 s. The PC was busy with a build then, and one second had 12 frames instead of 30. It still lasted a second. A test copies the file while it is written, and reads the copy with Windows' own reader. The reader plays it, but doesn't know its length.

**When it ends.**
- `toggle`, `private on` and a stopping daemon finish the file. That took 0.1 to 0.2 s.
- If the monitor is unplugged or gets another resolution, the recording ends by itself and the file is complete. The next `toggle` reports it (D31).
- While the PC is locked, the video shows the lock screen, and nothing from behind it. The page for the PIN and a UAC prompt have a desktop of their own. While one of them is open, the last picture from before stays in the video. Windows itself would go on: while an empty desktop was on the screen for a second, its pictures still showed what changed on the desktop behind it. A screenshot fails there (D126), so a recording doesn't look there either. A recording can't start then: the error is `no_display`.
- If the GPU is reset, the encoder is gone with it. The file is finished if that still works. If not, it is kept when it has at least the first two seconds, and the error says where it is.
- A `Recorder` that is dropped stops too, so the thread that captures never outlives its owner.
- Nothing waits forever: a start gets 30 s, the first picture 5 s, and the end of the file 10 s. On this PC a start took 1.1 s, nearly all of it for the Intel encoder, and 3 s the first time.

**Which monitor.** Windows has no dialog to choose one in. Without `--display` or `--region`, `toggle` records the main monitor, and `status` names it. One recording shows one monitor, as on Linux (D26), so there is no video of all monitors together.

**Windows without Media Foundation.** The N editions come without it, and so does Windows Server. If `pinakin.exe` imported its DLLs, it wouldn't start there at all, not even for a screenshot. So they are loaded when a recording starts. Without them the error is `encoder_unavailable`, and it names the Media Feature Pack. A test makes sure that `pinakin.exe` doesn't import them.

**Agents.** `record_start` asks now, like `screenshot` (D127). `extract_frames` still answers `unsupported_platform` (#98). *It works since D131.*

**The crate** is `windows` 0.62, which came in with D127. Nearly all of this is COM, and `windows-sys` has no COM interfaces.

**CI** installs Media Foundation on the Windows runner, because Windows Server comes without it. The tests that record skip themselves if it's missing.

**Checked** on the PC above. A window with a running clock, colours and text was recorded for 20 s and played in Windows' Media Player: everything was sharp, and while 10.98 s went by, the clock in the video went on by 10.96 s. Read back from the file, the clock was at most 13 ms off from the time of its frame in all 595 frames, and the colours at most 2 of 255. With the PC locked, a recording went on through the lock screen, the page for the PIN and back to the desktop, and showed what is written above. On that page, a new recording and a screenshot failed with `no_display`. A UAC prompt was not tried.

Of the other files only the numbers were read. 20 s of the whole monitor at 30 fps gave 601 frames and 20.03 s, with none left out, in 3.1 MB. The daemon used 7.6% of a core. 5 minutes gave 9002 frames and 300.07 s, 300.0 s by the clock, again with none left out, at 9.0% of a core, and the memory levelled off. `--region 100,100,401,301` at 60 fps gave 500×376 pixels. The Intel encoder ran in all of these. A trial program recorded the same monitor with the NVIDIA GPU: Windows picked "Microsoft AVC DX12 Encoder HMFT", and it took 9.6% of a core. Pinakin itself always takes the GPU that drives the monitor. Not checked: several monitors, a turned one, unplugging one or changing its resolution, HDR, a GPU reset, Remote Desktop, an N edition, an AMD GPU and Windows 10.

### D131. Windows reads frames with Media Foundation
On Windows, `frames::extract` decodes with the Source Reader of Media Foundation (`crates/core/src/windows/decode.rs`), the counterpart of what writes the recordings (D130). There is nothing to install and no new crate. It is loaded when it's needed, so `pinakin.exe` still starts on an N edition. There the error is `media_error`, and it names the Media Feature Pack. The scaling, the PNG and the errors are shared with Linux, in `frames.rs`.

**The frame that is shown at that time.** A seek goes to the last key frame before the time, which can be 2 s too early. So the frames from there on are decoded, until the next one would start too late. The times in a file are rounded, so a frame may start 0.5 ms after the time asked for and still be the one. Where a busy PC left out frames, the one before is still on (D130). The step that makes the colours would fill such a gap with frames of its own, and not with the same ones when the reading begins at another key frame, so that is switched off. At the very end it is the last frame, as on Linux. On a busy PC the encoder can leave out the last frames, and the video still says how long it was recorded. Windows then finds nothing at the end, so the search goes back from there until there is a frame.

**Colours.** The decoder gives Y, Cb and Cr, and something has to turn them into red, green and blue. There were three ways. The times are for the frame at 1.95 s of a 2560×1600 video, where 59 frames are decoded to get one:

| | Time | Code |
| --- | --- | --- |
| `MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING` | 1.1 s | one attribute |
| `MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING` | 0.37 s | one attribute |
| Our own, only for the frame that is needed | 0.24 s | about 70 lines |

The colours of the test pattern were the same in all three, up to 1 of 255. The second way is fast enough, and it leaves the matrices and ranges to Windows. It also cuts off the rows and columns that H.264 adds, because it works in blocks of 16: a video of 1080 rows has 1088 inside.

**A recording that was cut off** can be read up to its last fragment. Windows doesn't know how long it is (D130), so a time after the end is only noticed when no frame is left. The error is `invalid_timestamp` too, but it doesn't say how long the video is. A recording that is still running can be read as well.

**The length in `record_stop`** is that of the video now. It was the time by the clock before, which could be a millisecond more, and then a frame for exactly that time was refused.

**Agents** are asked for `extract_frames` as on Linux (D127). The text of `record_start` says what is different on Windows: a region has at least 48×48 pixels, and without a display or region the main monitor is recorded.

**Checked** on the PC of D130. A window with a running clock was recorded for 6.5 s, and six frames were asked for over MCP. Compared with the times asked for, their clocks were the same up to 17 ms, which is half a frame, and the colours were off by at most 1 of 255. In a 1280×720 video by x264, five times out of 12 s gave the frame that ffmpeg gives, on average 1.3 of 255 apart. With x264's B-frames it was the one two frames before: the times in such a file start late, an edit list in it makes up for that, and Windows doesn't read the list. Recordings made on Windows have no B-frames (D130). Of a 2560×1600 video, one frame took 0.4 to 0.7 s over MCP and 20 frames took 6 to 7 s, scaled to 1920 px. Not checked: a recording made on Linux, an N edition and Windows 10.

## Open issues

- **O1. Hyprland is unchecked (R11).** `pinakin shot` has been checked on niri only. The user will check Hyprland after setting up dual boot, around 2026-12-18 to 2026-12-19. Each milestone also needs COSMIC.
- **O2. A daemon started without systemd discards its logs.** *Mostly closed by D90.* When the unit is installed and systemd has the session's `WAYLAND_DISPLAY`, the daemon logs to the journal (`journalctl --user -u pinakin`). The detached fallback still closes stderr (D15): on Hyprland without the `dbus-update-activation-environment` line, and on a source install without the unit. Run `pinakin daemon --verbose` by hand to debug there.
- **O3. Mixed-scale monitors are untested.** Scoped screenshots are refused when display scales differ or are unknown. This needs a real two-monitor check with different scales before a safe mapping can be supported.
- **O4. The monitor layout is read per request, not cached.** The Wayland query runs for each display or region capture. That's cheap and always current. Revisit only if it shows up in profiles.
- **O5. M3 is not yet checked on a real screen.** On niri, `pinakin toggle` reached the portal's picker dialog (CreateSession and SelectSources succeeded), but nobody was there to choose a monitor, so it timed out. The exit criterion (a 60 s recording plays at the correct speed) must be run by hand on niri, Hyprland and COSMIC. See "Manual M3 check" below.
- **O6.** *Closed by D40.*
- **O7. CPU use is measured on niri only (section 6).** With D81, 8 s samples of 1080p30 with `vah264enc` on Intel gave 11% of a core with a mostly still screen, and 24% while the screen changed a lot. That's above the 15% target, so the 60 s measurement below is still to do. It needs a check on Hyprland, COSMIC and NVIDIA. Method: record 60 s of 1080p30 with a changing screen, and run `pidstat -u -p $(cat $XDG_RUNTIME_DIR/pinakin/daemon.lock) 1 60` alongside it. Report the average `%CPU` (100% = one core) and the encoder used (logged at `info`). The target is under 15% with hardware encoding.
- **O8.** *Closed by D41.*
- **O9.** *Closed by D42.*
- **O10. M4 is not yet checked with a live agent.** The user waived this for now (2026-12-21) to go on to M5 and M6. The automated tests cover every tool. The exit criterion still has to be run by hand: the agent captures a screenshot, sees the image, and makes a UI change that shows in the next capture. Run it with Claude Code first, then Codex, which is not installed on the build machine. See "Manual M4 check" below.
- **O11. M5's approval prompt is not yet checked on a real notification server.** The tests use a mock. The build machine runs noctalia, which reports action buttons. See "Manual M5 check" below.
- **O12.** *Closed by D91.* Checked by unit tests of the order (hide, wait, capture, show, also on errors). Not yet checked on a real screen: see S7 in the release checklist.
- **O13. M6 is checked on niri only.** Since D79–D85, recording, the dropdowns, shortcut detection and the Settings pages were checked again in the installed release build on Fedora 44 with niri 26.04. Hyprland and COSMIC still need the "Manual M6 check" below. The recording state of the tray was checked by a unit test, not on screen, to avoid recording the build machine's screen.
- **O15. The packages are not signed, and there is no repository.** *Partly addressed:* releases have `SHA256SUMS` and build attestations (D105), and the AUR and COPR are prepared (D108, D109). The packages themselves are still unsigned, and the apt repository is only a proposal (D110).
- **O16.** *Closed by D103.*
- **O17.** *Closed by D104.*
- **O18. COSMIC is unverified for autostart and the systemd environment.** Whether cosmic-session runs XDG autostart entries, and whether it imports `WAYLAND_DISPLAY` into systemd's user environment, is not checked. Without it, the daemon falls back to the detached start (D90) and the tray switch does nothing until the user adds the app to COSMIC's startup applications.
- **O19. Leap 16.0's niri is 0.1.9, and it has no Hyprland or COSMIC.** The package installs and runs there, but nothing about those compositors on Leap is tested.
- **O20. Hyprland is not in Fedora's repositories.** Users get it from a COPR; Pinakin's packages don't depend on any compositor, so this only affects the release checklist.
- **O21. Drag-to-select (D98) is barely checked on screen.** Only niri ran it, on one monitor at scale 1: the first version with a drag and a recording, the daemon-owned one with Esc and a drag (D98). Two monitors, fractional scales, the refusal on mixed scales (O3), Hyprland and COSMIC are unchecked, as are Enter, the right click, the buttons, the size messages and record mode in the daemon-owned version. See S14 to S16 in the release checklist.
- **O22. The overlay is a normal full-screen window, not a layer-shell surface.** *Partly addressed by D116: it no longer opens blank.* A compositor may animate it, or show it on the wrong monitor, if the focused output isn't the one the pointer is on. It's always on top only as far as the compositor honours that for a fullscreen toplevel.
- **O14. The Figma mock has one stale screen.** In "Home · light", the capture tiles still use dark colors. The app is right; only the mock needs fixing once the Figma plan allows edits.
- **O23.** *Closed by D107.*
- **O24. The release workflow hasn't run on a tag.** Dry runs cover everything up to the release files (D100), but the `attest` and `release` jobs run only on a tag, so they first run on the first real one. Check the draft before publishing it (`docs/releasing.md`).
- **O25.** *Closed by D146.* Before a Windows client sends anything, it checks that the pipe's server runs as the same user: `GetNamedPipeServerProcessId`, then that process's token.
- **O26. Windows and macOS are barely tested on real machines (D113).** CI builds them and runs the portable tests. Screenshots on Windows were checked on one PC with one monitor (D126). Two things are open on Windows. Does a daemon started by an MCP host inside a job object stop when the host closes the job? And a daemon started by the CLI keeps the CLI's output open, so a script that reads the output of the first command waits until the daemon stops.

## Manual M3 check

Run this on each compositor:

1. `pinakin toggle`, then choose a monitor in the dialog. It prints `recording started: <path>`.
2. Play a video or move windows for 60 s, timed with a stopwatch.
3. `pinakin toggle`. It prints `recording saved: <path> (60.x s, ...)`.
4. `ffprobe -v error -count_frames -show_entries stream=codec_name,width,height,nb_read_frames:format=duration -of default=nw=1 <path>`: the duration should be 60 ± 0.5 s and the frames about 1800 at 30 fps.
5. Play the file and check that motion runs at real speed.
6. Run `pinakin toggle` again. No dialog should appear (restore token), and the second recording should start straight away.

## Manual M4 check

Screenshots taken here go to the agent's model provider. Since M5, agents must pass a `display` or `region` (D55), and the first capture by each agent shows an approval prompt (D56).

1. Install the binary with `cargo install --path crates/cli`, which puts `pinakin` in `~/.cargo/bin`.
2. Claude Code: `claude mcp add --scope user pinakin -- pinakin mcp`, then check that `claude mcp list` shows it connected.
3. Open a small UI you can edit, such as an HTML page in a browser, and start `claude` in its folder. Ask: "Use list_displays, take a screenshot of the region with the page, describe the button, change its colour to red, then take another screenshot to confirm."
4. The check passes if the description matches the screen and the second screenshot shows the change. Also try `latest_screenshots`, and a short `record_start` / `record_stop` followed by `extract_frames`.
5. Codex: add the server to `~/.codex/config.toml` and repeat step 3:
   ```toml
   [mcp_servers.pinakin]
   command = "pinakin"
   args = ["mcp"]
   ```
6. Note any result the agent reports as too large, with the tool and arguments. D45's limits may need tuning.

## Manual M5 check

1. `pinakin private on`, then `pinakin shot`. It fails with `[private_mode]`. `pinakin status` shows `private mode: on`. Run `pinakin private off` afterwards.
2. Start a recording with `pinakin toggle`, then run `pinakin private`. The recording is saved, and private mode comes on.
3. After the M4 setup, ask Claude Code for a screenshot of one display. A notification asks "Allow claude-code to see your screen?". Click Allow. A second screenshot doesn't ask again.
4. Remove the agent from `~/.local/state/pinakin/approvals.json`, ask again, and click Deny. The agent reports `consent_denied`.
5. Ask the agent for a screenshot without naming a display. It gets `scope_denied` and should retry with a display.
6. `tail -n 5 ~/.local/state/pinakin/audit.jsonl` shows each call with the agent's name, and no image data.

## Manual M6 check

Build with `cargo build -p pinakin-app -p pinakin-cli`, then run `target/debug/pinakin-app`.

1. The window opens in the desktop's theme. Switch the system between dark and light: the window follows.
2. The tray shows a grey icon. Its menu says "Pinakin daemon is not running". Click "Start daemon" in the window: the menu changes to "Ready to capture".
3. Run `pinakin private on`: within 2 s the tray icon turns violet, the menu's Private mode item is checked, and Home shows the violet banner. Run `pinakin private off`.
4. Start a recording from the tray: the icon turns red, and Home shows the timer and a Stop button. Stop it from the window: a toast offers Open.
5. Run `pinakin shot` in a terminal: the new screenshot appears in Recent captures and the Gallery within 2 s, without a restart, marked "YOU".
6. In the Gallery, right-click a screenshot: Copy image, then paste it into an image editor. Delete it and confirm: it disappears from the folder.
7. Change every setting on the General and Privacy tabs, close the app, and reopen it: every value is kept, and `config.toml` keeps its comments.
8. In Connect agents, connect and remove Claude Code. Check with `claude mcp list` each time.
9. Bind `pinakin-app --toggle` with the Shortcuts tab's snippet: the key shows and hides the window.
10. Close the window: it hides to the tray. Quit from the tray during a recording: the recording keeps going (`pinakin status`).


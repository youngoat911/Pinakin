# Troubleshooting

Find the error code you saw, then try the fix in that row. Every code Pinakin can return is listed here, from `Error::code()` in `crates/core/src/error.rs` and from the daemon, CLI and MCP crates. The message next to the code usually names the exact cause.

## Session and portal errors

| Code | What it means | What to do |
| --- | --- | --- |
| `no_session_bus` | Pinakin could not reach the D-Bus session bus, so it cannot talk to the desktop portal. | Run Pinakin inside your graphical session, not over plain SSH or from a root shell. Check that `DBUS_SESSION_BUS_ADDRESS` is set in that session. |
| `portal_unavailable` | No screen-cast or screenshot portal answered. | Install a portal backend for your compositor and restart the session. [compositors.md](compositors.md) says which backend each compositor needs. |
| `portal_cancelled` | You closed or cancelled the portal dialog. | Start the capture again and pick a display or window in the dialog. |
| `portal_denied` | The portal refused the request. | Allow screen sharing when the dialog asks. On GNOME, check that screen sharing is not blocked in Settings, and see [compositors.md](compositors.md). |
| `portal_timeout` | The portal did not answer in time. | Try again. If it keeps happening, restart the portal service (`systemctl --user restart xdg-desktop-portal`) and your session. |
| `portal_protocol` | The portal replied in a way Pinakin did not expect. | Update Pinakin and your portal backend to current versions, then try again. |
| `unsupported_uri` | The portal returned a stream address Pinakin cannot open. | Update your portal backend and compositor. If it persists, open an issue with your compositor and portal versions. |
| `unsupported_platform` | Pinakin is running somewhere it does not support, for example a non-Linux system or a session without a Wayland compositor. | Run Pinakin in a Linux Wayland session. See [compositors.md](compositors.md) for what works where. |
| `no_display` | No display matched, or none could be found. | Check the display name with `list_displays` (agents) or your compositor's output list, and make sure the monitor is connected and enabled. |

## Capture, recording and file errors

| Code | What it means | What to do |
| --- | --- | --- |
| `invalid_region` | The region is empty, negative, or outside the display. | Use `--region X,Y,W,H` in compositor coordinates, fully inside one display, with a positive width and height. |
| `selection_gone` | The area you selected no longer exists, for example the display was unplugged or the layout changed. | Select the area again. |
| `config_invalid` | `~/.config/pinakin/config.toml` has a value Pinakin cannot use. | Fix the setting named in the message. [usage.md](usage.md) shows the valid settings and values. |
| `image_error` | Encoding or decoding an image failed. | Try again. If a saved screenshot triggers it, the file may be corrupt, so take a fresh one. |
| `no_output_dir` | Pinakin could not determine an output folder, because no picture or home directory was found | Set a home directory, or pass `--dir` with the folder to save into |
| `encoder_unavailable` | No H.264 encoder was found for recording. | Install the GStreamer plugins your distribution packages for H.264 encoding (such as `gst-plugins-ugly` or `gstreamer1.0-plugins-ugly`), then try again. |
| `recording_failed` | The recording pipeline failed while recording. | Try again at a lower `--fps`. If it keeps failing, check the encoder as for `encoder_unavailable`. |
| `media_error` | Reading a recording back failed, for example when extracting frames. | Check that the file is a complete Pinakin recording and has not been truncated or moved. |
| `invalid_timestamp` | A frame time is outside the recording, or not a valid number of seconds. | Use timestamps between 0 and the recording's duration. |
| `io` | Reading or writing a file failed. | Check that the output folder exists, is writable, and the disk is not full. The message names the file. |
| `not_found` | The capture, recording or file you asked for does not exist. | Check the id or path. It may have been moved or deleted. `list_captures` shows what is there. |
| `path_not_allowed` | The path is outside the folders Pinakin may read, for example `extract_frames` on a file that is not in the video folder. | Use a recording from `~/Videos/Pinakin/` (or your configured `video_dir`). |

## Daemon errors

| Code | What it means | What to do |
| --- | --- | --- |
| `daemon_unavailable` | The client could not reach the daemon at all. | Start it with `pinakin daemon`, or check the banner in the app. Agents start it on their first tool call. |
| `daemon_start` | The daemon could not start, because it could not read its options or bind its socket | Run `pinakin daemon --verbose` to see why, and check the config and socket path in the message |
| `daemon_protocol` | The daemon replied in a way the client did not expect, usually a version mismatch. | Restart the daemon so client and daemon come from the same install, and update Pinakin if you have two versions installed. |
| `invalid_request` | The daemon could not parse the request. | Update the client and daemon to the same version, then retry. |
| `internal` | Something failed inside Pinakin without a more specific code. | Note what you were doing and the message, then open an issue with both. |
| `already_recording` | A recording is already running. | Stop it first with `pinakin toggle` or `record_stop`, or check `record_status`. |
| `not_recording` | You asked to stop, but nothing is recording. | Start a recording first, or check `pinakin status`. |
| `unknown_recording` | No active recording has that id. | Use an id from `record_status`. The recording may already have stopped. |
| `source_unverified` | The portal did not report the shared monitor's position and size, so a display- or region-scoped recording cannot be verified. | Record the full display without `--display` or `--region`, or use a compositor and portal that report the monitor geometry. See [compositors.md](compositors.md). |
| `wrong_source` | The portal shared a different display or window than the one requested. | Pick the requested display in the portal dialog, or drop the `--display` or `--region` scope. |

## Agent and consent errors

These come back to agents over MCP, and some also appear in the app. See [privacy.md](privacy.md) for how approval, scopes and private mode work.

| Code | What it means | What to do |
| --- | --- | --- |
| `consent_denied` | You declined the consent dialog for this capture. | Approve the dialog when it appears, or change `agent_approval` in Settings if you meant to allow it. |
| `approval_unavailable` | No notification server with buttons is running | Start one, or see `agent_approval` in [privacy.md](privacy.md) |
| `approval_timeout` | The approval dialog was not answered in time. | Retry and answer the dialog when it appears. |
| `private_mode` | Private mode is on, so captures are refused. | Switch it off with `pinakin private off` or on the app's Home page, if you meant to allow captures. |
| `agent_not_allowed` | An agent tried to switch private mode or select an area, which only you can do. Note that `agent_approval = "never"` means never ask, so it lets agents in without a prompt | Switch private mode or select the area yourself, then ask the agent again |
| `scope_denied` | The call needs a scope the agent does not have, for example a full-display capture without a display or region. | Pass a `display` or `region`, or set `agent_full_display = true` if you want to allow full-display captures. See [mcp.md](mcp.md). |

## Still stuck

Note the code, the full message, your compositor and how you installed Pinakin, then open an issue with those details.
 Run `pinakin status` to check the daemon, or `pinakin daemon --verbose` in a terminal for more detail.

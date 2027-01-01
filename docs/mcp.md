# Connecting AI agents (MCP)

`pinakin mcp` is an MCP server over stdio. Agents start it themselves; it
starts the daemon on its first tool call. Read [privacy.md](privacy.md)
before you connect one: screenshots an agent takes are sent to its model
provider.

## Claude Code

Settings › Connect agents in the app does this in one click. Or run:

```sh
claude mcp add --scope user pinakin -- pinakin mcp
claude mcp list    # pinakin should show as connected
```

Leave out `--scope user` to add it to the current project only.

## Codex

Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.pinakin]
command = "pinakin"
args = ["mcp"]
```

## Other MCP clients

Any client that runs stdio servers works: the command is `pinakin`, with
the argument `mcp`. If `pinakin` isn't on the client's `PATH`, give the full
path, such as `/usr/bin/pinakin` or `~/.local/bin/pinakin`.

These commands were current when this was written. If one fails, check the
client's own documentation.

## Tools

| Tool | What it does | Read-only |
| --- | --- | --- |
| `list_displays` | Lists monitors with their name, position, size and scale | Yes |
| `screenshot` | Captures a display or a region, and returns the image | No, saves a file |
| `record_start` / `record_stop` | Starts and stops a recording of a display or region | No, saves a file |
| `record_status` | Lists active recordings | Yes |
| `latest_screenshots` | Returns recent screenshots as images (default 5) | Yes |
| `list_captures` | Lists recent screenshots and recordings | Yes |
| `extract_frames` | Returns frames of a Pinakin recording at given times | Yes |

- The last column is also in each tool's MCP annotations, where a client can
  use it to decide how carefully to ask you. Those are only hints: they
  don't replace private mode, scope or approval.
- Agents must pass a `display` or `region`, unless you set
  `agent_full_display = true`. A good first call is `list_displays`.
- On Windows the displays are called `DISPLAY1`, `DISPLAY2` and so on.
  Windows may number them differently later, so call `list_displays` again
  instead of keeping a name.
- Images sent to the agent are scaled to at most 1920 px on the longer
  edge. The saved files keep their full size.
- `extract_frames` only reads recordings in Pinakin's video folder: the `pinakin-*.mp4` files that `list_captures` lists. Other videos there are refused.
- Errors come back as JSON with a code, such as
  `{"error": {"code": "scope_denied", "message": "..."}}`.

## Example arguments and results

Paths are shortened to `~/...` here. Image results also carry the image
itself; only the text part is shown.

`list_displays` takes no arguments (`{}`) and returns a JSON object:

```json
{"displays": [{"name": "DP-1", "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0}]}
```

`screenshot` with arguments `{"display": "DP-1"}` returns the image and:

```json
{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Pictures/Pinakin/pinakin-2026-01-01_12-00-00.png", "width": 1920, "height": 1080, "sent_width": 1920, "sent_height": 1080}
```

`record_start` with arguments `{"display": "DP-1", "fps": 30}` returns:

```json
{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Videos/Pinakin/pinakin-2026-01-01_12-00-00.mp4", "fps": 30}
```

`record_status` takes no arguments (`{}`) and returns the active
recordings:

```json
{"recordings": [{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Videos/Pinakin/pinakin-2026-01-01_12-00-00.mp4", "fps": 30, "elapsed_secs": 12.5}]}
```

`record_stop` with arguments `{"id": "pinakin-2026-01-01_12-00-00"}`
returns:

```json
{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Videos/Pinakin/pinakin-2026-01-01_12-00-00.mp4", "duration_secs": 12.5, "size_bytes": 1048576}
```

`latest_screenshots` with arguments `{"n": 2}` returns each screenshot
as an image, with a text block like this before each one:

```json
{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Pictures/Pinakin/pinakin-2026-01-01_12-00-00.png", "modified": "2026-01-01T12:00:00+00:00", "width": 1920, "height": 1080}
```

`list_captures` with arguments `{"limit": 20}` returns:

```json
{"captures": [{"id": "pinakin-2026-01-01_12-00-00", "kind": "screenshot", "path": "~/Pictures/Pinakin/pinakin-2026-01-01_12-00-00.png", "size_bytes": 524288, "modified": "2026-01-01T12:00:00+00:00", "width": 1920, "height": 1080}, {"id": "pinakin-2026-01-01_11-59-00", "kind": "recording", "path": "~/Videos/Pinakin/pinakin-2026-01-01_11-59-00.mp4", "size_bytes": 1048576, "modified": "2026-01-01T11:59:00+00:00", "width": null, "height": null}]}
```

`extract_frames` with arguments
`{"path": "~/Videos/Pinakin/pinakin-2026-01-01_12-00-00.mp4", "timestamps": [1.0, 5.0]}`
returns each frame as an image, with a text block like this before each
one:

```json
{"timestamp_secs": 1.0, "width": 1920, "height": 1080}
```

## What the agent meets

| Code | Meaning | What to do |
| --- | --- | --- |
| `scope_denied` | No display or region was given | Call `list_displays`, then pass a display |
| `consent_denied` | You clicked Deny on the approval prompt, or closed it | Ask again; you'll get the prompt again |
| `approval_timeout` | Nobody answered the prompt within 60 s | Ask again while you're at the screen |
| `approval_unavailable` | No notification server with buttons is running. On Windows: notifications are off, or the PC is locked | Start one, or turn notifications on. Or see `agent_approval` in privacy.md |
| `private_mode` | Private mode is on | Turn it off: `pinakin private off` |
| `portal_denied` / `portal_cancelled` | The share dialog was refused or closed | Try again and pick a screen |
| `encoder_unavailable` | No H.264 encoder works | Install the package the message names |
| `daemon_unavailable` | The daemon didn't start within 5 s | Run `pinakin daemon --verbose` to see why |
| `daemon_untrusted` | On Windows: another user serves the daemon's pipe, or Pinakin couldn't check who does. It sent nothing | End the process the message names, or restart Windows, then try again |
| `unsupported_platform` | This system can't do that yet. Windows takes screenshots but doesn't record, and macOS captures nothing | See [#15](https://github.com/youngoat911/pinakin/issues/15) |

## Checking it end to end

1. Connect the agent, then open a small page you can edit in a browser.
2. Ask the agent: "Use list_displays, take a screenshot of the display with
   the browser, describe the button, change its colour to red, then take
   another screenshot to confirm."
3. Click Allow on the approval prompt. The second screenshot should show the
   change, and `~/.local/state/pinakin/audit.jsonl` should list both calls.

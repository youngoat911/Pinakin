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

| Tool | What it does |
| --- | --- |
| `list_displays` | Lists monitors with their name, position, size and scale |
| `screenshot` | Captures a display or a region, and returns the image |
| `record_start` / `record_stop` | Starts and stops a recording of a display or region |
| `record_status` | Lists active recordings |
| `latest_screenshots` | Returns recent screenshots as images (default 5) |
| `list_captures` | Lists recent screenshots and recordings |
| `extract_frames` | Returns frames of a Pinakin recording at given times |

- Agents must pass a `display` or `region`, unless you set
  `agent_full_display = true`. A good first call is `list_displays`.
- Images sent to the agent are scaled to at most 1920 px on the longer
  edge. The saved files keep their full size.
- `extract_frames` only reads recordings in Pinakin's video folder.
- Errors come back as JSON with a code, such as
  `{"error": {"code": "scope_denied", "message": "..."}}`.

## Example results

Paths are shortened to `~/...` here. Image results also carry the image itself; only the text part is shown.

`list_displays` returns a JSON array:

```json
[{"name": "eDP-1", "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "primary": true}]
```

`screenshot` returns the image, plus text like:

```json
{"path": "~/Pictures/Screenshots/pinakin-20260101-120000.png", "width": 1920, "height": 1080, "bytes": 248113}
```

`record_start` returns the recording id:

```json
{"id": "rec-1", "path": "~/Videos/Pinakin/pinakin-20260101-120000.mp4"}
```

`record_stop` returns the finished file:

```json
{"path": "~/Videos/Pinakin/pinakin-20260101-120000.mp4", "bytes": 1048576, "duration_ms": 12500}
```

`record_status` lists active recordings, or an empty list when none are running:

```json
{"recordings": [{"id": "rec-1", "path": "~/Videos/Pinakin/pinakin-20260101-120000.mp4", "elapsed_ms": 8300}]}
```

`latest_screenshots` returns one image per screenshot, each with text like the `screenshot` result above.

`list_captures` returns recent captures, newest first:

```json
{"captures": [{"id": "pinakin-20260101-120000", "kind": "screenshot", "path": "~/Pictures/Screenshots/pinakin-20260101-120000.png", "bytes": 248113, "modified_unix": 1767225600, "width": 1920, "height": 1080}]}
```

`extract_frames` returns one image per requested time, each labelled with its time:

```json
{"path": "~/Videos/Pinakin/pinakin-20260101-120000.mp4", "t_ms": 5000}
```

## What the agent meets

| Code | Meaning | What to do |
| --- | --- | --- |
| `scope_denied` | No display or region was given | Call `list_displays`, then pass a display |
| `consent_denied` | You clicked Deny on the approval prompt | Ask again; you'll get the prompt again |
| `approval_timeout` | Nobody answered the prompt within 60 s | Ask again while you're at the screen |
| `approval_unavailable` | No notification server with buttons is running | Start one, or see `agent_approval` in privacy.md |
| `private_mode` | Private mode is on | Turn it off: `pinakin private off` |
| `portal_denied` / `portal_cancelled` | The share dialog was refused or closed | Try again and pick a screen |
| `encoder_unavailable` | No H.264 encoder works | Install the package the message names |
| `daemon_unavailable` | The daemon didn't start within 5 s | Run `pinakin daemon --verbose` to see why |
| `unsupported_platform` | Capture isn't available on this system yet: only Linux with Wayland | See [#15](https://github.com/youngoat911/pinakin/issues/15) |

## Checking it end to end

1. Connect the agent, then open a small page you can edit in a browser.
2. Ask the agent: "Use list_displays, take a screenshot of the display with
   the browser, describe the button, change its colour to red, then take
   another screenshot to confirm."
3. Click Allow on the approval prompt. The second screenshot should show the
   change, and `~/.local/state/pinakin/audit.jsonl` should list both calls.

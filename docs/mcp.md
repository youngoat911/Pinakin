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

## Example arguments and results

Paths are shortened to `~/...` here. Image results also carry the image
itself; only the text part is shown.

`list_displays` takes no arguments (`{}`) and returns a JSON array:

```json
[{"name": "DP-1", "x": 0, "y": 0, "width": 1920, "height": 1080, "scale": 1.0}]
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

`latest_screenshots` with arguments `{"limit": 2}` returns each screenshot
as an image, with a text block like this before each one:

```json
{"id": "pinakin-2026-01-01_12-00-00", "path": "~/Pictures/Pinakin/pinakin-2026-01-01_12-00-00.png", "modified": 1767268800, "width": 1920, "height": 1080}
```

`list_captures` with arguments `{"limit": 20}` returns:

```json
{"captures": [{"id": "pinakin-2026-01-01_12-00-00", "kind": "screenshot", "path": "~/Pictures/Pinakin/pinakin-2026-01-01_12-00-00.png", "size_bytes": 524288, "modified": 1767268800, "width": 1920, "height": 1080}, {"id": "pinakin-2026-01-01_11-59-00", "kind": "recording", "path": "~/Videos/Pinakin/pinakin-2026-01-01_11-59-00.mp4", "size_bytes": 1048576, "modified": 1767268740, "width": null, "height": null}]}
```

`extract_frames` with arguments
`{"path": "~/Videos/Pinakin/pinakin-2026-01-01_12-00-00.mp4", "timestamps": [1.0, 5.0]}`
returns each frame as an image, with a text block like this before each
one:

```json
{"timestamp": 1.0, "width": 1920, "height": 1080}
```

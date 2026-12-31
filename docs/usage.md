# Using Pinakin

## Commands

```sh
pinakin shot        # take a screenshot
pinakin toggle      # start or stop a recording
pinakin private     # switch private mode (or: private on | private off)
pinakin daemon      # run the background service
pinakin mcp         # run the MCP server for agents
pinakin status      # show daemon and recording state
```

`shot` and `toggle` take `--display NAME` or `--region X,Y,W,H` (compositor coordinates). `toggle` also takes `--fps N` (1 to 120). Without `--display` or `--region`, `toggle` records the monitor you choose in the portal dialog. After the first time, Pinakin remembers your choice and skips the dialog. Recordings are saved as MP4 (H.264) in `~/Videos/Pinakin/`.

Display- and region-scoped recordings require the portal to report the shared monitor's position and size; otherwise they fail with `source_unverified`. Scoped screenshots, and areas selected with `pinakin-app --select`, are unavailable when display scales differ or cannot be determined, because their crop cannot be verified safely.

## Status for scripts

`pinakin status --json` prints one JSON object. It does not start the daemon.

```sh
pinakin status --json
```

While the daemon runs, it exits with 0:

```json
{"pid":69370,"private_mode":false,"recordings":[],"running":true,"version":"0.2.0"}
```

When the daemon isn't running, it prints this and exits with 1:

```json
{"running":false}
```

## The desktop app

```sh
pinakin-app            # open the window (a second run shows the open one)
pinakin-app --toggle   # show or hide the window, for a keybind
pinakin-app --hidden   # start in the tray, for autostart
pinakin-app --select   # drag out an area of the screen and save it (Super+Shift+S)
pinakin-app --select-record  # drag out an area and record it
```

Pinakin opens as a small window, like the Snipping Tool: **New** captures, and beside it you choose a screenshot or a recording, an area or the full screen, and a delay of 3, 5 or 10 seconds. During the delay, New turns into Cancel. The buttons on the right open the full window; **Small window** in its sidebar goes back. Closing the window makes it small again for next time.

**Selecting an area.** The screen freezes and dims, with a bar on top. Drag a rectangle to capture it. The bar switches between a screenshot and a recording, captures the full screen (Enter), or closes (Esc, or a right click).

**After a capture**, a small picture of it shows in the corner for a few seconds, also after `pinakin shot` and `pinakin toggle` while the app runs. Click it to open the capture, or copy or delete it there. It stays while the pointer is on it. Turn it off in Settings › General, or with `preview = false`; a short message then says what was saved. The corner needs niri with Pinakin's window rule ([compositors.md](compositors.md)); elsewhere you get a notification with the picture. Agents' captures show no preview.

**Drawing on a screenshot.** Open one and press the pen button, or D. There is a pen (P), a highlighter (H), an eraser that removes whole strokes (E) and a crop (C), with undo and redo (Ctrl+Z, Ctrl+Shift+Z). Save (Ctrl+S) makes a new screenshot and leaves the original as it was. Copy (Ctrl+C) copies the picture as it looks, without saving it.

The full window has four pages:
- **Home:** one card for screenshots and recordings: pick an area to drag out, one display or all of them. Switch private mode here too.
- **Gallery:** your captures with thumbnails. Filter them by kind and by source (you or an agent), and copy, show in the folder or delete them. Click one to see it in the window: arrow keys step through the others, recordings play there, and Esc closes it. "Open in another app" uses your desktop's default app.
- **Agent activity:** the audit log, live.
- **Settings:** the config file's settings. It also connects Claude Code or Codex in one click, lists the agents you approved (so you can revoke one), and shows the keybinds to paste for your compositor.

The ☰ button folds the sidebar to its icons. A banner above the page appears when the daemon is stopped, private mode is on, or something is being recorded.

The window hides for a screenshot, so it isn't in the picture, and comes back after it. While an area is being recorded it stays in the tray, and comes back when the recording stops. If the window wasn't open and there is no preview, a notification says what was saved, and clicking it opens the capture.

The tray icon is grey when idle, red while recording, and violet in private mode. Its menu has the quick actions and Quit. Closing the window keeps the app in the tray. Quitting the app never stops the daemon or a recording. The theme follows your system's dark or light setting.

Keybinds for each compositor: [compositors.md](compositors.md).

## Configuration

Settings live in `~/.config/pinakin/config.toml`. The app's Settings page edits the same file.

```toml
[output]
screenshot_dir = "~/Pictures/Pinakin"
video_dir      = "~/Videos/Pinakin"
screenshot_format = "png"
preview        = true             # show each capture in the corner of the screen

[recording]
fps       = 30
container = "mp4"

[privacy]
private_mode       = false        # private mode when the daemon starts
agent_approval     = "ask-once"   # "always" | "ask-once" | "never"
agent_full_display = false        # let agents capture without a display or region
audit_log_days     = 30           # 0 keeps the audit log forever
```

The daemon reads the file on every request, so changes apply without a restart. Private mode itself is switched at runtime with `pinakin private`. What each privacy setting does: [privacy.md](privacy.md).

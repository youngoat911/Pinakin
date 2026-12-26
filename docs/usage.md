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

## The desktop app

```sh
pinakin-app            # open the window (a second run shows the open one)
pinakin-app --toggle   # show or hide the window, for a keybind
pinakin-app --hidden   # start in the tray, for autostart
pinakin-app --select   # drag out an area of the screen and save it (Super+Shift+S)
pinakin-app --select-record  # drag out an area and record it
```

The window has four pages:
- **Home:** one card for screenshots and recordings: pick an area to drag out, one display or all of them. Switch private mode here too.
- **Gallery:** your captures with thumbnails. Filter them by kind and by source (you or an agent), and copy, show in the folder or delete them. Click one to see it in the window: arrow keys step through the others, recordings play there, and Esc closes it. "Open in another app" uses your desktop's default app.
- **Agent activity:** the audit log, live.
- **Settings:** the config file's settings. It also connects Claude Code or Codex in one click, lists the agents you approved (so you can revoke one), and shows the keybinds to paste for your compositor.

The ☰ button folds the sidebar to its icons. A banner above the page appears when the daemon is stopped, private mode is on, or something is being recorded.

The window hides for a screenshot, so it isn't in the picture, and comes back after it. While an area is being recorded it stays in the tray, and comes back when the recording stops. If the window wasn't open, a notification says what was saved, and clicking it opens the capture.

The tray icon is grey when idle, red while recording, and violet in private mode. Its menu has the quick actions and Quit. Closing the window keeps the app in the tray. Quitting the app never stops the daemon or a recording. The theme follows your system's dark or light setting.

Keybinds for each compositor: [compositors.md](compositors.md).

## Configuration

Settings live in `~/.config/pinakin/config.toml`. The app's Settings page edits the same file.

```toml
[output]
screenshot_dir = "~/Pictures/Pinakin"
video_dir      = "~/Videos/Pinakin"
screenshot_format = "png"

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

If a command fails with an error code, see [troubleshooting.md](troubleshooting.md).

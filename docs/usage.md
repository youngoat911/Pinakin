# Using Pinakin

## Commands

```sh
pinakin shot        # take a screenshot
pinakin toggle      # start or stop a recording
pinakin private     # switch private mode (or: private on | private off)
pinakin daemon      # run the background service
pinakin mcp         # run the MCP server for agents
pinakin list        # list recent screenshots and recordings
pinakin status      # show daemon and recording state
pinakin config path   # print where the config file is
pinakin config check  # check the config file for mistakes
```

`shot` and `toggle` take `--display NAME` or `--region X,Y,W,H` (compositor coordinates). `toggle` also takes `--fps N` (1 to 120) and `--audio system` ([sound](#recording-sound)). Without `--display` or `--region`, `toggle` records the monitor you choose in the portal dialog. After the first time, Pinakin remembers your choice and skips the dialog. Recordings are saved as MP4 (H.264) in `~/Videos/Pinakin/`.

Display- and region-scoped recordings require the portal to report the shared monitor's position and size; otherwise they fail with `source_unverified`. Scoped screenshots, and areas selected with `pinakin-app --select`, are unavailable when display scales differ or cannot be determined, because their crop cannot be verified safely.

`list` prints one line for each capture in your output folders, newest first: when it was saved, its kind, its size and its path. It shows 20 captures, or up to 200 with `--limit N`, and `--kind screenshot` or `--kind recording` lists only those.

```
2026-12-29 14:05:40  recording    8.3 MB  /home/you/Videos/Pinakin/pinakin-2026-12-29_14-05-12.mp4
2026-12-29 14:03:11  screenshot   412 kB  /home/you/Pictures/Pinakin/pinakin-2026-12-29_14-03-11.png
```

## Recording sound

Recordings have no sound unless you ask for it:

```sh
pinakin toggle --audio system   # record what the computer plays, too
```

To have it every time, including from the app, the tray and your keybinds, set `audio = "system"` under `[recording]` ([Configuration](#configuration)). `--audio off` leaves it out for one recording.

- This is the sound of your default output: music, videos, the other people in a call. It is not your microphone.
- It records all of that output, also when you record one monitor or a region.
- The sound is Opus, in the same MP4 file. Some players and editors don't read Opus in MP4, and play the picture without the sound.
- If the sound can't be recorded, for example because there is no output device, the recording doesn't start and fails with `audio_unavailable`.
- If the sound stops during a recording, for example because the sound server restarted, the picture carries on, and stopping prints a warning.
- Recordings that an agent starts never have sound. See [privacy.md](privacy.md#sound).

It needs PipeWire's PulseAudio service (`pipewire-pulse`), or PulseAudio.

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

## Shell completions

`pinakin completions SHELL` prints a script that completes commands and options with Tab. Save it where your shell looks for it, and open a new shell:

```sh
# bash (needs the bash-completion package)
mkdir -p ~/.local/share/bash-completion/completions
pinakin completions bash > ~/.local/share/bash-completion/completions/pinakin

# fish
mkdir -p ~/.config/fish/completions
pinakin completions fish > ~/.config/fish/completions/pinakin.fish

# zsh: any folder in $fpath will do
mkdir -p ~/.zfunc
pinakin completions zsh > ~/.zfunc/_pinakin
```

For zsh, `~/.zshrc` must add that folder before it calls `compinit`: `fpath=(~/.zfunc $fpath)`. In PowerShell, put `pinakin completions powershell | Out-String | Invoke-Expression` into your profile. After an update, run the command again.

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
audio     = "off"                 # "system" records what the computer plays
container = "mp4"

[privacy]
private_mode       = false        # private mode when the daemon starts
agent_approval     = "ask-once"   # "always" | "ask-once" | "never"
agent_full_display = false        # let agents capture without a display or region
audit_log_days     = 30           # 0 keeps the audit log forever
```

The daemon reads the file on every request, so changes apply without a restart. Private mode itself is switched at runtime with `pinakin private`. What each privacy setting does: [privacy.md](privacy.md).

After editing the file by hand, run `pinakin config check`. It prints `ok`. If something is wrong, it says what and where, and exits with 1:

```
pinakin: error [config_invalid]: invalid config file /home/you/.config/pinakin/config.toml: line 8, column 13: fps must be between 1 and 120, got 0
```

A misspelled setting isn't reported, because Pinakin ignores settings it doesn't know. `pinakin config path` prints where the file is, or would be if you don't have one yet.

### Library folders

`[library] folders` chooses the folders that the Library may look in. The Library page isn't built yet, so nothing reads these folders so far. The Settings page doesn't show this setting: edit the file.

```toml
[library]
folders = ["~/Pictures", "~/Videos", "~/Downloads"]
```

- **Without the setting,** Pinakin asks the system for your Pictures, Videos and Downloads folders, in that order. Their names follow your system, for example `~/Bilder` on a German desktop. On Linux they come from `~/.config/user-dirs.dirs`.
- A default folder that doesn't exist is left out, and Pinakin doesn't create it. So is one that points at your home folder. If none is left, the list is empty.
- **Your own list** replaces the defaults. Each entry starts with `~/` or is an absolute path; one that isn't makes the config invalid. A folder that doesn't exist yet stays in the list.
- `folders = []` turns the Library off.

A config file written before this setting existed still works, and gets the default folders.

#### Image formats

The page shows a picture itself where its web view (WebKitGTK) can. Where it can't, Pinakin decodes it with the system's image library, gdk-pixbuf, into a copy the page can show.

| Format | How it opens |
|---|---|
| PNG, JPEG | By the web view |
| AVIF (`.avif`) | By the web view first. If that fails, decoded with the [system decoder](install.md#heic-and-jpeg-xl) |
| TIFF (`.tif`, `.tiff`) | Decoded. Needs nothing extra |
| JPEG XL (`.jxl`) | By the web view on most distros. Otherwise decoded, if there is a decoder. Ubuntu 24.04 has none |
| HEIC (`.heic`, `.heif`) | Decoded, if there is a decoder: see [install.md](install.md#heic-and-jpeg-xl) |

- A HEIC, TIFF, AVIF or JPEG XL file must hold what its name says. A renamed or damaged file is an error.
- A missing decoder is named in the error. After installing one, open the picture again.
- Pictures over 100 million pixels, or files over 256 MiB, aren't decoded.
- Only the first page of a TIFF is shown. Camera RAW files aren't supported.

# Installing Pinakin

Pinakin runs on Wayland compositors: Hyprland, niri and COSMIC. It needs
PipeWire, `xdg-desktop-portal` with the backend for your compositor, and
GStreamer. The packages pull in everything except the portal backend, which
depends on your compositor (see [compositors.md](compositors.md)).

## From a package

Each [release](https://github.com/youngoat911/pinakin/releases) has a
package for each distro below, for x86_64 and arm64, built and install-tested
on that release. They install `pinakin`, `pinakin-app`, the menu entry, the
icons, a systemd user unit for the daemon, the example configs in
`/usr/share/pinakin/examples/`, and the licences. They never bundle
GStreamer or an encoder: those come from your distro.

To see which one you need, run `uname -m`. It says `x86_64`, or `aarch64` on
arm64. An arm64 package has the same name as the one in the table, but with
`aarch64` instead of `x86_64`, or `arm64` instead of `amd64` for a .deb.
arm64 packages start with the release after 0.2.0. They are tested in
containers only: nobody has captured with one yet.

Arch, CachyOS and EndeavourOS have no arm64 package. Each package is built
and tested in its distro's container image, and Arch's is x86_64 only. On
Arch Linux ARM you can try to build Pinakin [from source](#from-source),
which is untested there.

The release notes have these commands with the full download link; the
file names below are those of 0.2.0. Download the file first, or give dnf
or zypper the link instead of `./FILE`. pacman needs the file: given a
link, it also looks for a signature, which these packages don't have yet.

| Distro | Package (x86_64) | Install | Remove |
| --- | --- | --- | --- |
| Fedora 44 | `pinakin-0.2.0-1.fc44.x86_64.rpm` | `sudo dnf install ./FILE` | `sudo dnf remove pinakin` |
| Fedora 45 | `pinakin-0.2.0-1.fc45.x86_64.rpm` | `sudo dnf install ./FILE` | `sudo dnf remove pinakin` |
| openSUSE Tumbleweed | `pinakin-0.2.0-1.suse.tw.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./FILE` | `sudo zypper remove pinakin` |
| openSUSE Leap 16.0 | `pinakin-0.2.0-1.suse.lp160.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./FILE` | `sudo zypper remove pinakin` |
| Arch, CachyOS, EndeavourOS | `pinakin-0.2.0-1-x86_64.archlinux.pkg.tar.zst` | `sudo pacman -U ./FILE` | `sudo pacman -R pinakin` |
| Debian 13 | `pinakin_0.2.0-1+deb13_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |
| Ubuntu 24.04, Pop!_OS 24.04 | `pinakin_0.2.0-1+ubuntu24.04_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |
| Ubuntu 26.04 | `pinakin_0.2.0-1+ubuntu26.04_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |

Each package installs only on the release it was built for. On Arch, the
release's `PKGBUILD` builds the same package from source with
`makepkg -si`.

The packages aren't signed with a key yet, which is why openSUSE needs
`--allow-unsigned-rpm`, and they aren't in a repository, so they don't
update with your system. To check a download, get `SHA256SUMS` from the same
release, and run `sha256sum --check --ignore-missing SHA256SUMS` in the
folder with the file. Each file also has a build attestation from GitHub,
which shows that the release workflow built it from the tagged commit:

```sh
gh attestation verify FILE --repo youngoat911/pinakin --signer-workflow youngoat911/pinakin/.github/workflows/release.yml
```

Removing a package keeps your captures, your config (`~/.config/pinakin`)
and the audit log (`~/.local/state/pinakin`).

Then install the portal backend for your compositor if you don't have it:
`xdg-desktop-portal-gnome` for niri, `xdg-desktop-portal-hyprland` for
Hyprland, or `xdg-desktop-portal-cosmic` for COSMIC.

### Video encoders

Recordings are H.264. Pinakin uses the first encoder that works, in this
order: VA-API hardware encoding (`vah264enc`), then `x264enc`, then OpenH264
(`openh264enc`). The packages install a software encoder where the distro's
default repositories have one:

| Distro | Installed with Pinakin | Optional, from other repositories |
| --- | --- | --- |
| Fedora | `gstreamer1-plugin-openh264` (recommended; its library comes from Fedora's Cisco repository, which is on by default) | `gstreamer1-plugins-ugly` from RPM Fusion, for x264enc |
| openSUSE | OpenH264 through `gstreamer-plugins-bad`; it needs `libopenh264-8` from openSUSE's openh264 repository, which is on by default | `gstreamer-plugins-ugly-codecs` from Packman, for x264enc |
| Arch | `gst-plugins-ugly` (x264enc) and `gst-plugins-bad` (OpenH264) | `gst-plugin-va`, for VA-API |
| Debian, Ubuntu | `gstreamer1.0-plugins-bad` (OpenH264); `gstreamer1.0-plugins-ugly` (x264enc) is recommended | |

Hardware encoding also needs your GPU's VA-API driver, such as
`intel-media-driver` for recent Intel GPUs. If no encoder works, recording
fails with `encoder_unavailable`, and the message names the package to
install for your distro. The daemon logs which encoder it picked:
`journalctl --user -u pinakin | grep encoder`.

### HEIC and JPEG XL

The Library opens these with the system's image decoders, which some distros leave out. TIFF needs nothing extra.

| Distro | For HEIC | For JPEG XL |
| --- | --- | --- |
| Fedora | `libheif-freeworld`, from RPM Fusion | Nothing extra |
| openSUSE Tumbleweed | `libheif-HEIF`, from Packman | Nothing extra |
| openSUSE Leap 16.0 | `gdk-pixbuf-loader-libheif`, and `libheif-HEIF` from Packman | Nothing extra |
| Arch | `libheif` | Nothing extra |
| Debian 13 | `heif-gdk-pixbuf` | Nothing extra to view it; `libjxl-gdk-pixbuf` for decoding |
| Ubuntu 24.04 | `heif-gdk-pixbuf libheif-plugin-libde265` | No package in the Ubuntu archive |
| Ubuntu 26.04 | `libheif-plugin-libde265` | Nothing extra |

**AVIF** opens in the web view on most distros. If the web view can't show it,
Pinakin uses the system decoder. On Ubuntu 24.04, install `libavif-gdk-pixbuf`
for that step. Ubuntu 26.04 needs nothing extra.

## From source

`packaging/install.sh` installs the build dependencies (it asks for your
password), Rust if needed, and builds and installs Pinakin into `~/.local`:
`pinakin`, the `pinakin-app` window, a menu entry and the daemon's systemd
user unit, in `~/.local/share/systemd/user/`. It works on Arch, Fedora,
Debian/Ubuntu and openSUSE.

```sh
curl -fsSL https://raw.githubusercontent.com/youngoat911/pinakin/main/packaging/install.sh | bash
```

Or from a clone:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh
```

Run it with `--help` for the options, and `--uninstall` to remove it; that
keeps your captures and config.

It installs only the packages you're missing, and the portal backend for
your compositor if it can tell which one you run. On GNOME, it selects
`xdg-desktop-portal-gnome`. Each step shows as one line; the output of the
package manager, git and cargo goes to `~/.local/state/pinakin/install.log`,
and if a step fails the script prints the end of that log. It warns if
`~/.local/bin` isn't on your `PATH`, or if no H.264 encoder is found.

To build by hand instead, you need Rust 1.92 or later, GStreamer with the
PipeWire plugin, and for the desktop app WebKitGTK 4.1, libsoup 3 and an
AppIndicator library (on Fedora: `webkit2gtk4.1-devel libsoup3-devel
libappindicator-gtk3-devel`). Package names differ by distro.

```sh
cargo build --release -p pinakin-cli -p pinakin-app
install -Dm755 target/release/pinakin target/release/pinakin-app -t ~/.local/bin
```

## macOS (preview)

The CLI, daemon and MCP server build and run on macOS. Screen capture does
not work on macOS yet. Tested on macOS 27.3.1 (Apple silicon, `arm64`) with
Xcode Command Line Tools, Rust 1.101.0 (`aarch64-apple-darwin`), Node.js
v26.14.0 and MCP Inspector 2.21.0 (`--cli`).

1. Install the Xcode Command Line Tools (`xcode-select --install`) and Rust
   from [rustup](https://rustup.rs).
2. Clone the repository and build the CLI:

   ```sh
   git clone https://github.com/youngoat911/pinakin.git
   cd pinakin
   cargo build -p pinakin-cli
   ```

3. Run the CLI from the repo folder as `target/debug/pinakin`. Note that
   `status` reports `daemon: not running` (exit code 1) until another command
   such as `private on` starts the daemon:

   ```sh
   target/debug/pinakin private on
   target/debug/pinakin status
   target/debug/pinakin private off
   ```

4. Runtime files live under `~/Library/Caches/pinakin/run` (`drwx------`),
   with the socket at `daemon.sock` (`srw-------`). To stop the daemon, run
   `target/debug/pinakin status` and pass the pid it prints to `kill`, for
   example `kill 12345`. If it says `daemon: not running`, there is nothing to
   stop.

5. To try the MCP server over stdio without an agent, install Node.js and run
   MCP Inspector from the repo folder:

   ```sh
   npx @modelcontextprotocol/inspector "$PWD/target/debug/pinakin" mcp
   ```

   For scripted checks, add `--cli` before the binary path (for example
   `npx @modelcontextprotocol/inspector --cli "$PWD/target/debug/pinakin" mcp --method tools/list`).
   Any other stdio MCP client can run the full path to `target/debug/pinakin`
   with the argument `mcp` (see [mcp.md](mcp.md)).

   What works on macOS today:

   - `tools/list` returns all 8 tools (`extract_frames`, `latest_screenshots`,
     `list_captures`, `list_displays`, `record_start`, `record_status`,
     `record_stop`, `screenshot`).
   - `record_status` starts the daemon and returns `{"recordings": []}`. With
     private mode on (`target/debug/pinakin private on`), it fails with
     `private_mode`.
   - `screenshot` with no arguments fails with `scope_denied`.
   - `list_displays` fails with `unsupported_platform`.
   - Screen capture tools (`list_captures` and `screenshot` with a `display`
     argument) do not work on macOS yet and return an error.
   - Calls are appended to `~/Library/Application Support/pinakin/audit.jsonl`
     (`-rw-------`).
   - The daemon keeps running after the MCP client closes; stop it with
     `status` and `kill` as in step 4.

## Windows (preview)

The CLI, daemon and MCP server build and run on Windows, and `list_displays`
reports monitors. Screen capture does not work on Windows yet. Tested on
Windows 11 (Version `10.0.26300`, Build `26300`, 64-bit) with Rust `1.100.1`
(`stable-x86_64-pc-windows-gnullvm`) and `mingw-mstorsjo-llvm-ucrt
23.1.8-20261215` (via Scoop, without Visual Studio C++ Build Tools).

1. Install Rust from [rustup](https://rustup.rs) (with the C++ build tools
   it requests for the default MSVC toolchain, or the `gnullvm` toolchain
   with LLVM MinGW as tested above).
2. Clone the repository and build the CLI:

   ```powershell
   git clone https://github.com/youngoat911/pinakin.git
   cd pinakin
   cargo build -p pinakin-cli
   ```

3. Run the CLI from the repo folder as `target\debug\pinakin.exe`. Note that
   `status` reports `daemon: not running` (exit code 1) until another command
   such as `private on` starts the daemon:

   ```powershell
   target\debug\pinakin.exe status
   target\debug\pinakin.exe private on
   target\debug\pinakin.exe status
   target\debug\pinakin.exe private off
   ```

4. Runtime files live under `%LOCALAPPDATA%\pinakin\run`, and the audit log
   is appended to `%LOCALAPPDATA%\pinakin\audit.jsonl`. The daemon talks to
   clients over a local named pipe. While the daemon is running,
   `daemon.lock` is locked against reading by other processes on Windows
   ([#214](https://github.com/youngoat911/pinakin/issues/214)), so
   use `target\debug\pinakin.exe status` to get its pid (after the daemon
   stops, `daemon.lock` is readable and contains that pid). To stop the
   daemon, end `pinakin.exe` in Task Manager or run
   `Stop-Process -Id <pid> -Force`.

5. To connect an MCP client over stdio, point it at the full path to
   `target\debug\pinakin.exe` with the argument `mcp` (see
   [mcp.md](mcp.md)). For example, with Claude Code:

   ```powershell
   claude mcp add pinakin -- C:\full\path\to\pinakin.exe mcp
   ```

Current limitations on Windows:

- Screen capture commands (such as `target\debug\pinakin.exe shot`) fail
  with `unsupported_platform`.
- There is no approval prompt on Windows yet, so agent calls that require
  approval (such as `list_captures`) fail with `approval_unavailable` unless
  `agent_approval = "never"` is set under `[privacy]`.
- `list_displays` works over MCP and returns logical coordinates and DPI
  scale.
- When the CLI starts the daemon, the daemon currently inherits redirected
  stdout/stderr handles, so callers that capture the CLI's output wait until
  the daemon stops (tracked in
  [#171](https://github.com/youngoat911/pinakin/issues/171)).
- If a host runs Pinakin inside a Windows Job Object configured to kill
  child processes on close, the daemon stops when that job closes.

## The daemon

The daemon owns the screen capture. You don't start it yourself: the CLI,
the app and the MCP server start it when they need it.

- When the systemd user unit is installed and the user manager knows your
  Wayland display, they start it with `systemctl --user start pinakin`. Its
  logs then go to the journal: `journalctl --user -u pinakin`.
- Otherwise they start it as a background process, whose logs are
  discarded. Run `pinakin daemon --verbose` in a terminal to see them.

The user manager knows your display when the compositor imports it, as
niri does, and Hyprland does under uwsm. To check yours:
`systemctl --user show-environment | grep WAYLAND_DISPLAY`.

You can start the daemon with your session instead:
`systemctl --user enable pinakin`. That works on compositors that start
`graphical-session.target`.

## Starting the app at login

Settings › General › "Start in the tray when you log in" adds an autostart
entry in `~/.config/autostart/`. It is off by default. The entry runs
`pinakin-app --hidden`, which starts in the tray without opening the window.
niri runs autostart entries. Hyprland doesn't by itself, so add
`pinakin-app --hidden` to its start-up commands instead (or use uwsm); see
[compositors.md](compositors.md#hyprland) for Hyprland 0.57's Lua and for
older versions.
On COSMIC, check after your next login; if the app didn't start, add
`pinakin-app --hidden` to your session's startup apps.

## Next

- [usage.md](usage.md): the commands, the app and the config file.
- [compositors.md](compositors.md): portal backends and keybinds.
- [mcp.md](mcp.md): connecting Claude Code and Codex.
- [privacy.md](privacy.md): what agents can see, and what the controls do.

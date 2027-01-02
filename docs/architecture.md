# Architecture

How Pinakin is put together, and where the checks that protect your screen actually happen. For why things are this way, see [decisions.md](decisions.md), in particular [D54, private mode](decisions.md#d54-private-mode). For what the controls do and where they stop, see [privacy.md](privacy.md). This page only describes what exists.

## The pieces

```mermaid
flowchart LR
    CLI["pinakin CLI<br/>crates/cli"] -->|"local socket or named pipe"| D["pinakin daemon<br/>crates/daemon"]
    MCP["MCP server<br/>crates/mcp"] -->|"local socket or named pipe"| D
    APP["desktop app<br/>app/"] -->|"local socket or named pipe"| D
    D --> CORE["capture and recording<br/>crates/core"]
    CORE --> SHOT["Screenshot portal<br/>Linux screenshots"]
    CORE --> CAST["ScreenCast portal and PipeWire<br/>Linux recording"]
    D --> OUT["configured output folders<br/>screenshots and recordings"]
    D --> STATE["state folder<br/>remembered approvals and audit log"]
```

- **CLI** (`crates/cli`): the `pinakin` command. It parses arguments and sends one request to the daemon. It does not capture anything itself.
- **Daemon** (`crates/daemon`): the long running `pinakin` daemon process. It owns the local socket or named pipe, checks who is asking and what they may do, runs captures and recordings through core, and writes the audit log. There is no separate `pinakind` binary.
- **MCP server** (`crates/mcp`): exposes the tools described in [mcp.md](mcp.md) to agents. It is a client of the daemon, and it identifies itself as an agent client.
- **Desktop app** (`app/`): the graphical front end. It is also a daemon client, and it identifies itself as the user.
- **Core** (`crates/core`): the capture and recording machinery the daemon drives. It holds the portal code, the image cropping and encoding, the recording encoder, configuration, paths and error codes.

Clients reach the daemon over a Unix socket in the private runtime folder, or over a named pipe on Windows. The wire format lives in `crates/daemon/src/protocol.rs`. The daemon is the only process that talks to the desktop portals, so portal sessions and restore tokens have one owner.

## A screenshot, end to end

1. A client sends a screenshot request to the daemon, saying whether it is the user or an agent and, for an agent, its name.
2. The daemon checks private mode and agent approval before any capture starts. See "Where the checks live" below.
3. On Linux, core asks the xdg-desktop-portal Screenshot interface for an image of the desktop. Screenshots do not use PipeWire, and there is no window capture. A requested area is cropped from the desktop image after capture.
4. Core encodes the result as PNG or JPEG and saves it in the configured screenshot folder, by default `~/Pictures/Pinakin/`. Captures are not saved in the state folder.
5. The daemon returns the saved path, width, height and format to the client, and records the capture in the audit log. The log records that a capture happened, never the image itself.

Screenshot capture is Linux only at present. On other platforms the daemon returns an unsupported error for screenshots.

## A recording, end to end

1. A client asks the daemon to start a recording. The same private mode and agent approval checks run first.
2. On Linux, core opens an xdg-desktop-portal ScreenCast session. The portal share dialog asks which monitor (recordings can only share a monitor, not a window) to share before the first recording, and a restore token can let later recordings reuse that choice.
3. Core reads frames from the PipeWire stream the portal provides and encodes them as they arrive. The frame rate must be between 1 and 120 frames per second.
4. A client asks the daemon to stop, or private mode is switched on, which stops and saves a running recording. There is no separate recording time limit in the daemon.
5. The finished file is saved in the configured recording folder, by default `~/Videos/Pinakin/`, and the daemon returns its path. The audit log records the start and stop.

Recording is Linux only at present, because it depends on the ScreenCast portal and PipeWire. The daemon keeps one recording state, so a second start request while one is running is refused rather than queued.

## Where the checks live

The checks live in the daemon, in `crates/daemon/src/consent.rs`, so every client that goes through the daemon gets the same answer:

- **Private mode** is checked first. While it is on, every agent request fails with `private_mode`, including listing captures. Your own screenshots and recordings are refused too, and switching it on stops and saves a running recording. Agents cannot switch private mode off. See [D54](decisions.md#d54-private-mode) and [privacy.md](privacy.md).
- **Agent approval** applies to agent clients. Depending on the configured approval mode, the daemon can refuse agent captures, allow them, ask once and remember the answer, or ask every time. There is no per-client scope: agents must pass a display or region unless `agent_full_display` is on. Remembered approvals are stored in the state folder. The CLI and the desktop app identify as the user, so agent approval does not apply to them.
- **The audit log** is written by the daemon, whichever client asked. It records every request except the user's own status checks, not image or video content.

These checks are a guardrail, not a security boundary. Client names are self reported, and a program running as you can call the CLI, edit the config, or talk to the daemon socket directly and say it is the user. [privacy.md](privacy.md) explains that limit in full. For the screen itself: even the daemon only sees the screen through xdg-desktop-portal, so your compositor knows about each capture and the share dialog asks before the first recording.

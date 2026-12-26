# Architecture

How Pinakin is put together, and where the checks that protect your screen actually happen. For why things are this way, see [decisions.md](decisions.md); this page only describes what exists.

## The pieces

```mermaid
flowchart LR
    CLI["pinakin CLI<br/>crates/cli"] -->|"socket"| D["pinakind daemon<br/>crates/daemon"]
    MCP["MCP server<br/>crates/mcp"] -->|"socket"| D
    APP["desktop app<br/>app/"] -->|"socket"| D
    D --> CORE["capture and recording<br/>crates/core"]
    CORE --> PORTAL["xdg-desktop-portal"]
    CORE --> PW["PipeWire"]
    D --> FILES["state directory<br/>captures, recordings, audit log"]
```

- **CLI** (`crates/cli`): the `pinakin` command. It parses arguments and talks to the daemon; it does not capture anything itself.
- **Daemon** (`crates/daemon`, `pinakind`): the long running process that owns the socket, checks who is asking and what they may do, runs captures and recordings, and writes the audit log.
- **MCP server** (`crates/mcp`): exposes the tools described in [mcp.md](mcp.md) to agents. It is a client of the daemon like any other, with no extra powers.
- **Desktop app** (`app/`): the graphical front end, also a daemon client.
- **Core** (`crates/core`): the capture and recording machinery the daemon drives, including the portal and PipeWire plumbing and the error codes in `crates/core/src/error.rs`.

Clients reach the daemon over its socket in the runtime directory. The protocol, including its error codes, lives in `crates/daemon/src/protocol.rs`.

## A screenshot, end to end

1. A client sends a capture request over the socket.
2. The daemon checks the request against the caller's granted scopes and private mode, and asks for consent where the scope requires it.
3. Core asks xdg-desktop-portal for the screen (or a window or region), and reads frames from PipeWire.
4. The image is written to the state directory and its id and path are returned to the client.
5. The daemon appends the action to the audit log. The log records that a capture happened, never the image itself.

## A recording, end to end

1. A client starts a recording; the same scope, consent and private mode checks run first.
2. Core opens the portal and PipeWire stream and encodes frames as they arrive.
3. The client stops the recording, or the daemon stops it when its limits are reached.
4. The finished file lands in the state directory, and the audit log records the start and stop.

Only one capture or recording runs at a time; a second request gets a `busy` error rather than queueing.

## Where the checks live

All of them live in the daemon, so no client can skip them:

- **Consent and scopes** are checked when a request arrives, before core is touched. A call outside the granted scopes fails with `scope_denied`.
- **Private mode** is checked at the same point, so turning it on blocks new captures from every client at once.
- **The audit log** is written by the daemon for every capture and recording, whichever client asked. See [privacy.md](privacy.md) for what it contains.

The portal is the second line of defence: even the daemon only sees the screen through xdg-desktop-portal and PipeWire, under the compositor's own permission rules. See [compositors.md](compositors.md) for how that varies.

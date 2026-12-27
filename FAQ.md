# Frequently asked questions

These are the things people tend to get stuck on. For installation and day to day use, the [README](README.md) and the guides in [`docs/`](docs/) are still the best place to start.

## Why does capture not work on GNOME?

Pinakin captures through the XDG desktop portal, and on GNOME that means the `xdg-desktop-portal-gnome` backend has to be installed and running. If it is missing, or another backend is answering instead, capture can fail even though Pinakin itself started fine.

GNOME has also only had limited testing so far, in a virtual machine, while niri is the compositor used day to day and Hyprland and COSMIC are the other tested setups. So if something behaves oddly on GNOME, please open an issue and say which portal backend you are using. The full picture is in [docs/compositors.md](docs/compositors.md).

## Why does capture not work on KDE?

KDE is not in the tested list in [docs/compositors.md](docs/compositors.md) yet, so there is no tested KDE setup to point you at. Pinakin still needs a portal backend that offers ScreenCast and Screenshot, and that backend needs to be the one answering. If capture fails straight away, check that a suitable portal backend is installed and running, then open an issue with your compositor version and which backend you use. That report is genuinely useful, because it is how KDE support gets tested.

## I get `portal_unavailable`. What does that mean?

It means Pinakin could not reach a usable portal backend. The usual causes are that no backend is installed, the backend for your desktop is not running, or a different backend is answering and does not offer what Pinakin needs. Check the backend for your desktop first. [docs/compositors.md](docs/compositors.md) lists which backend each tested setup uses.

## Does Pinakin record audio?

No. Pinakin does not record audio, so recordings are silent. Audio is not planned for the first version either, so please do not plan around a microphone or system audio track appearing in the file.

## How does agent approval work?

The first time an agent asks Pinakin to do something, Pinakin asks you. You get a desktop notification, and you can allow the agent, deny it, or let the request time out. Denying and timing out both mean nothing is captured.

Approval is per agent, not per request. By default Pinakin asks once and then remembers your choice, so an approved agent is not asked about again. If you would rather be asked every time, set `approval_policy = "always"` in your config. You can also turn MCP off completely with `mcp_enabled = false`, or revoke an agent later from the Agents section in Settings. Every agent request is written to the audit log, whichever way you answer. See [docs/privacy.md](docs/privacy.md) and [docs/mcp.md](docs/mcp.md) for the details.

## An agent request timed out or says approval is unavailable. What now?

`approval_timeout` means nobody answered the notification in time, so the request was dropped and nothing was captured. Just ask the agent to try again and answer the prompt.

`approval_unavailable` means Pinakin could not ask you at all, which usually means notifications are not working in your session. Check that your notification daemon is running, then try again.

## Why did an agent get `scope_denied` or `private_mode`?

`scope_denied` means the agent asked for something outside what it is allowed to do, for example capturing a window when it may only capture a region, or asking for a file outside the folders Pinakin exposes to agents. The agent needs to ask for something within its allowed scope.

`private_mode` means private mode is on, so agent requests are refused. Turn private mode off if you want agents to work, and back on when you do not.

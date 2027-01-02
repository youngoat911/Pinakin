# Contributing to Pinakin

Thanks for helping! Pinakin is a screenshot and screen recording tool for Linux Wayland that AI agents can use over MCP. This guide covers setting up, making a change and getting it merged.

## Ways to help

- **Try it on your setup.** Pinakin targets Arch, Fedora, Debian/Ubuntu and openSUSE, on Hyprland, niri and COSMIC. Reports from real sessions are very valuable, especially for Hyprland and COSMIC. Issues labelled `needs manual check` list what still needs checking by hand.
- **Fix a bug or build a feature.** Start with issues labelled `good first issue` or `help wanted`. Comment on the issue before you start, so two people don't do the same work.
- **Improve the docs**, including this guide.

## Social Winter of Code (SWoC27)

Pinakin is a project in [Social Winter of Code](https://swoc.in/), Season 7. Its issues for the programme carry the `SWoC27` label and one difficulty: `Easy`, `Medium` or `Hard`.

1. Pick an open `SWoC27` issue that nobody is assigned to, and comment that you'd like to work on it. Start once a maintainer assigns it to you.
2. Work on one issue at a time. If an assigned issue has no activity for 7 days, a maintainer may give it to someone else.
3. Open the pull request with `Closes #NUMBER` in its description, and follow [Making a change](#making-a-change).
4. When a maintainer merges it, they add the issue's `SWoC27` and difficulty labels to the pull request.

Only pull requests merged in the coding period, 1 January to 30 March 2027, count for SWoC. swoc.in gives each merged pull request +20 points for Easy, +30 for Medium and +40 for Hard.

## Set up in one command

From a clone, this installs the system packages (it asks for your password) and Rust if needed:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh --deps-only
```

Leave out `--deps-only` to also build and install `pinakin` and `pinakin-app` into `~/.local/bin`. See `./packaging/install.sh --help` for the other options.

You need a Wayland session (Hyprland, niri or COSMIC) to run captures. Building and the automated tests don't need one.

## Build, run and test

```sh
cargo build                     # the CLI, daemon and MCP server
cargo test                      # their tests
cargo run -p pinakin-cli -- shot          # run a command
cargo run -p pinakin-cli -- daemon --verbose
cargo run -p pinakin-app        # the desktop app (needs WebKitGTK)
cargo test --workspace          # everything, including the app
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps   # CI runs this too
cargo fmt --all                 # format; settings in rustfmt.toml
```

CI runs `cargo fmt --all --check`, the clippy line above and `cargo test --workspace` on every pull request, on Ubuntu 24.04. It also uploads test builds of the `pinakin` CLI for Windows and macOS. These builds are unsigned test builds, not releases. Download them from the workflow run's artifacts if you want to try Pinakin on those systems. On macOS, run `chmod +x pinakin` after you download the build. Screen capture is not supported on Windows or macOS yet; those commands return `unsupported_platform`.

A new crate needs a licence that `deny.toml` allows. CI checks that and known security advisories with [cargo-deny](https://embarkstudios.github.io/cargo-deny/); to run it yourself, `cargo install --locked cargo-deny` and `cargo deny check`. The policy is in [decisions.md](decisions.md), D135.

### Packages

CI also makes the source tarball, builds every package from it (an rpm for each Fedora and openSUSE release, the Arch package, and a .deb for each Debian and Ubuntu release), and installs each one in a clean container of the release it is for. It does the same on arm64, except for Arch, whose image is x86_64 only. You can run the same scripts with podman (or docker). Without a third argument, `build-package.sh` builds from your working tree, uncommitted changes included:

```sh
mkdir -p dist
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src fedora:45 packaging/build-package.sh rpm /out
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src archlinux:latest packaging/build-package.sh arch /out
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src debian:trixie packaging/build-package.sh deb /out
podman run --rm -v "$PWD":/src:ro,z -w /src debian:trixie packaging/test-install.sh dist/pinakin_0.2.0-1+deb13_amd64.deb
```

To build from the tarball of the last commit, as CI does, run `packaging/make-source.sh dist/source` first and add `/out/source` to each build command. The .deb build fails if lintian finds an error, and the Arch build if namcap does. Releases are made by a workflow: see [releasing.md](releasing.md).

The install test can't check screen capture: a container has no compositor. Capture is checked by hand, with [release-checklist.md](release-checklist.md).

The app isn't in the default build, so `cargo build` works without WebKitGTK. Everything needs Rust 1.92 or later.

When the app runs, it starts the daemon from the `pinakin` binary next to it. Build both (`cargo build -p pinakin-cli -p pinakin-app`) so the window and the daemon match.

### The website

The website's docs pages are made from `docs/`, so a change there shows on the site once it reaches `main`. To try the site, with Node.js 20.9 or later:

```sh
cd website
npm ci
npm run build    # the site, in website/out
npm run serve    # at http://127.0.0.1:8000
```

`npm run dev` shows each change as you save. More in [website/README.md](../website/README.md).

### Fuzzing

The daemon reads requests from a socket, and nothing in them may make it panic. `fuzz/` feeds random bytes to the code that reads and parses them. It needs [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html), nightly Rust and Linux. Run it for ten minutes or more after you change `protocol.rs` or `read_request` in `server.rs`:

```sh
cargo install --locked cargo-fuzz
cargo +nightly fuzz run request -- -max_total_time=600 -max_len=66000
```

It starts from the requests in `fuzz/corpus/request/`; a new command needs one there. If it finds a panic, it says which file has the input. Fix it, and add the input to `crates/daemon/tests/requests.rs`.

## How the code is organized

New here? Start with [architecture.md](architecture.md) for how the CLI, daemon, MCP server, app and core fit together.

```
crates/core     capture, portals, encoding, paths (Linux-only parts are cfg-gated; Windows parts in src/windows/, stubs in src/unsupported/)
crates/daemon   state, IPC server (transport.rs: socket or Windows named pipe), consent, audit log
crates/library  finds the photos and videos of the Library
crates/mcp      MCP server and its tools
crates/cli      the pinakin command
app/src-tauri   the desktop app's Rust side (commands, tray, live updates)
app/ui          the window: plain HTML, CSS and JS modules, with no npm or bundler
config/         example compositor binds and portal configs
fuzz/           random requests for the daemon (see Fuzzing above)
docs/           the guides, decisions.md (every design choice), releasing and the release checklist
packaging/      install.sh, the rpm spec, PKGBUILD, .deb builder, systemd unit, release scripts
website/        the website on GitHub Pages: a Next.js site with the home page, the downloads and the docs
```

Everything goes through the daemon, which owns the portal sessions and recordings. The CLI, the MCP server and the app are its clients, over a user-only Unix socket (a named pipe on Windows). The app reads the output folders, the audit log and `config.toml` directly, so browsing doesn't fill the audit log.

[decisions.md](decisions.md) records each design choice, and why. Read the entries for the part you're changing.

## Making a change

1. **Branch from `main`.** Keep one change per pull request.
2. **Write tests with the code.** Unit tests go next to the code. Integration tests go in `crates/daemon/tests/` and `crates/mcp/tests/`. Use the mocked portal, so tests don't need a real session. The mock needs `dbus-daemon`, so those tests run on Linux only. `crates/daemon/tests/ipc.rs` runs on every system.
3. **Record choices.** If the plan is unclear and you have to pick, use the simplest option that works, and add an entry to `docs/decisions.md`.
4. **Check on a real session** when you change capture, recording, portals, the tray or keybinds. Say in the pull request which distro and compositor you used.
5. **Run the checks.** Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` before you push, and the `cargo doc` line above if you changed doc comments. CI runs them all. On Windows or macOS, leave out `--workspace`: the app builds on Linux only for now.

### Rules that keep Pinakin trustworthy

- **No network access and no telemetry.** Pinakin never talks to the internet.
- **Agents ask first.** Anything that lets an agent see more of the screen must go through private mode, scope and approval (decisions D54 to D56).
- **The audit log never holds image data,** only paths, sizes and counts.
- **Out of scope for v1:** "Not planned for v1" under Known limits in the [README](../README.md#known-limits) lists ideas that wait until after v1, such as audio, editing recordings and cloud upload. Please open an issue to discuss before working on one.

### Style

- Rust: `cargo fmt` style, clear names, and doc comments on public items. Errors carry a stable `code` and a message for people.
- JavaScript in `app/ui`: ES modules, with no dependencies. Put data into the page as text nodes, never as HTML.
- Text people read (errors, UI, docs): short plain sentences, saying what happened and what to do next.
- Commits: a short summary in the imperative, with a scope if it helps, such as `fix(daemon): keep the restore token after a cancel`.

## Pull requests

Fill in the template. A maintainer reviews it, may ask for changes, and merges it once the checks pass. Small pull requests are reviewed faster.

## Labels

| Label | Meaning |
| --- | --- |
| `good first issue` | A small, well-described task, good for a first contribution |
| `help wanted` | Maintainers would welcome a pull request |
| `bug`, `enhancement`, `documentation` | The kind of issue |
| `area: core`, `daemon`, `mcp`, `cli`, `app`, `packaging`, `ci` | Which part of Pinakin |
| `compositor: hyprland`, `niri`, `cosmic`, `distro-specific` | Where the problem happens |
| `privacy`, `performance`, `ux`, `accessibility`, `tests` | The topic |
| `needs triage`, `needs repro`, `needs manual check`, `blocked` | Where it stands |
| `out of scope` | Waits until after v1 |
| `SWoC27`, `Easy`, `Medium`, `Hard` | Part of Social Winter of Code, Season 7, and its difficulty (see [above](#social-winter-of-code-swoc27)) |

The labels are defined in `.github/labels.yml`. Maintainers sync them to GitHub with `.github/sync-labels.sh`, which needs the GitHub CLI.

## Code of conduct

Everyone who takes part in Pinakin follows the [code of conduct](../CODE_OF_CONDUCT.md). It also says how to report a problem privately.

## Reporting a security or privacy problem

If you find a way for an agent or another program to capture the screen without the user's consent, please don't open a public issue. Contact the maintainer privately through their GitHub profile.

## License

By contributing, you agree that your contribution is licensed under the project's licence, `MIT OR Apache-2.0`, as described in [LICENSE-MIT](../LICENSE-MIT) and [LICENSE-APACHE](../LICENSE-APACHE).

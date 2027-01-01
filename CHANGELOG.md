# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-23

The first release, for Linux on Wayland, x86_64.

### Added

- Screenshots and screen recording (H.264 MP4) on Wayland, through the desktop portal, so the compositor asks before anything is captured.
- Access for AI agents such as Claude Code and Codex over MCP, so they can see the apps they are building, with private mode, per-agent approval, display or region scope, and an audit log.
- The `pinakin` command, the `pinakin-app` window with a tray icon, and a daemon that runs as a systemd user service.
- Packages for Fedora 44, Fedora 45, openSUSE Tumbleweed, openSUSE Leap 16.0, Arch Linux (also CachyOS and EndeavourOS), Debian 13, Ubuntu 24.04 (also Pop!_OS 24.04) and Ubuntu 26.04. Each package uses the distro's own GStreamer and encoders.
- A source tarball with an install script, and a `PKGBUILD` for building with `makepkg -si`.
- `SHA256SUMS` for checking downloads, and a signed build attestation for every file.

Known limits in this release:

- Hyprland and COSMIC are untested. Pinakin targets them, but nobody had captured with it on either yet, on any distro. Other compositors are not targets.
- Capture was checked by hand only on niri, on Fedora 44, with one 1920x1080 monitor at scale 1, using builds from source. GNOME had one short check of an earlier build on Ubuntu.
- The packages were tested in containers only, which does not test capture.
- Two monitors and fractional scales are untested. Display and region screenshots, and dragging out an area, are refused when monitors have different scales.
- The packages are not signed with a key and are not in a repository, so they do not update with the system. openSUSE needs `--allow-unsigned-rpm`.
- Leap 16.0 packages only niri 0.1.9, and no Hyprland or COSMIC. Fedora has no Hyprland; it comes from a COPR.
- No audio, and no windows as capture targets.

[Unreleased]: https://github.com/youngoat911/Pinakin/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/youngoat911/Pinakin/releases/tag/v0.1.0

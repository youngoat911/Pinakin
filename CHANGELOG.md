# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-23

First release of Pinakin, a board you summon to find and jump to a window or an app. The board comes to you, so you do not have to go looking through a grid of icons.

Known limitations: Pinakin is young and has only had one release, so expect rough edges. The GNOME backend needs the companion extension, which has to be installed separately. On KDE Plasma and COSMIC, some of the board interactions are more limited than on the tiling compositors.

### Added

- A full-screen board you summon with a hotkey, a swipe or a corner of the screen. Start typing anywhere on it to search.
- Search across apps and open windows, ranked by how you use them rather than alphabetically.
- A single column by default, a grid when you want more on screen at once, and a strip for each app that is already running.
- A dock that stays out of the way until you need it, with a count of open windows on each app.
- Hover previews of windows, which you can switch off or delay if they get in your way.
- Optional blur behind the board and the dock.
- Keyboard control throughout, with bindings you can change.
- A settings file, and a settings page inside the board for people who would rather not edit text files.
- Support for GNOME, KDE Plasma, Hyprland, Sway, niri and COSMIC, with a backend for each rather than one lowest-common-denominator path.
- Packaging for Fedora through COPR, Debian through a `.deb`, Flatpak through Flathub, and Arch through the AUR. The Flatpak was submitted to Flathub and Arch packaging was in the tree at the time of the release.

[Unreleased]: https://github.com/youngoat911/Pinakin/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/youngoat911/Pinakin/releases/tag/v0.1.0

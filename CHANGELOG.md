# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [0.6.0] - 2026-12-23

### Added

- Paste queue: mark several entries in order with `Ctrl + Enter`, `Ctrl + click` or the **Queue** button. `Enter` pastes the first one and each `Ctrl + V` pastes the next.
- **Check for updates** button in the settings, also in the tray menu, to look for a new version right away and install it from there.

## [0.5.0] - 2026-12-23

### Added

- Copied images get a **Text** form with the text they contain, read on this PC by the reader built into Windows. The search box finds images by that text.

### Changed

- The settings keep the size of the window and scroll, with a bar that can be dragged. `Page Up` and `Page Down` scroll them, and `Tab` expands the panel without closing them.

## [0.4.0] - 2026-12-22

### Added

- Update notices: once a day Nácar checks GitHub for a new release and offers it at the bottom of the list. **Update** downloads it, verifies its size and SHA-256 digest, and reopens on the new version. It can be turned off in the settings.
- The settings show the installed version.

## [0.3.1] - 2026-12-22

### Fixed

- `nacar.exe` carries its pearl icon and version details, so the downloaded file, the Start menu, Windows search and Installed apps show it.

## [0.3.0] - 2026-12-22

### Added

- Settings view, from the sliders button, `Ctrl + ,` or the tray menu: `Win + V`, startup with Windows, keeping the history after closing (1, 7 or 30 days or forever, encrypted), forgetting API keys and tokens after 1 to 60 minutes (15 by default), and a list of apps to ignore.
- `Ctrl + 1` to `Ctrl + 9` paste that row; the first nine rows show their number.

### Changed

- Rune is built with only the features Nácar uses, for a smaller `nacar.exe`.
- The tray menu has a **Settings…** entry instead of the `Win + V` and startup checkboxes.

### Removed

- The raw keyboard input workaround, which the new Rune window backend no longer needs.

## [0.2.0] - 2026-12-22

### Added

- Prebuilt `nacar.exe` attached to each GitHub release, built by a workflow when a version tag is pushed.

### Changed

- Updated Rune to `0c8034e` (2026-12-22): its own Win32 backend and GPU layer replace winit and wgpu, with fixes for Windows cursors, hidden windows and DX12.

## [0.1.0] - 2026-12-21

### Added

- Clipboard history for Windows, kept in memory. Pinned items are saved, encrypted with Windows DPAPI.
- Recognizes colors, links, JSON, JWTs, curl commands, dates and timestamps, lists of numbers and plain text, and offers each one in other forms (for example JSON as TypeScript, Zod or Pydantic, a color as RGB, HSL or OKLCH, a curl command as `fetch` or `httpx`).
- Opens with `Win + V` or `Ctrl + Alt + V` and pastes into the window you were in.
- Search and inline arithmetic. Pin and delete buttons on each row, and a two-step **Clear history**.
- Drag the window anywhere; it reopens where you left it.
- Installs itself per user on first run (Start menu, Settings > Apps, start with Windows) and uninstalls from Settings or the tray.
- `Win + V`, startup and position can be changed from the tray icon.
- English and Spanish, following the Windows display language.
- Skips content that password managers mark as private.
- Animated nacre background rendered with a custom shader.

# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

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

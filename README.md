# Bounds

Free desktop fences for Windows 10 and 11: group the icons on your desktop into translucent, labelled areas, show
any folder on the desktop with a folder portal, roll fences up, tab them together, and save and restore whole
layouts.

Small and quiet: the program that stays running is one native Rust executable (about 0.6 MB) with no runtime, no
account and no telemetry. The settings window is a separate program that is only loaded while it is open.

> Status: early. See [docs/ROADMAP.md](docs/ROADMAP.md) for what works and what is planned.

## What works today
- **Draw fences** by dragging on an empty part of the desktop (left button by default; right or both in
  Settings). Only the icons you put in a fence leave the desktop; every other icon stays a normal desktop icon.
- Drag icons in and out, select several (Ctrl, Shift, rubber band), rename in place, press Delete to recycle files,
  and use Explorer's real right-click menu.
- **Folder portals** with optional in-fence folder exploring and a `Portal > Subfolder` title.
- **Roll-up** that opens on hover, **tabs**, **11 styles**, scrollbars that appear on hover.
- **Snapping** to screen edges and other fences, keeping the spacing you already use (hold Alt to skip it).
- **Double-click the desktop** to hide or show everything with a fade.
- **Layouts**: manual saves and a daily autosave with full-screen previews, restored onto a different monitor
  set-up when needed, and switched automatically when your monitors change.
- **Settings window** (click the tray icon, or use "Configure Bounds" in the desktop menu).
- **Updates** from this repository's GitHub releases, installed at the next start.

## Safety
Fenced icons are moved off-screen, not deleted or changed. They come back when Bounds exits, if it crashes (a tiny
watchdog process puts them back), or with `bounds.exe --restore`.

## Command line
| | |
|---|---|
| `bounds.exe --restore` | put every icon back and exit |
| `bounds.exe --quit` | ask the running copy to exit cleanly |
| `bounds.exe --config` | open the settings window |
| `bounds.exe --check-update` | check GitHub for a newer release |
| `bounds-settings.exe --page N` | open settings on a page (0 General, 1 Your fences, 2 Layouts, 3 Updates, 4 About, 5 Credits) |

## Build
```powershell
cargo build --release     # target\release\bounds.exe and bounds-settings.exe
cargo test --release
.\scripts\build_installer.ps1   # needs Inno Setup 6; writes dist\Bounds-<version>-windows-x86_64-setup.exe
```

## Releasing
Push a tag such as `v0.1.1`. The `release` workflow builds both programs and attaches them to a GitHub release;
installed copies find it through *Check for updates* or the daily background check (private repositories use your
`gh auth login` session, or `BOUNDS_GITHUB_TOKEN`).

## Licence
[PolyForm Noncommercial License 1.0.0](LICENSE): free for any non-commercial use. Third-party components are listed
in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md); the icons are Google Material Symbols (Apache-2.0) and the
interface font is Lexend (SIL Open Font License).

# Bounds: what it does and what is planned

Bounds is a small Windows program that groups desktop icons into labelled areas called fences, shows any
folder on the desktop with a folder portal, and saves whole layouts. It is built to use very little memory and
almost no processor time: the program that stays running is one native executable of about 0.6 MB, and the
settings window is a separate program that only loads while it is open.

## How it works
- Icons stay real desktop files. A fence shows the ones you put in it; their original icons are moved off-screen
  and come back when you take them out, when Bounds exits, if it crashes (a tiny watchdog process restores them), or
  with `bounds.exe --restore`. Every other icon stays an ordinary desktop icon.
- Fence windows sit on the desktop surface, above Explorer's icon layer and below every other window.
- The settings window talks to the running app through a command file and a window message (`src/ipc.rs`).

## Done
- Draw a fence or a folder portal by dragging on the desktop; drag icons in and out; multi-select with Ctrl, Shift
  and a rubber band; Delete (to the Recycle Bin, after asking); rename icons and fence titles in place.
- Folder portals: live contents, open in Explorer, optional exploring inside the fence with a
  `Portal > Subfolder` title, scrollbar that appears on hover.
- Roll-up that opens on hover; tabs (drop one fence on another, Shift-drag to pull a tab out); lock; 11 styles.
- Snapping to screen edges and to other fences, keeping the spacing already in use.
- Double-click the desktop to hide or show everything with a fade; Ctrl+Alt+H does the same.
- Layouts: manual saves and a daily autosave (the newest 14 are kept; manual saves are never deleted), each with a
  full-screen preview on every display; restored onto a different monitor set-up by matching monitors and
  proportions; a layout is remembered per monitor set and switched automatically when monitors change.
- Follows Windows display scaling per monitor, and adapts when displays are added or removed.
- Settings window, self-update from GitHub releases (downloads quietly, installs at the next start), start at
  sign-in through a scheduled task, installer script.

## Planned
- A theming engine: image backgrounds, colours, borders, corners, edge styling, fonts, with true per-pixel
  transparency (this replaces the current drawing code).
- Rules that sort new desktop icons into fences by type, name, date or target.
- Desktop pages, a peek mode that shows fences above open windows, privacy mode.
- A plugin system and widgets (clock, system monitor, notes) built on plugin folders.
- Translations.

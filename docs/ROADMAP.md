# Bounds: what it does and what is planned

Bounds is a small, free Windows program that groups desktop icons into labelled areas called bounds, shows any
folder on the desktop with a folder link, and saves whole layouts. It is built to use very little memory and
almost no processor time: the program that stays running is one native executable of about 2 MB, and the
settings window is a separate program that only loads while it is open.

## How it works
- Icons stay real desktop files. A bound shows the ones you put in it, drawn by Bounds itself so they look and behave
  the same on every version of Windows. The real icons are kept out of the way off-screen and come back when you take
  them out, when Bounds exits, if it crashes (a tiny watchdog process restores them), with `bounds.exe --restore`, or
  with the Bounds Recovery program in the install folder. Every other icon stays an ordinary desktop icon.
- Bound windows sit on the desktop surface, behind every other window.
- The settings window talks to the running app through a command file and a window message (`src/ipc.rs`).

## Done
- Draw a bound or a folder link by dragging on the desktop, or make one from the icons you have selected; drag icons
  in and out; multi-select; Delete to the Recycle Bin; rename in place.
- Folder links with live contents and exploring inside the bound.
- Roll-up that opens on hover (also on the taskbar and the top of the screen), tabs, locking, resizing in icon
  cells, snapping to screen edges and to other bounds.
- Themes with a visual editor, a Simple Theme Editor for one-colour looks, see-through backgrounds, tab styles, title bar
  options (for each bound, too) and decorative tops.
- Hide or show everything with a double-click.
- Layouts: manual and daily automatic saves, restored across monitor set-ups.
- Follows Windows display scaling per monitor.
- Moving a whole set-up to another computer in one file.
- Arrow keys in a bound, and support for screen readers.
- Widgets: clock, calendar, notes and system, and custom ones written in Lua. A script can reach nothing outside its
  widget but what it lists and the user allows.
- Settings window, self-update from GitHub releases, start at sign-in, installer.

## Planned
- Translations.

Anything beyond this comes later, if at all.

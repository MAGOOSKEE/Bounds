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

## Version 0.5.1
What a script can do goes in the store, where it reaches everyone without a new version (Battery did, right after 0.5.0;
tried with made-up values only). Here is what needs the program itself.

Done:
- Now Playing for the store, a script like the others: `playing()` tells it the song, its cover and how far it is,
  `player()` pauses and skips. A script asks for that with `-- needs: playing`. Not live yet; it goes up with the release.
  (There was one built in for a while. One is enough.)
- Options for custom widgets: `-- option: Progress bar` puts a line in the widget's menu that turns something on and off,
  and `option("Progress bar")` tells the script. The settings page for widgets can build on these.
- Custom widgets with pictures and texts of their own: `picture`, `pictures`, `picture_size` and `included` for scripts,
  Add pictures and Save as a file to share in the menu, Add From a File in the tray menu. A `.bwidget` file is a zip with
  all of it (`src/pack.rs`). The store takes them from `site/packages`; Bounds 0.5.0 leaves them out of its list.
- Photos, the first store widget with pictures: a slideshow of your own. Not live yet; it goes up with the release.
- A bound, folder link or widget made from the tray menu goes to a free place near the middle of the screen. It used to
  go where the pointer was, half behind the taskbar.
- The desktop and every linked folder are read on threads of their own, icons included (`src/app/folders.rs`). Before, an
  Explorer window that showed Bounds' data folder set off an endless round: saving where the icons are was a change, after
  which everything was read and saved again. Tried with files changing, the Recycle Bin, a drive that goes and comes back,
  a computer that is not there, Explorer restarting, search, renaming, tabs and dragging.
- A file in a bound that gets another name outside of Bounds stays in its place (`src/renames.rs`): it is known by the
  number Windows gives it. Tried with one and with forty at once, files that take each other's names, folders, and programs
  that save by renaming. An icon that has no place of its own any more goes to a free one instead of the top left corner.
- A data folder with a long name is shortened in the middle on the About page. It used to push the page out of the window.

## The version after that
Asked for:
- A settings page for custom widgets: the script says what can be set, and the widget's menu opens it.
- How often the system widgets look again, faster than every two seconds if wanted.
- A size for the icons of each bound. The hard part is display scaling.

Found on the way:
- A new file can get the spot on the desktop that an icon in a bound had before. When Bounds quits, the two lie on top of
  each other.

Perhaps:
- A double-click on a `.bwidget` or `.btheme` file adds it.

## Version 0.5.0
Done:
- The settings window and the welcome window, new from top to bottom, in light and dark, with a search and full keyboard use.
- The Create menu closes when something else is clicked, and with Esc.
- Icons in the widgets, for scripts too. A calendar to leaf through.
- The desktop menus, the website and the store page in the same style.
- Sixteen widgets and thirteen themes in the store. Scripts can fill shapes, know time zones and the network, and cut or
  wrap long text.
- The clock and the calendar follow a changed clock at once, and are woken on PCs that only half sleep.
- Bounds keep their place, size and see-through look when Explorer stops or is restarted. (In 0.4.1 they all
  shrink into the corner until Bounds is started again, and a bound that is the only one stays lost. Tried on one
  screen and on two.)
- A bound that 0.4.1 left in the corner gets its place back from the newest saved layout, or a normal size.
- After a crash Bounds starts again by itself, if it had been running for two minutes. Ended in Task Manager, it stays
  closed.
- The settings and the welcome window open in the middle of the screen the pointer is on, and never larger than it.
- Two screens with different scaling (100% and 150%): dragging across, docking, menus, hints, and unplugging the second.
- The memory the graphics driver holds on to is given back after a burst of drawing (84 to 57 MB in a trial on a real card).

- Bounds without a mouse: Ctrl+Alt+B from anywhere (with Shift where AltGr+B types a character), Tab, Ctrl+Tab, the menu key, typing a name, Backspace, Page Up and Down in a calendar, and a line round the bound that has the keyboard. A screen reader is told which bound it is.
- Speed, measured in a virtual machine: the bounds show 0.14 s after the start (it was 0.6 s; just after signing in it still waits for the desktop to be complete). At rest Bounds uses 0.9 million processor cycles a second (it was 5.8), because it no longer looks for the pointer all the time. The settings open in under half a second.

- Small previews of pictures, films and PDFs instead of a plain icon, made on a thread of their own. They follow Explorer's
  setting for thumbnails and never make OneDrive download a file. (Eleven files in three folder links: under 1 MB more.)
- A folder link has an order of its own: by name, the newest first, by type or the largest first. The icons of a bound can be
  sorted the same ways, once. Names are in Explorer's order, with "Part 2" before "Part 10".
- The bounds, their names, looks and contents are the same on every set of screens; only their places and sizes belong to
  one. (Up to 0.4.1 each set had bounds of its own. The first time an old set comes back, bounds only it has join the others.)
- A search in every folder link (Ctrl+F, or its title bar menu). The folders inside are looked through on a thread of its
  own, the nearest first, up to 100 finds. Esc or a click elsewhere ends it, so no bound stays half empty.
- Several bounds move together: a box drawn round two or more picks them, dragging one takes the others along. They keep
  their places to each other and stay on the screens.
- The notes of a release show what is new, with recordings and pictures: in the changelog, on GitHub and at the top of the
  What's new page. How they are made is in [CONTRIBUTING](../CONTRIBUTING.md#release-notes), and a test looks after it.

Later:
- Other languages, when there is someone who needs one and can proofread it.

Not tried yet:
- A PC that really goes to sleep.
- The graphics card widget with a real card.
- The look on an ARM64 PC.

## Proposals
Ideas from what people ask for in tools like this one, the most wanted first. None is decided yet.

1. **Find anything on the desktop.** Start typing with a bound chosen and see the matches of all bounds and folder links,
   not only those of one folder link.
2. **A look inside a file.** Space shows the chosen picture, text or PDF large, and Space again closes it.
3. **Sorting by age.** "Screenshots older than a week", next to the rules for types and names.
4. **Appointments.** A widget with the next ones, from a calendar's private link.
5. **Closing at your own pace.** How long a rolled-up bound waits before it closes when the pointer leaves it.

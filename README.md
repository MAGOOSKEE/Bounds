<p align="center"><img src="assets/brand/bounds-banner.svg" alt="Bounds. Tidy your Windows desktop into bounds." width="100%"></p>

<div align="center">

**Group your desktop icons into bounds, show any folder on the desktop, and make it all look the way you like.**

[![Latest release](https://img.shields.io/github/v/release/MAGOOSKEE/bounds?label=release&color=e0793f)](https://github.com/MAGOOSKEE/bounds/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/MAGOOSKEE/bounds/total?color=e0793f)](https://github.com/MAGOOSKEE/bounds/releases)
[![Release build](https://github.com/MAGOOSKEE/bounds/actions/workflows/release.yml/badge.svg)](https://github.com/MAGOOSKEE/bounds/actions/workflows/release.yml)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-e0793f)](#download)
[![Size](https://img.shields.io/badge/running%20size-about%201%20MB-e0793f)](#light-by-design)
[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial-lightgrey)](LICENSE)

[Download](https://github.com/MAGOOSKEE/bounds/releases/latest) ·
[See it](#see-it) ·
[A look around](#a-look-around) ·
[Features](#features) ·
[What's new](CHANGELOG.md)

<img src="assets/demos/welcome.gif" width="100%" alt="A bound being drawn on the desktop and named Bounds, with Welcome! in the middle.">

</div>

- **Draw a bound, drop icons in.** Only the icons you put in a bound leave the desktop; everything else stays where it was.
- **Make it yours.** Themes, see-through backgrounds, fonts, pictures, and decorative tops that hang over the edges.
- **Free, small and quiet.** No account, no cloud, no telemetry.

## See it

<table>
  <tr>
    <td width="50%"><img src="assets/demos/create.gif" alt="Dragging across the desktop, choosing Create Bound Here and naming it."></td>
    <td width="50%"><img src="assets/demos/fill.gif" alt="Dragging icons from the desktop into a bound."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Draw a bound</b>: drag, pick Create Bound Here, name it</sub></td>
    <td align="center"><sub><b>Fill it</b>: drag icons in, drag them back out</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/rollup.gif" alt="A bound rolling up into its title bar and opening on hover."></td>
    <td><img src="assets/demos/tabs.gif" alt="One bound dropped on another, becoming tabs."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Roll up</b>: fold into the title bar, peek on hover</sub></td>
    <td align="center"><sub><b>Tabs</b>: drop one bound on another</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/portal.gif" alt="A folder link opening a folder in place."></td>
    <td><img src="assets/demos/snap.gif" alt="A bound snapping next to another, keeping the gap."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Folder links</b>: any folder, right on the desktop</sub></td>
    <td align="center"><sub><b>Snapping</b>: lines up and keeps your gap</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/hide.gif" alt="Double-clicking the desktop to hide and show the bounds."></td>
    <td><img src="assets/demos/textures.gif" alt="A bound switching between the Garden and Burnout themes."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Hide</b>: double-click the desktop to clear it</sub></td>
    <td align="center"><sub><b>Decorative tops</b>: a hedge, a burnout, or your own</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/tab-styles.gif" alt="One tabbed bound switching between the Rounded, Segmented, Flat and Menu Only tab styles."></td>
    <td><img src="assets/demos/titlebar.gif" alt="A title bar that is hidden until the pointer comes, then pops up from behind the bound."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Tab styles</b>: Rounded, Segmented, Flat or Menu Only</sub></td>
    <td align="center"><sub><b>Title bars</b>: always, on mouseover, or never</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/colours.gif" alt="One bound changing its whole look as a single colour is picked."></td>
    <td><img src="assets/demos/resize.gif" alt="Resizing a bound by a corner and a side, with its size in icon cells beside the pointer."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>One colour</b>: pick it, the whole look follows</sub></td>
    <td align="center"><sub><b>Resize in cells</b>: any size, snapping to whole cells, shown as you drag</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/dock.gif" alt="A bound put down on the taskbar rolls itself up and opens upwards when the pointer comes."></td>
    <td><img src="docs/images/restore-dialog.png" alt="The dialog that asks before restoring a layout, with a choice to save the current setup first."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Taskbar</b>: a bound put on it rolls up by itself</sub></td>
    <td align="center"><sub><b>Snapshots</b>: restoring asks first, and can save what you have</sub></td>
  </tr>
  <tr>
    <td><img src="assets/demos/dropdown.gif" alt="A bound put against the top of the screen rolling up, then dropping down with its label at the bottom."></td>
    <td><img src="docs/images/colour-picker.png" alt="The colour picker: a square for saturation and brightness, hue and opacity bars, and the colour code."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Top of the screen</b>: rolls up, drops down, label at the bottom</sub></td>
    <td align="center"><sub><b>Colour picker</b>: any colour, with opacity</sub></td>
  </tr>
</table>

<sub>Recorded from a real desktop by [`scripts/record_demos.py`](scripts/record_demos.py), which also makes the pictures below.</sub>

## A look around

<table>
  <tr>
    <td width="50%"><img src="docs/images/welcome.png" alt="The Welcome page of the settings window."></td>
    <td width="50%"><img src="docs/images/tutorial.png" alt="The tutorial: step one, Draw a bound."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Welcome</b>: everything Bounds can do</sub></td>
    <td align="center"><sub><b>Tutorial</b>: eight short steps for your first time</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/themes.png" alt="Personalization: the theme library."></td>
    <td><img src="docs/images/editor.png" alt="The theme editor with its live preview."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Personalization</b>: quick colours, tab styles, title bars and themes</sub></td>
    <td align="center"><sub><b>Theme editor</b>: change anything, see it live, with a font search</sub></td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%"><img src="docs/images/create-menu.png" alt="The rectangle left by a drag and the Create menu beside the pointer."></td>
    <td width="50%"><img src="docs/images/title-bar.png" alt="A hidden title bar, and the same bound with it popped up from behind."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Create</b>: the rectangle stays, the menu is beside the pointer</sub></td>
    <td align="center"><sub><b>Title bar on mouseover</b>: hidden, then popped up behind the bound</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/images/tab-styles.png" alt="The four tab styles on the same bound."></td>
  </tr>
  <tr>
    <td colspan="2" align="center"><sub><b>Tab styles</b></sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/theme-groups.png" alt="The theme library in its Built-In, Colour Slates, Custom and Imported dropdowns."></td>
    <td width="50%"><img src="docs/images/quick-colours.png" alt="The same bound in six quick colours."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Theme groups</b>: Built-In, Colour Slates, Custom, Imported</sub></td>
    <td align="center"><sub><b>Quick colours</b>: one colour sets the whole look</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/resize-readout.png" alt="Resizing a bound, with its size in icon cells beside the pointer."></td>
    <td><img src="docs/images/cursors.png" alt="The cursors on a bound's title bar: move, move with a text reticle, hand, and the normal pointer in a menu."></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Resize</b>: the size in icon cells, beside the pointer</sub></td>
    <td align="center"><sub><b>Cursors</b>: move, rename, buttons, menus</sub></td>
  </tr>
</table>

## Download

| Get | What it is |
|---|---|
| [**`Bounds-…-setup.exe`**](https://github.com/MAGOOSKEE/bounds/releases/latest) | The setup program: installs Bounds, can start it with Windows and adds **Configure Bounds** to the desktop menu. |
| [`bounds.exe` + `bounds-settings.exe`](https://github.com/MAGOOSKEE/bounds/releases/latest) | The two programs on their own. Keep them in the same folder. |

Windows 10 and 11. Not signed yet: if SmartScreen asks, choose **More info**, then **Run anyway**.

**Updates.** Bounds checks this repository's releases once a day, downloads a new version in the background and
installs it the next time it starts. After an update it tells you what's new. Turn this off under **Updates**.

## Features

<details>
<summary><b>Bounds</b></summary>

- Draw one by dragging across an empty part of the desktop, with the left button, the right button or both.
- Drag icons in and out and around; select several with Ctrl, Shift or a drag box; rename in place; press Delete to recycle.
- Resize to any size in icon cells (one decimal), snapping to whole cells, with the size shown beside the pointer as you drag; a single row sits in the middle.
- Explorer's own right-click menu on every item.
- Roll a bound up into its title bar; it opens while you point at it. Put one on the taskbar and it rolls up by itself and pops upwards; against the top of the screen it rolls up and drops down, with its label at the bottom.
- Drop one bound on another to make tabs, drag them to reorder, right-click a tab to separate it again.
- On newer Windows 11 desktops, Windows draws the icons inside bounds, so names, sizes and selection boxes look exactly like the rest of your desktop (elsewhere Bounds draws them itself); icons are also kept at matching spots on the real desktop.
- Select icons on the desktop and make a bound from them.
- Lock a bound so it can't be moved, resized or rolled by accident.

</details>

<details>
<summary><b>Folder links</b></summary>

- Show any folder on the desktop, and explore its folders in place with a clickable path.
- Drag files out to move them (Bounds asks first), press Delete to recycle them.

</details>

<details>
<summary><b>Look and feel</b></summary>

- A library of themes, built in and your own, shown as live previews.
- Choose a tab style (Menu Only, Flat, Segmented or Rounded) and when title bars show (always, or popping up from behind the bound on mouseover, or never: grab the top of the inside, or hold Alt and drag, to move; right-click the top edge for the menu).
- The cursor tells you what you are on: move arrows, a hand on the buttons, and move arrows with a text reticle over the title.
- Pick one colour with the visual picker (and an opacity slider) and the whole look follows it, for every bound or just one.
- Themes are filed in dropdowns (Built-In, Colour Slates, Custom, Imported); one you make is called Unsaved Theme until you save it.
- A visual editor: every colour with its own opacity, fonts (searchable, each shown in its own typeface) with bold, italic
  and underline, header height, corner roundness, outlines, gradients, and pictures for the header and the body.
- See-through backgrounds while icons and names stay solid.
- **Decorative tops**: a picture along the top that can hang over the edges, stretched, repeated or with fixed ends; on a bound at the top of the screen it hangs upside down from the bottom, stays as it is, or uses a picture of its own.
- Icon names wrap and shorten the way Explorer does.

</details>

<details>
<summary><b>Desktop</b></summary>

- Snapping to screen edges, the middle of the screen and other bounds, keeping the gap you already use (hold Alt to skip it).
- When the screen resolution changes, bounds change size in proportion; only the Windows scale setting changes what is inside them.
- Double-click the desktop to hide everything, only the icons outside bounds, or only the bounds. Ctrl+Alt+H does it too.
- **Layouts**: save your whole desktop and bring it back, with daily automatic saves and full-resolution previews.
  A "Before Bounds" snapshot is taken the first time Bounds runs, and restoring one asks first and can save your current setup.
  Works across monitors, and follows you when monitors are added or removed.
- Sharp on every display: follows each monitor's scaling.

</details>

<details>
<summary><b>Settings window</b></summary>

- Opens from the tray icon or **Configure Bounds** in the desktop right-click menu.
- A welcome window and a tutorial the first time; a What's new page after each update.

</details>

## Light by design

The part that stays running is one native Rust program, about 1 MB, with no runtime to install. It draws bounds with
the same DirectComposition the Windows 11 desktop uses. The settings window is a separate program that only runs while
it is open.

**Your icons are safe.** Icons in bounds are moved off-screen, never deleted or changed. They come back when Bounds
exits, if it crashes (a tiny watchdog puts them back), or with `bounds.exe --restore`.

<details>
<summary><b>Command line</b></summary>

| | |
|---|---|
| `bounds.exe --restore` | put every icon back and exit |
| `bounds.exe --quit` | ask the running copy to exit cleanly |
| `bounds.exe --config` | open the settings window |
| `bounds.exe --check-update` | check for a newer release |
| `bounds.exe --diagnose` | write a report of the desktop windows and where bounds can be drawn (for troubleshooting) |
| `bounds-settings.exe --page N` | open settings on a page (0 Welcome, 1 Your bounds, 2 Layout, 3 Updates, 4 About, 5 Credits, 6 Personalization, 7 Theme editor, 8 Folder Links, 9 Hide, 10 Rollup, 11 Tabs, 12 Settings, 13 Tutorial, 14 What's new) |
| `bounds-settings.exe --welcome` | show the first-run welcome window |

</details>

<details>
<summary><b>Build it yourself</b></summary>

```powershell
cargo build --release            # target\release\bounds.exe and bounds-settings.exe
cargo test --release
.\scripts\build_installer.ps1    # needs Inno Setup 6; writes dist\Bounds-<version>-windows-x86_64-setup.exe
python scripts\record_demos.py target\release\bounds.exe   # re-record the demonstration GIFs
```

To release, add the version's notes to [CHANGELOG.md](CHANGELOG.md) and push a tag such as `v0.2.0`: the `release`
workflow tests, builds the programs and the setup program, and publishes them with those notes.

</details>

## Licence

[PolyForm Noncommercial License 1.0.0](LICENSE): free for any non-commercial use. Third-party components are listed
in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md); the icons are Google Material Symbols (Apache-2.0) and the
interface font is Lexend (SIL Open Font License).

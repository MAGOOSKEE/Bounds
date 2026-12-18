# What's new

Newest first. The settings window shows these notes on its What's new page, and Bounds points to
them after an update. Keep each item to one plain sentence.

## 0.2.0
- Where the desktop allows it (newer Windows 11), Windows draws the icons inside bounds, so they keep its own names, sizes, selection boxes and renaming; scroll them with the mouse wheel and drag them in, out and around. On Windows 10 and older Windows 11, Bounds draws the icons itself, as before.
  <br><img src="assets/demos/fill.gif" width="520" alt="Dragging icons into a bound, drawn by Windows with its own names and selection boxes.">
- Icons you put in bounds are also placed at matching spots on the real desktop, so they sit roughly in the right place even when Bounds is not running.
- Drag tabs to rearrange them, and drag icons to rearrange them inside a bound.
  <br><img src="assets/demos/tabs.gif" width="520" alt="Dropping one bound on another to make tabs, which can then be dragged into a new order.">
- Select icons on the desktop, drag across empty space and choose Create a Bound to put them in a new bound.
  <br><img src="assets/demos/create.gif" width="520" alt="Dragging across the desktop and choosing Create a Bound.">
- Folder portals are now called Folder links, and the folder is chosen with the standard Windows folder picker.
  <br><img src="assets/demos/portal.gif" width="520" alt="A folder link opening a folder in place.">
- The Create menu is a light, native-looking menu with small icons beside the pointer; it and its purple rectangle stay fully shown within about a centimetre, fade as the pointer moves away, and are gone by about two inches, for good.
  <br><img src="docs/images/create-menu.png" width="560" alt="The purple rectangle left by a drag, and the Create menu beside the pointer.">
- Tab style (Menu Only, Flat, Segmented or Rounded) and Titlebars (Always visible, On mouseover or Never) can be chosen on the Personalization page, with a picture of each.
  <br><img src="assets/demos/tab-styles.gif" width="520" alt="One tabbed bound switching between the four tab styles.">
  <br><img src="docs/images/tab-styles.png" width="560" alt="The four tab styles side by side.">
- Title bars that are hidden pop up from behind the bound when the pointer comes; with Never, hold Alt and drag to move a bound.
  <br><img src="assets/demos/titlebar.gif" width="520" alt="A title bar hidden until the pointer comes, then popping up from behind the bound.">
  <br><img src="docs/images/title-bar.png" width="560" alt="A hidden title bar, and the same bound with it popped up.">
- The tab styles are drawn so they line up and read clearly.
- One colour sets a bound's whole look: pick it on the Personalization page (all bounds) or from a bound's menu (just that bound).
  <br><img src="assets/demos/colours.gif" width="520" alt="One bound changing its whole look as each colour is picked.">
  <br><img src="docs/images/quick-colours.png" width="560" alt="The same bound in six quick colours.">
- Every built-in skin uses Segoe UI Variable Display Semibold at 12 pt (Segoe UI Semibold where that font is missing), with a slightly taller title bar to suit it.
  <br><img src="assets/demos/themes.gif" width="520" alt="A bound switching between built-in skins, all with the same title font.">
- The theme editor can search your fonts and shows each one in its own typeface.
  <br><img src="docs/images/editor.png" width="560" alt="The theme editor with the font list open, each font shown in its own typeface.">
- Bound sizes snap to whole and half icon cells, and a small readout beside the pointer shows the size while you resize ("2 x 5" from a corner, one number from a side).
  <br><img src="assets/demos/resize.gif" width="520" alt="Resizing a bound by a corner and a side, with its size in icon cells beside the pointer.">
  <br><img src="docs/images/resize-readout.png" width="560" alt="The size readout beside the pointer while resizing.">
- The cursor changes with where you point: move arrows on the title bar, a hand on its buttons, move arrows with a text reticle over the title, and the normal pointer while a menu is open.
  <br><img src="docs/images/cursors.png" width="560" alt="The cursors on a bound's title bar: move, move with a text reticle, hand, and the normal pointer in a menu.">
- A bound put down on the taskbar rolls itself up; one you opened by double-clicking while it rested there stays open if you move it away and put it back.
  <br><img src="assets/demos/dock.gif" width="520" alt="A bound put down on the taskbar rolling itself up, then opening upwards on hover.">
- When the screen resolution changes, bounds change size in proportion; their contents only change size with the Windows scale setting.
- The icon size follows Windows, and refreshing the desktop restarts Bounds so no icons are left behind.
- The first time Bounds starts it saves a "Before Bounds" snapshot of your desktop, and restoring any snapshot asks first and can save your current setup before replacing it.
  <br><img src="docs/images/restore-dialog.png" width="360" alt="The dialog that asks before restoring a snapshot, with a choice to save the current setup first.">
- Fixed: renaming an icon no longer leaves ghost icons on the right of the screen, and no longer shows icons that were hidden.
- Fixed: refreshing the desktop no longer leaves hidden icons piled in a corner.
- Fixed: Bounds could fail to start again after an update or a restart; it now waits for the old copy to finish.
- Fixed: restoring a layout from the preview window did not ask first; every way of restoring now does.
- Fixed: the Create menu could fade away before you could click it, and its buttons did not light up; it now stays while you move onto it and each button lights up under the pointer.

## 0.1.0
- Draw a bound by dragging across an empty part of the desktop, with the left button, the right button or both.
- Drag icons in and out, select several, rename in place, and press Delete to send files to the Recycle Bin.
- Folder links show any folder on the desktop, and can explore its folders in place.
- Roll a bound up into its title bar; it opens while the pointer is over it. Rolled-up bounds can sit on the taskbar and pop upwards.
- Drop one bound on another to make tabs; right-click a tab to separate it again.
- Bounds snap to screen edges, the middle of the screen and each other, keeping your usual gap.
- Double-click the desktop to hide everything, just the icons outside bounds, or just the bounds.
- Themes: a library of built-in themes and your own, with a visual editor for colours, fonts, pictures and decorative tops.
- Bound backgrounds can be see-through while icons and names stay solid.
- Layouts: save and restore your whole desktop, with daily automatic saves and full-resolution previews.
- A welcome window and a step-by-step tutorial for your first time.

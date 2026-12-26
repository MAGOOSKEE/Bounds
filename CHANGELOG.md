# What's new

Newest first. The settings window shows these notes on its What's new page, and Bounds points to
them after an update. Keep each item to one plain sentence, give a long list headings (###), and
show what is new: [how the notes are made](CONTRIBUTING.md#release-notes).

## 0.5.1
### New
- Now Playing, a widget with the song or video that is playing and its cover. Its buttons go back, pause and go on.
  <br><img src="assets/demos/playing.gif" width="520" alt="Two Now Playing widgets of different shapes: a click goes to the next song, another pauses it, and both show the new cover.">
- Now Playing on Vinyl, in the store, shows the song as a record. The arm moves inwards until the song ends, and a click on the record stops it.
  <br><img src="assets/demos/vinyl.gif" width="520" alt="Two record players of different shapes with the cover of the song in the middle: the next song goes on, the arm goes back to the edge, and a click stops the record.">
- Widgets can have pictures of their own. Right-click one that uses them and choose Add pictures.
- Photos, a slideshow of your own pictures in any size, is the first of these in the store.
  <br><img src="assets/demos/photos.gif" width="520" alt="The Photos widget: a click shows the next picture, and the picture fills the widget as it is made wider and taller.">
- Widgets you write can show what is playing too, once you allow it.
- A widget you made can be shared as one file, pictures and all. Right-click it and choose Save as a file to share. To add one you were given, choose Create Widget in the tray menu, then Add From a File.
- What you create from the tray menu now appears in a free spot near the middle of the screen.
- A folder link says so when its folder can’t be reached, and shows it again when it is back.
### Fixed
- The desktop could stutter and Bounds keep the processor busy for as long as an Explorer window showed its data folder, for example after Open widgets folder.
- Folders and icons are read in the background, so a slow or distant folder no longer holds up the desktop.
- A file in a bound keeps its place when it is renamed in Explorer or by another program. It used to drop out of the bound.
- The About page no longer slides sideways when your data folder has a long name, as it has in the Microsoft Store version.

## 0.5.0
### On your desktop
- Pictures, films and PDFs show a small preview instead of a plain icon, as they do in Explorer.
- A folder link can show the newest files first, or sort by type or size: right-click its title bar and choose Sort by.
  <br><img src="assets/demos/order.gif" width="520" alt="A folder of pictures and papers with small previews, sorted by name, by newest first, by type and by largest first.">
- Search in a folder link: click in it, press Ctrl+F and type part of a name. It looks through the folders inside as well.
  <br><img src="assets/demos/search.gif" width="520" alt="Typing “invoice” in a folder link: the Invoices folder and the three invoices inside it are left.">
- Sort new files by their name: everything with “invoice” in it goes into one bound, for example. The rules are under Features, Sorting.
  <br><img src="assets/demos/names.gif" width="520" alt="New files arrive on the desktop. Those with “invoice” in their name go into one bound, those with “trip” into another, and a picture stays.">
- Choose when a rolled-up bound opens: as soon as you point at it, after a short pause, or on a click. The choice is under Features, Rollup.
  <br><img src="assets/demos/opening.gif" width="520" alt="A rolled-up bound opening when pointed at, after a pause, and on a click.">
- Move several bounds at once: draw a box round them on the desktop, then drag one of them.
  <br><img src="assets/demos/several.gif" width="520" alt="A box drawn round two bounds, which then move together while a third stays where it is.">
- Names are sorted as in Explorer, with “Part 2” before “Part 10”.
- Use your bounds without a mouse: Ctrl+Alt+B shows the desktop and goes to them, Tab goes to the next one, and a line shows where you are.
- With the keyboard, Ctrl+Tab goes to the next tab, the menu key opens a menu, and typing goes to an icon by its name.
- The menus show the colours of every theme and an icon for each kind of widget. The list of widgets shows as many as fit, and More leads to the rest.
- Icons are sharp at every display scaling.
### Store
- More widgets and themes, all of them free, on a new page of the settings and on the website. Press Add and it is on your desktop or in your themes.
- Nine new widgets: A saying a day, Daylight, Focus timer, Habits, Headlines, Moon, Network, The year and World clock.
  <br><img src="docs/images/new-widgets.webp" width="720" alt="The nine new widgets.">
- Five new decorative themes: Desert, Little Train, Moon Base, Picket Fence and Theatre.
  <br><img src="docs/images/new-themes.webp" width="720" alt="A bound in each of the five new themes.">
- “Add to Bounds” buttons on the website. They work only with Bounds' own website, Bounds always asks first, and you can switch them off in the settings.
- You can send in your own widgets and themes. Each one is looked at first.
### Widgets
- The weather, PC, countdown, water, to-do and graphics card widgets are drawn anew, and the system widget has icons.
- Look through the calendar: the arrows beside the month's name, or the mouse wheel, go to another month. Click the name to come back.
- A script can draw 67 icons, fill shapes, ask for the time in another time zone, and see how busy the network is.
### Settings
- The window is new from top to bottom: clearer pages, larger writing, and less to read before you get to work.
- It has a light and a dark look. It follows Windows, or choose one under Settings, Light or dark.
  <br><img src="docs/images/settings-looks.webp" width="720" alt="The settings window in its dark and its light look.">
- Find a setting: type what you are looking for in the box at the top left, or press Ctrl+F.
- Everything can be used with the keyboard, and shows where you are. Ctrl+Tab goes to the next tab.
- Themes are shown on your own wallpaper, with as much of it showing through as on the desktop.
- Bounds asks before it removes a bound, a layout or a theme.
- The recordings are sharp in every window size, and animations are off when they are off in Windows.
- The window opens in the middle of the screen you are working on, and always fits on it.
### Speed and safety
- Bounds is on your desktop sooner, and does even less while nothing happens.
- It gives back the memory its drawing needed for a moment: about a third less with many bounds.
- If Bounds ever crashes, it starts again by itself.
- A theme file can no longer point to a picture on another computer.
### Website
- A new look, in light and dark, with a small desktop to try Bounds on, and a search in the wiki.
### Fixed
- When a screen was connected or removed, bounds went back to how they were the last time that set of screens was in use: new ones were gone, removed ones were back, and names, looks and icons had changed back. Every set of screens has the same bounds now, each in its own place.
- When the size of the desktop's icons was changed just before Bounds started, bounds showed their icons in the old size.
- When Explorer stopped or was restarted, the bounds shrank into the corner of the screen. They now come back where they were within a second or two, and a bound that was lost that way gets its place back.
- After that, bounds were no longer see-through.
- On screens with different scaling, a bound takes the right size as you drag it from one to the other, and docks where you drop it.
- After the display scaling was lowered, bounds could end up far too small.
- On a second screen with other scaling, the menus and hints of Bounds were too small or too large.
- Two widgets that show how busy the processor is got in each other's way.
- The Create menu stayed open when you clicked the taskbar or another window. Esc closes it now, too.
- Opening the settings while the welcome window was still open showed an empty window.
- A bound showed a scroll bar although all its icons fitted, when it was a few pixels short of a whole row.

## 0.4.1
- Widgets: a clock, a calendar, notes, and how busy your PC is. Draw an area on the desktop and choose Create Widget Here.
- You can make widgets of your own with a small script, and the wiki has a guide and seven finished ones. A script that wants to use the internet, a file or a program has to ask you first.
- Any bound or widget can have its own choice of title bar: always, on mouseover or never.
- New decorative theme: Flower Bush, the bush Bounds started with, drawn again.
- Favourite themes: press the star on a theme to have it in its own group at the top of the library, and at the top of the Theme menu on the desktop.
- Every theme has a short description. You can write one for your own themes.
- Nine decorative themes now fill the whole title bar, as the bush does: Castle, Bookshelf, Campfire, Cat Nap, Coral Reef, Haunted, Hedge and Mossy Log too.
- On those, names, tabs and buttons blend into the picture: a soft shade of the picture itself lies behind them, and the words are light or dark, whichever suits it.
- The menu and close buttons keep clear of towers, bows, stamps and other pictures at the corners.
- In the theme editor, a picture border can take the place of the title bar, and you can move the title bar's buttons in from the sides.
- Microsoft Store version: “Configure Bounds” can be on the desktop and, on Windows 11, in the desktop's right-click menu. Switch them on under Settings, Start-up.
- Microsoft Store version: the Updates page is gone, as the Store does the updating. What's new is under About.
- Move to another PC: Settings can save your bounds, themes and settings to one file, and open it on another computer.
- Screen readers such as Narrator can read a bound, its tabs and its icons, and open or switch them.
- The arrow keys, Home and End go from icon to icon in a bound.
- There are more themes to download on the website.
- The settings program is a fifth smaller.
- “Configure Bounds” brings the settings in front of other windows.
- Tabs with short names leave their spare room to tabs with long ones, so fewer names are cut short.
- Fixed: in the Microsoft Store version, the buttons that open a folder of Bounds did not find it.
- Fixed: with display scaling above 100%, a restored layout made the bounds too big. Layouts you saved before come back right as well.
- Fixed: with any tab style but Rounded, hidden title bars came back after a restart.
- Fixed: some names were cut short although there was room for them, mostly on narrow bounds.
- Fixed: with Segmented tabs, the names of the other tabs could not be read on a light theme.
- Garden, Cherry Blossom and Fairy Lights no longer leave a gap at the top corners of a bound.

## 0.4.0
- Bounds is now free for all use, work included, and open source: its licence is the GNU General Public License 3.0.
- Twenty-one decorative themes, in their own group: Castle, Cat Nap, Bookshelf, Cherry Blossom, Night City, Campfire, Notebook, Candy Cane and more. Garden and Burnout are redrawn.
- A theme can have a picture border that goes all the way round a bound and sticks out of it. It fits any size of bound, rolled up and as a drop-down too.
- The theme editor sets up such a border: choose a picture, drag the lines where it is cut and where the bound's edge lies, and see it at five sizes. It can also guess the cuts.
- New items on the desktop can go into a bound by their type. Set the rules under Features, Sorting.
- There are now builds for PCs with an ARM processor and for 32-bit Windows 10.
- There is a theming guide and a wiki on the website.
- The settings window shows many more features in motion, and the tutorial has new steps: resizing, bounds on the taskbar and at the top of the screen, and sorting.
- Animations are smoother, and Bounds recovers when the graphics driver restarts.
- Fixed: Bounds did not start on a PC that lacked the Microsoft Visual C++ runtime. It no longer needs it.
- Fixed: the icon by the clock was blank in 0.3.0 and 0.3.1.
- Fixed: on Windows 11 the wallpaper went black for a moment when you hid your desktop icons.
- Fixed: names were hard to read on a bound made from one light colour, such as yellow or orange.
- Fixed: the name of a tab vanished for a moment while another tab was being chosen.
- Fixed: a bound with no name could stop Bounds, also every time it started.
- Fixed: a tab group could fall apart into bounds on top of each other after a restart (after New tab, or after its first tab was taken out or deleted).
- Fixed: the arrows of the sections in the theme editor did not turn when a section was opened.

## 0.3.1
- Fixed: after Bounds updated itself, Windows' Installed apps went on showing the version first installed.
- Fixed: an update replaced the program and the settings window but left the old recovery program; it is now updated too.

## 0.3.0
- The settings window has a new layout: seven places instead of seventeen, with the related pages as tabs along the top, and one orange accent throughout.
  <br><img src="docs/images/themes.png" width="720" alt="The new settings window on the Themes page, with tabs along the top and an In use mark on the applied theme.">
- A theme in use by a bound is marked in the theme library, and Apply to all bounds is now the main button there.
- A theme exported to a file carries its pictures with it, so it looks the same on another computer; importing one that is missing pictures says which.
- Applying an unsaved theme saves it as My theme 1, 2 and so on, instead of piling up copies called Unsaved Theme.
- Before restarting to apply an update Bounds says so on screen, and if the settings window was open it opens again on What's new.
- Every downloaded update is checked against the SHA-256 hash GitHub publishes for it, and Bounds no longer borrows a GitHub sign-in from other programs.
- Buttons, switches and the sidebar can be used from the keyboard (Tab, then Space or Enter) and are named for screen readers.
- If Bounds stops on an internal error it now leaves a short note in crash.txt in its data folder.
- Fixed: refreshing the desktop made every bound vanish and every icon jump back for a second or more while Bounds restarted itself; the icons are now hidden again as Explorer moves them, with nothing restarted.
- Fixed: applying themes with different title bar heights made bounds rolled up on the taskbar creep upwards and stay there.
- Fixed: a command sent from the settings window in quick succession with another could be lost.
- Rolled-up bounds open and close without the bottom edge lagging behind: the open bound is drawn once and uncovered by the graphics card as it moves.
- Dropping one bound onto another to make tabs is smooth: it lands on the other one and the tabs appear, instead of fading to a gap that showed the desktop.
- The segmented and rounded tab pills are taller so names fit comfortably, and names on flat and rounded tabs are centred by the height of their capital letters.
- Starting Bounds while it is already running opens the settings, and Settings has a new Put my icons back button.
- Bounds is available as a Microsoft Store package, which the Store keeps up to date.

## 0.2.2
- Tabs match the pictures on the Tabs and titlebars page: the segmented control has its own darker body and edge, the lit tab is a pill, and tab names are drawn on the whole title bar so a short bar never clips them (before, on a thin bar the names could be cut off). The lit tab slides to the one you choose.
  <br><img src="docs/images/tabs-vs-settings.jpg" width="560" alt="Rounded, segmented and flat tabs: the pictures on the Tabs and titlebars page on the left, the real bound on the right.">
  <br><img src="docs/images/tab-slide.jpg" width="560" alt="The lit tab sliding from the first tab to the third.">
- Every built-in theme now has the title bar height (27) and corner roundness (4) of the custom dark theme this was tuned on, and so does a new theme.
- Bounds against the left, right, top or bottom of the screen (the taskbar side included) stay against it, at the same distance, when the resolution or scale changes. Best fit never leaves bounds overlapping (a theme's decorative top counts), keeps them off the taskbar, and sets two bars that rest on the bottom side by side rather than lifting one.
- A change of Windows display scale is treated like any other change of set-up: bounds grow or shrink with the scale, keep their arrangement, and the layout for the old scale is kept for the way back.
  <br><img src="docs/images/scale-100-150-200.jpg" width="640" alt="The same layout on a 1920 x 1080 screen at 100%, 150% and 200% Windows scale: the bounds grow with the scale and the bars stay on the taskbar.">
- A layout previewed on a different set-up is shown on the main display only (a one-screen layout, or the main screen of a dual one), and says so when the resolution or scale differs.
  <br><img src="docs/images/layout-preview-note.jpg" width="560" alt="A preview of a 1080p layout on a larger screen, with the note that it can look different.">
- Apply to all now always uses what is on screen: after a theme was saved once, further changes (made in the Simple Theme Editor, which keeps its changes in memory) were not saved first, so the bounds kept the old look until Bounds was restarted.
- Icons that only come small (shown tiny in the middle of their cell) are enlarged to fill it. Enlarging is by pixels, so they stay crisp, with only the seam between two pixels smoothed; and the dark rim some small icons have (their edge blended with black) is no longer drawn.
  <br><img src="docs/images/small-icon-enlarged.png" width="420" alt="A small glyph as 0.2.1 drew it (a few pixels) and as 0.2.2 draws it (filling the icon, crisp).">
- Fixed: started at sign-in, Bounds could be up before Explorer had made the desktop, and then showed no bounds at all until it was restarted. It now waits for the desktop, its icons and the monitors to settle before it places anything.
- Fixed: after a restart, with the monitors still being set up, every bound could be thrown to the top-left corner (and that was then saved). Bounds are never reset to a corner now; layouts with every bound on one spot, left by older versions, are ignored.
- A set of monitors is recognised by where its monitors are, not by the names Windows gives them (which can swap round after a restart), so a saved layout is found again and applied exactly, and a layout restored from the Layout page puts the loose icons back too.
- A monitor set-up Bounds has not seen before is fitted to from the most similar one you arranged yourself (best fit): bounds keep their monitor and their edge (one resting on the taskbar stays on it), keep their size in icon cells, follow the desktop icon size, and are moved apart if they would overlap; going back to a known set-up restores it to the pixel. Layout, in Settings, has a new choice, When the resolution changes: Best fit, or Scale uniformly, which keeps every bound's relative place and sizes it with the resolution.
- The loose icons on the desktop are remembered for each set of monitors and put back after Windows shuffles them (it does that when monitors come and go, as a display profile switcher makes happen at every sign-in).
- Bounds follow the desktop's icon size: change it (Ctrl and scroll on the desktop) and each bound keeps showing the same number of icons across and down, with the icons inside redrawn at the new size and bounds that grew pushing their neighbours along; one saved at another icon size is adjusted as it starts.
- Tabs and the other rounded shapes are drawn with smooth edges, tab names and titles use smooth grey text, and tabs are spaced more evenly.

## 0.2.1
- Bounds now always draws the icons in bounds itself (the mode where Explorer drew them is gone), so they look and behave the same on every version of Windows.
- A selected icon shows its full name, wrapped. After you click empty desktop the highlight goes but the full name stays, until you click another icon (even one out on the desktop).
- A bound dropped on the top or bottom edge of the screen folds up into its title bar with an animation instead of jumping.
- Bounds Recovery (`bounds-recover.exe`, in the install folder and on the Start menu) puts every icon back where it was before Bounds took it, for when Bounds and its watchdog could not.
- Icons that Bounds draws keep their own transparency, and item names get a soft black drop shadow, about as dark as the ones Windows gives desktop icons.
- The icon under the pointer gets a light highlight (a lighter version of the selection), and item names keep their drop shadow on hovered and selected icons.
- Fixed: a rolled-up bound could not be made taller or shorter while it was open, because its edges did not respond; they do now (a drop-down at the top of the screen included, where the edge to grab is the bottom of its label).
- A rolled-up bound that is open under the pointer snaps its whole bottom edge to the bottom of the screen when you move it there, and then rests on the bottom (the bar against the taskbar).
- Fixed: a bound resting on the bottom of the screen that popped up came back popping down after Bounds restarted, if it was saved while open; a rolled-up bound is now always saved where its bar rests.
- A new built-in theme, Crystal 7: translucent blue glass with a thin dark edge.
- Simple Theme Editor: a page of its own for making a whole look from one colour, with Hue, Saturation, Brightness and Opacity sliders, the quick swatches, a colour code and an optional graphical picker. What it makes is an unsaved theme with a live preview until you press Save; nothing is saved or applied behind your back. The Colour Slates group is gone from the theme library (your own themes are under Custom).
- The Theme editor's colour fields have the same optional graphical picker, and a colour code typed into one now moves its sliders to match.
- Tab style and Titlebars have their own page (Tabs and titlebars), which declutters Personalization.
- Right-click menus and the Create menu can follow Windows' dark mode (Settings: Follow Windows, Light or Dark).
- Right-click a bound for Create new tab (it used to say New bound here and made a separate bound).
- Fixed: the update check could not read GitHub's reply, so it never offered an update; it also now looks six seconds after Bounds starts instead of ninety.
- Fixed: a rolled-up bound that opens under the pointer showed no title bar when title bars were set to On mouseover or Never, so there was nothing to grab; it shows its title bar while open.
- Fixed: a bound whose title bar ends up off the screen or behind the taskbar (rolled there, or left there by a change of resolution) is brought back just far enough to be grabbed.
- Fixed: after a change of resolution and back, bounds could land away from where they were; the layout for each resolution is now kept exactly while the change happens.
- Fixed: icons in a bound a little taller than one row moved up and down as the bound opened or was resized; they now glide.
- The desktop's icon list stops painting while Bounds moves icons, so nothing flashes if Explorer puts one back in view.
- Bounds themes are saved, exported and imported as `.btheme` files, so they no longer look like Windows themes; older `.theme` files are renamed the first time they are read.
- Settings has Reset the theme library (deletes the themes you made, imported or saved; built-in ones stay) and Reset all settings (bounds, themes and layouts are kept), each asking first.
- Fixed: moving an icon on the desktop could flash the icons that are inside bounds onto the desktop for a moment. Bounds keeps Explorer's own auto-arrange off while it runs, snaps the icons you move to the grid itself (sliding them into place, as it does when it moves an icon in a bound), and puts anything Explorer moved of Bounds' straight back.
- Fixed: renaming a tab put the text box in the middle of the title bar; it now goes over the tab itself.
- A bound at the top of the screen keeps its title bar's dividing line, and the active flat tab's underline, on the side that faces the body, so they follow the title bar to the bottom.

## 0.2.0
- Where the desktop allows it (newer Windows 11), Windows draws the icons inside bounds, so they keep its own names, sizes, selection boxes and renaming; scroll them with the mouse wheel and drag them in, out and around. On Windows 10 and older Windows 11, Bounds draws the icons itself, as before.
  <br><img src="assets/demos/fill.gif" width="520" alt="Dragging icons into a bound, drawn by Windows with its own names and selection boxes.">
- Icons you put in bounds are also placed at matching spots on the real desktop, so they sit roughly in the right place even when Bounds is not running.
- Drag tabs to rearrange them, and drag icons to rearrange them inside a bound.
  <br><img src="assets/demos/tabs.gif" width="520" alt="Dropping one bound on another to make tabs, which can then be dragged into a new order.">
- Select icons on the desktop, drag across empty space and choose Create Bound with Selected Items to put them in a new bound.
  <br><img src="assets/demos/create.gif" width="520" alt="Dragging across the desktop and choosing Create Bound Here.">
- Folder portals are now called Folder links, and the folder is chosen with the standard Windows folder picker.
  <br><img src="assets/demos/portal.gif" width="520" alt="A folder link opening a folder in place.">
- The Create menu (Create Bound Here, Create Folder Link Here, or Create Bound with Selected Items when icons are selected) is a light, native-looking menu with small icons beside the pointer; it and its purple rectangle stay fully shown within about a centimetre, fade as the pointer moves away, and are gone by about two inches, for good.
  <br><img src="docs/images/create-menu.png" width="560" alt="The purple rectangle left by a drag, and the Create menu beside the pointer.">
- The Personalization page files themes in dropdowns: Built-In, Colour Slates, Custom and Imported. A theme you make with New theme or Duplicate is called Unsaved Theme and is only kept once you press Save.
  <br><img src="docs/images/theme-groups.png" width="560" alt="The theme library in its Built-In, Colour Slates, Custom and Imported dropdowns.">
- A bound resting against the top of the screen rolls itself up like one on the taskbar, opens downwards as the pointer comes and carries its title bar at the bottom; set to stay open it keeps that title bar too. A theme's decorative top hangs upside down from the bottom then, or stays as it is, or uses a picture of its own for that position (a choice in the theme editor).
  <br><img src="assets/demos/dropdown.gif" width="520" alt="A bound put against the top of the screen rolling up, then dropping down with its label at the bottom.">
- Tab style (Menu Only, Flat, Segmented or Rounded) and Titlebars (Always visible, On mouseover or Never) can be chosen on the Personalization page, with a picture of each.
  <br><img src="assets/demos/tab-styles.gif" width="520" alt="One tabbed bound switching between the four tab styles.">
  <br><img src="docs/images/tab-styles.png" width="560" alt="The four tab styles side by side.">
- Title bars that are hidden pop up from behind the bound when the pointer comes; with Never, hold Alt and drag to move a bound.
  <br><img src="assets/demos/titlebar.gif" width="520" alt="A title bar hidden until the pointer comes, then popping up from behind the bound.">
  <br><img src="docs/images/title-bar.png" width="560" alt="A hidden title bar, and the same bound with it popped up.">
- With the title bar hidden, the top edge of the inside of a bound is a place to grab it, and right-clicking it opens the bound's menu. A bound that rolls up, or a drop-down kept open, always shows its title bar.
- The tab styles are drawn so they line up and read clearly.
- One colour sets a bound's whole look: pick it with the visual colour picker (with an opacity slider to let the desktop show through) or a swatch on the Personalization page for all bounds, or from a bound's menu for just that one.
  <br><img src="assets/demos/colours.gif" width="520" alt="One bound changing its whole look as each colour is picked.">
  <br><img src="docs/images/quick-colours.png" width="560" alt="The same bound in six quick colours.">
  <br><img src="docs/images/colour-picker.png" width="560" alt="The colour picker: a square for saturation and brightness, hue and opacity bars, and the colour code.">
- Every built-in skin uses Segoe UI Variable Display Semibold at 12 pt (Segoe UI Semibold where that font is missing), with a slightly taller title bar to suit it.
  <br><img src="assets/demos/themes.gif" width="520" alt="A bound switching between built-in skins, all with the same title font.">
- The theme editor can search your fonts and shows each one in its own typeface.
  <br><img src="docs/images/editor.png" width="560" alt="The theme editor with the font list open, each font shown in its own typeface.">
- Bounds can be any size in icon cells, to one decimal place, and snap to whole cells when they come close (hold Alt to skip the snap). The shortest is 0.75 of an icon, and a single row sits in the middle of the bound. A small readout beside the pointer shows the size while you resize ("2 x 5" from a corner, one number from a side).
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
- Fixed: on some Windows 10 setups bounds were created but never appeared; Bounds now tests where the desktop icons live and draws the bounds there.
- Fixed: the Remove button in settings did nothing for a bound that was not showing; it now always removes it.
- Fixed: outlines were not drawn all the way round a bound whose title bar is hidden or shown on mouseover.
- Fixed: the Garden and Burnout skins had no menu or close buttons, not even on hover; they now show when the pointer is over the bound.
- Fixed: Apply to all in the theme editor made a copy of the theme every time; it now applies the theme as it is and saves only when you have changed something.
- Fixed: on some Windows 10 setups the menu and close buttons (and a title bar shown on mouseover) stayed on screen after the pointer left a bound.
- Troubleshooting: running `bounds.exe --diagnose` writes `diagnose.txt` (in the Bounds data folder) describing the desktop windows and where a bound can be drawn, and opens it in Notepad. Diagnostics mode now also writes a log.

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

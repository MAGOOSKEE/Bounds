# Icons

These icons are from Google's **Material Symbols** (outlined, 24 px), taken from
https://github.com/google/material-design-icons and licensed under the **Apache License 2.0**
(see `LICENSE-APACHE-2.0.txt`).

`widget`, `clock`, `calendar`, `note`, `system`, `custom`, `store`, `home`, `sort`, `rollup`, `tabs`, `hide`, `unlock`,
`minus`, `search`, `down`, `browse` and `layouts` were drawn for Bounds and are under its own licence.
So was everything in `widgets`: the icons that widgets and their scripts can draw. Their lines are 2 wide with round
ends, on 24 x 24, and what is red takes the second colour. A new file there is enough for a new icon.

`build.rs` turns them into outlines at build time (`resvg` is a build-dependency only), which `src/icons.rs` fills at
the size they are shown in, so no SVG engine ships in the app. To add one for the desktop, put its SVG here, add its
name to `ICONS` in `build.rs`, and expose it in `src/icons.rs`. The settings window takes its icons from here directly.

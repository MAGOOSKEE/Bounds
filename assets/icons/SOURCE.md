# Icons

These icons are from Google's **Material Symbols** (outlined, 24 px), taken from
https://github.com/google/material-design-icons and licensed under the **Apache License 2.0**
(see `LICENSE-APACHE-2.0.txt`).

`widget`, `clock`, `calendar`, `note`, `system`, `custom`, `store`, `home`, `sort`, `rollup`, `tabs`, `hide`, `unlock`,
`minus`, `search`, `down`, `browse` and `layouts` were drawn for Bounds and are under its own licence.

`build.rs` rasterises them to small alpha masks at build time (`resvg` is a build-dependency
only), so no SVG engine ships in the app. To add an icon, put its SVG here, add its name to
`ICONS` in `build.rs`, and expose it in `src/icons.rs`.

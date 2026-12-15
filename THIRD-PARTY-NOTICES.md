# Third-party notices

Bounds is under the [PolyForm Noncommercial License 1.0.0](LICENSE). It includes the work below, each under its own
licence.

## Settings window toolkit: Slint

The settings window is built with [Slint](https://slint.dev), used under the Slint Royalty-free Desktop, Mobile, and
Web Applications License, version 2.0. The attribution it asks for is in the window under **Credits**.

## Icons: Material Symbols

The small icons on fences and in the settings window are Google's
[Material Symbols](https://github.com/google/material-design-icons), under the Apache License 2.0
(`assets/icons/LICENSE-APACHE-2.0.txt`).

## Typeface: Lexend

Copyright 2019 The Lexend Project Authors (https://github.com/googlefonts/lexend). Licensed under the SIL Open Font
License, version 1.1; the full text is in `assets/fonts/OFL.txt`.

## Rust libraries

Each library keeps its own copyright and licence; the source of every version is on https://crates.io.

| Library | Used for | Licence |
| --- | --- | --- |
| [windows](https://github.com/microsoft/windows-rs) | Windows API bindings | MIT OR Apache-2.0 |
| [slint](https://slint.dev) | Settings window | see above |
| [resvg](https://github.com/linebender/resvg) | Rendering icons while building (not shipped) | MPL-2.0 |
| [png](https://github.com/image-rs/image-png) | Writing the program icon while building (not shipped) | MIT OR Apache-2.0 |
| [embed-resource](https://github.com/nabijaczleweli/rust-embed-resource) | Embedding the icon while building (not shipped) | MIT |

Run `cargo license` (or `cargo tree`) for the complete, current list of transitive dependencies.

Windows and File Explorer are trademarks of Microsoft. Bounds is an independent project and is not affiliated with
or endorsed by Microsoft.

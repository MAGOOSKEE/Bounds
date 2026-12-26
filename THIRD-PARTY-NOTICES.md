# Third-party notices

Bounds is under the [GNU General Public License 3.0](LICENSE). It includes the work below, each under its own
licence.

## Settings window toolkit: Slint

The settings window is built with [Slint](https://slint.dev), copyright SixtyFPS GmbH. Slint is offered under a choice
of licences; Bounds uses it under the GNU General Public License 3.0, the same as its own ([LICENSE](LICENSE)).

## Icons: Material Symbols

The small icons on bounds and in the settings window are Google's
[Material Symbols](https://github.com/google/material-design-icons), under the Apache License 2.0
(`assets/icons/LICENSE-APACHE-2.0.txt`).

## Typeface: Lexend

Copyright 2019 The Lexend Project Authors (https://github.com/googlefonts/lexend). Licensed under the SIL Open Font
License, version 1.1; the full text is in `assets/fonts/OFL.txt`.

## Script language: Lua

Custom widgets are written in [Lua](https://www.lua.org) 5.4.8, copyright 1994-2025 Lua.org, PUC-Rio, under the MIT
licence (the text is at the end of `vendor/lua/lua.h`). Its parts for files, programs and loading other code are left
out.

## Rust libraries

Each library keeps its own copyright and licence; the source of every version is on https://crates.io.

| Library | Used for | Licence |
| --- | --- | --- |
| [windows](https://github.com/microsoft/windows-rs) | Windows API bindings | MIT OR Apache-2.0 |
| [slint](https://slint.dev) | Settings window | see above |
| [miniz_oxide](https://github.com/Frommi/miniz_oxide) | Packing and unpacking widget files | MIT OR Zlib OR Apache-2.0 |
| [resvg](https://github.com/linebender/resvg) | Rendering icons while building (not shipped) | MPL-2.0 |
| [png](https://github.com/image-rs/image-png) | Writing the program icon while building (not shipped) | MIT OR Apache-2.0 |
| [embed-resource](https://github.com/nabijaczleweli/rust-embed-resource) | Embedding the icon while building (not shipped) | MIT |

Run `cargo license` (or `cargo tree`) for the complete, current list of transitive dependencies.

Windows and File Explorer are trademarks of Microsoft. Bounds is an independent project and is not affiliated with
or endorsed by Microsoft.

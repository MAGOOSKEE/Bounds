# Lua 5.4.8

The parts of [Lua](https://www.lua.org) that run the scripts of custom widgets, unchanged. Lua is copyright 1994-2025
Lua.org, PUC-Rio, under the MIT licence (at the end of `lua.h`).

Left out on purpose: `liolib.c` (files), `loslib.c` (programs and the system), `loadlib.c` (loading other code),
`ldblib.c` and `lcorolib.c`. A widget's script cannot use what is not in the program. `src/script/glue.c` starts Lua and
puts limits on it, and `src/script/strings.c` builds `lstrlib.c` so that a search in a text can be stopped too.

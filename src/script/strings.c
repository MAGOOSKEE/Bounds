/* Lua's text functions, counted. Lua can stop a script between two of its instructions, but one search such as
   ("a"):rep(9999):find(".-.-.-.-b") is a single instruction and would take years. So each step of a search, and each
   piece copied or compared, passes bounds_script_tick, which stops the script when its time is up. */
#define LUA_LIB
#include "lprefix.h"
#include <string.h>
#include "lua.h"
#include "lauxlib.h"

void bounds_script_tick(void);

static int counted_memcmp(const void *a, const void *b, size_t n) {
    bounds_script_tick();
    return memcmp(a, b, n);
}

static void *counted_memcpy(void *to, const void *from, size_t n) {
    bounds_script_tick();
    return memcpy(to, from, n);
}

#undef l_unlikely
#define l_unlikely(x) (bounds_script_tick(), (x))
#define memcmp counted_memcmp
#define memcpy counted_memcpy
#include "lstrlib.c"

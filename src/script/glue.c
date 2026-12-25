/* Runs the script of a widget, within limits: memory, and the time one call may take.
   Everything that can fail inside Lua happens in here, because Lua leaves a function that failed by jumping out of it,
   and that must never jump over Rust code. Rust hands over plain values and gets plain values back. */
#include <stdlib.h>
#include <string.h>
#include <windows.h>
#include "lua.h"
#include "lauxlib.h"
#include "lualib.h"

enum { IS_NIL, IS_BOOL, IS_NUMBER, IS_TEXT };
enum { MOST_VALUES = 24 };

typedef struct {
    int kind;
    double number;
    const char *text;
    size_t len;
} Value;

typedef struct Script {
    lua_State *L;
    size_t used, limit;
    LONGLONG began, wall; /* when this call began, and how long it may take, by the PC's clock */
    ULONGLONG cpu;        /* the time this thread had worked by then */
    ULONGLONG most_cpu;
    int over;
    void *ctx;
    int line; /* where the last error was (0: not known) */
    size_t error_len;
    char error[400];
} Script;

/* In Rust: does what a function of the script asks for. Returns how many values it put in `out`, or -1 for an error,
   whose text is then the first of them. */
int bounds_script_host(void *ctx, const Value *args, int n, Value *out, int room);

/* The script that is running. (Widgets are only ever drawn by one thread.) */
static __declspec(thread) Script *running;
static __declspec(thread) unsigned ticks;

static void *memory(void *ud, void *p, size_t old, size_t size) {
    Script *s = ud;
    void *q;
    if (p == NULL) old = 0;
    if (size == 0) {
        free(p);
        s->used -= old;
        return NULL;
    }
    if (size > old && s->used - old + size > s->limit) return NULL;
    q = realloc(p, size);
    if (q != NULL) s->used = s->used - old + size;
    return q;
}

static ULONGLONG worked(void) {
    FILETIME a, b, kernel, user;
    if (!GetThreadTimes(GetCurrentThread(), &a, &b, &kernel, &user)) return 0;
    return (((ULONGLONG)kernel.dwHighDateTime << 32) | kernel.dwLowDateTime) + (((ULONGLONG)user.dwHighDateTime << 32) | user.dwLowDateTime);
}

static int is_over(Script *s) {
    LARGE_INTEGER now;
    if (s->over) return 1;
    QueryPerformanceCounter(&now);
    /* (On a busy PC a script may have waited rather than worked: then it may go on.) */
    if (now.QuadPart - s->began > s->wall && worked() - s->cpu >= s->most_cpu) s->over = 1;
    return s->over;
}

static void stop(lua_State *L);

static void hook(lua_State *L, lua_Debug *ar) {
    (void)ar;
    if (running != NULL && is_over(running)) stop(L);
}

/* From here on every single instruction ends the script, so that it cannot catch the error and go on. */
static void stop(lua_State *L) {
    lua_sethook(L, hook, LUA_MASKCOUNT, 1);
    luaL_error(L, "This takes too long");
}

void bounds_script_tick(void) {
    if ((++ticks & 63) == 0 && running != NULL && is_over(running)) stop(running->L);
}

/* host("name", ...): what the functions in prelude.lua are made of. */
static int host(lua_State *L) {
    Value in[MOST_VALUES], out[MOST_VALUES];
    int i, n = lua_gettop(L);
    if (n > MOST_VALUES) return luaL_error(L, "Too many values");
    for (i = 0; i < n; i++) {
        in[i].kind = IS_NIL;
        in[i].number = 0;
        in[i].text = "";
        in[i].len = 0;
        switch (lua_type(L, i + 1)) {
        case LUA_TBOOLEAN: in[i].kind = IS_BOOL; in[i].number = lua_toboolean(L, i + 1); break;
        case LUA_TNUMBER: in[i].kind = IS_NUMBER; in[i].number = lua_tonumber(L, i + 1); break;
        case LUA_TSTRING: in[i].kind = IS_TEXT; in[i].text = lua_tolstring(L, i + 1, &in[i].len); break;
        case LUA_TNIL: case LUA_TNONE: break;
        default: return luaL_error(L, "A %s cannot be used here", luaL_typename(L, i + 1));
        }
    }
    n = bounds_script_host(running->ctx, in, n, out, MOST_VALUES);
    if (n < 0) {
        lua_pushlstring(L, out[0].text, out[0].len);
        return lua_error(L);
    }
    luaL_checkstack(L, n, NULL);
    for (i = 0; i < n; i++) {
        switch (out[i].kind) {
        case IS_BOOL: lua_pushboolean(L, out[i].number != 0); break;
        case IS_NUMBER:
            if (out[i].number == (double)(lua_Integer)out[i].number) lua_pushinteger(L, (lua_Integer)out[i].number);
            else lua_pushnumber(L, out[i].number);
            break;
        case IS_TEXT: lua_pushlstring(L, out[i].text, out[i].len); break;
        default: lua_pushnil(L);
        }
    }
    return n;
}

/* Note an error: its text without the place Lua puts before it, and the line of the widget's own script. */
static int note(lua_State *L) {
    Script *s = running;
    const char *t = lua_type(L, 1) == LUA_TSTRING ? lua_tostring(L, 1) : "The script stopped with an error";
    const char *names[] = {"widget:", "bounds:"};
    lua_Debug ar;
    int i;
    s->line = 0;
    for (i = 0; i < 2; i++) {
        if (strncmp(t, names[i], 7) == 0) {
            char *end;
            long line = strtol(t + 7, &end, 10);
            if (*end == ':') {
                if (i == 0) s->line = (int)line;
                t = end + 1;
                while (*t == ' ') t++;
            }
        }
    }
    for (i = 0; lua_getstack(L, i, &ar); i++) {
        lua_getinfo(L, "Sl", &ar);
        if (ar.currentline > 0 && strcmp(ar.source, "=widget") == 0) {
            s->line = ar.currentline;
            break;
        }
    }
    s->error_len = strlen(t);
    if (s->error_len > sizeof s->error) s->error_len = sizeof s->error;
    memcpy(s->error, t, s->error_len);
    return 0;
}

typedef struct {
    const char *name, *text;
    size_t len;
    const Value *args;
    int n, missing;
} Job;

static int open_up(lua_State *L) {
    static const char *const gone[] = {"dofile", "loadfile", "load", "collectgarbage", "warn", "print", "setmetatable", "getmetatable", "rawset", NULL};
    Job *j = lua_touserdata(L, 1);
    int i;
    luaL_requiref(L, "_G", luaopen_base, 1);
    luaL_requiref(L, "math", luaopen_math, 1);
    luaL_requiref(L, "string", luaopen_string, 1);
    luaL_requiref(L, "table", luaopen_table, 1);
    lua_pushnil(L);
    lua_setfield(L, -2, "move"); /* (the only one that could go on for ever) */
    luaL_requiref(L, "utf8", luaopen_utf8, 1);
    if (luaL_loadbufferx(L, j->text, j->len, "=bounds", "t") != LUA_OK) return lua_error(L);
    lua_pushcfunction(L, host);
    lua_call(L, 1, 0);
    for (i = 0; gone[i] != NULL; i++) {
        /* (prelude.lua brings its own `print`.) */
        if (strcmp(gone[i], "print") == 0) continue;
        lua_pushnil(L);
        lua_setglobal(L, gone[i]);
    }
    return 0;
}

static int run_text(lua_State *L) {
    Job *j = lua_touserdata(L, 1);
    if (luaL_loadbufferx(L, j->text, j->len, "=widget", "t") != LUA_OK) return lua_error(L);
    lua_call(L, 0, 0);
    return 0;
}

static int run_function(lua_State *L) {
    Job *j = lua_touserdata(L, 1);
    int i;
    if (lua_getglobal(L, j->name) != LUA_TFUNCTION) {
        j->missing = 1;
        return 0;
    }
    if (j->n < 0) return 0; /* (only asked whether there is one) */
    for (i = 0; i < j->n; i++) {
        if (j->args[i].kind == IS_TEXT) lua_pushlstring(L, j->args[i].text, j->args[i].len);
        else lua_pushnumber(L, j->args[i].number);
    }
    lua_call(L, j->n, 0);
    return 0;
}

/* 0: done, 1: it failed (see bounds_script_error), 2: the script has no such function. */
static int protect(Script *s, lua_CFunction what, Job *j, void *ctx, unsigned ms) {
    LARGE_INTEGER now, per_second;
    Script *before = running;
    int r;
    QueryPerformanceFrequency(&per_second);
    QueryPerformanceCounter(&now);
    s->began = now.QuadPart;
    s->wall = per_second.QuadPart * ms / 1000;
    s->cpu = worked();
    s->most_cpu = (ULONGLONG)ms * 5000; /* half of it, in units of 100 ns: the thread's own clock is a coarse one */
    s->over = 0;
    s->ctx = ctx;
    s->line = 0;
    s->error_len = 0;
    running = s;
    lua_settop(s->L, 0);
    lua_sethook(s->L, hook, LUA_MASKCOUNT, 100);
    lua_pushcfunction(s->L, note);
    lua_pushcfunction(s->L, what);
    lua_pushlightuserdata(s->L, j);
    r = lua_pcall(s->L, 1, 0, 1);
    if (r != LUA_OK && s->error_len == 0) {
        const char *t = r == LUA_ERRMEM ? "This needs too much memory" : "The script stopped with an error";
        s->error_len = strlen(t);
        memcpy(s->error, t, s->error_len);
    }
    lua_settop(s->L, 0);
    s->ctx = NULL;
    running = before;
    return r != LUA_OK ? 1 : j->missing ? 2 : 0;
}

void bounds_script_close(Script *s) {
    if (s->L != NULL) lua_close(s->L);
    free(s);
}

Script *bounds_script_new(const char *prelude, size_t len, size_t limit) {
    Job j = {0};
    Script *s = calloc(1, sizeof *s);
    if (s == NULL) return NULL;
    s->limit = limit;
    s->L = lua_newstate(memory, s);
    j.text = prelude;
    j.len = len;
    if (s->L == NULL || protect(s, open_up, &j, NULL, 1000) != 0) {
        bounds_script_close(s);
        return NULL;
    }
    return s;
}

int bounds_script_load(Script *s, const char *text, size_t len, void *ctx, unsigned ms) {
    Job j = {0};
    j.text = text;
    j.len = len;
    return protect(s, run_text, &j, ctx, ms);
}

int bounds_script_call(Script *s, const char *name, const Value *args, int n, void *ctx, unsigned ms) {
    Job j = {0};
    j.name = name;
    j.args = args;
    j.n = n;
    return protect(s, run_function, &j, ctx, ms);
}

const char *bounds_script_error(const Script *s, size_t *len, int *line) {
    *len = s->error_len;
    *line = s->line;
    return s->error;
}

-- What the script of a widget can use besides Lua's own math, string, table and utf8. `host` is Bounds itself; it
-- checks what it is given, and does nothing the user has not allowed. Described in the wiki, on widget-reference.html.
local host = ...
local type, pairs, tostring, tonumber, error, pcall, select = type, pairs, tostring, tonumber, error, pcall, select
local find, sub, concat, utf8char, gmatch = string.find, string.sub, table.concat, utf8.char, string.gmatch

-- The options at the end of a call, with a clear word about a misspelt one. `known` has every option's name.
local function options(o, known)
  if o == nil then return known end
  if type(o) ~= "table" then error("Options go in curly brackets, like { size = 20 }", 0) end
  for k in pairs(o) do
    if known[k] == nil then error("There is no option called " .. tostring(k) .. " here", 0) end
  end
  return o
end
local function names(...)
  local t = {}
  for i = 1, select("#", ...) do t[select(i, ...)] = false end
  return t
end
local TEXT = names("size", "bold", "color", "colour", "align", "middle", "fit", "cut")
local SHAPE = names("color", "colour", "round", "edge")
local LINE = names("color", "colour", "thick")
local RING = names("color", "colour", "thick", "from", "to")
local BAR = names("color", "colour", "back")
local ICON = names("color", "colour", "second", "align", "middle")
local FILL = names("color", "colour")
local PICTURE = names("fill", "round", "turn", "opacity")
local EVERY = names("every")
local function color(o) return o.color or o.colour or nil end

width, height = 0, 0

-- Drawing.
function text(s, x, y, o)
  o = options(o, TEXT)
  local w = host("text", tostring(s), x, y, o.size or nil, o.bold or nil, color(o), o.align or nil, o.middle or nil, o.fit or nil, o.cut or nil)
  return w
end
function text_width(s, o)
  o = options(o, TEXT)
  local w = host("text_width", tostring(s), o.size or nil, o.bold or nil)
  return w
end
-- Long words in lines that are no wider than `room`.
function wrap(s, room, o)
  local lines, line = {}, nil
  for word in gmatch(tostring(s), "[^ \n]+") do
    local longer = line and line .. " " .. word or word
    if line and text_width(longer, o) > room then
      lines[#lines + 1], line = line, word
    else
      line = longer
    end
  end
  lines[#lines + 1] = line
  return lines
end
function rect(x, y, w, h, o)
  o = options(o, SHAPE)
  host("rect", x, y, w, h, o.round or nil, color(o), o.edge or nil)
end
function circle(x, y, r, o)
  o = options(o, SHAPE)
  host("circle", x, y, r, color(o), o.edge or nil)
end
function ring(x, y, r, o)
  o = options(o, RING)
  host("ring", x, y, r, o.thick or nil, o.from or nil, o.to or nil, color(o))
end
function line(x1, y1, x2, y2, o)
  o = options(o, LINE)
  host("line", x1, y1, x2, y2, o.thick or nil, color(o))
end
function icon(name, x, y, size, o)
  if type(size) == "table" then size, o = nil, size end
  size = size or 24
  o = options(o, ICON)
  if type(size) == "number" and type(x) == "number" and type(y) == "number" then
    if o.align == "right" then x = x - size
    elseif o.align == "center" or o.align == "centre" then x = x - size / 2 end
    if o.middle then y = y - size / 2 end
  end
  host("icon", tostring(name), x, y, size, color(o), o.second or nil)
end
function shape(corners, o)
  o = options(o, FILL)
  if type(corners) ~= "table" then error("shape is written shape({ x1, y1, x2, y2, x3, y3 })", 0) end
  local ok, places = pcall(concat, corners, " ")
  host("shape", ok and places or "?", color(o))
end
function bar(x, y, w, h, percent, o)
  o = options(o, BAR)
  host("bar", x, y, w, h, percent, color(o), o.back or nil)
end

-- The widget's own pictures and texts.
function picture(name, x, y, w, h, o)
  if type(x) == "table" then x, o = nil, x
  elseif type(w) == "table" then w, o = nil, w
  elseif type(h) == "table" then h, o = nil, h end
  o = options(o, PICTURE)
  local pw, ph = host("picture", tostring(name), x, y, w, h, o.fill or nil, o.round or nil, o.turn or nil, o.opacity or nil)
  return pw, ph
end
function picture_size(name)
  local w, h = host("picture_size", tostring(name))
  return w, h
end
function pictures()
  local all = {}
  for name in gmatch(host("pictures"), "[^\n]+") do all[#all + 1] = name end
  return all
end
function included(name)
  local s, problem = host("included", tostring(name))
  return s, problem
end

-- The lines of ruled paper, if the theme has them.
function paper()
  local first, apart = host("paper")
  return first, apart
end

-- What is known.
function now(zone)
  local t = {}
  t.year, t.month, t.day, t.hour, t.minute, t.second, t.weekday, t.yearday = host("now", zone)
  return t.year and t or nil
end
function days(year, month, day)
  local n = host("days", year, month, day)
  return n
end
function seconds()
  local n = host("seconds")
  return n
end
function time_text(t)
  if t ~= nil and (type(t) ~= "table" or not t.hour) then error("time_text takes a time from now(), or { hour = 17, minute = 21 }", 0) end
  local s = host("time_text", t and t.hour, t and t.minute)
  return s
end
function date_text(format, day)
  local s = host("date_text", format, day)
  return s
end
function system()
  local t = {}
  t.cpu, t.memory, t.memory_used, t.memory_total, t.disk, t.disk_free, t.disk_total, t.battery, t.charging, t.uptime = host("system")
  return t
end

function network()
  local t = {}
  t.down, t.up = host("network")
  return t
end

-- What the widget keeps, also after a restart.
function remember(key, value) host("remember", tostring(key), value) end
function recall(key, default)
  local v = host("recall", tostring(key))
  if v == nil then return default end
  return v
end

-- What the user turned on or off in the menu ("-- option: ..." at the top of the script).
function option(name)
  local on = host("option", name)
  return on
end

-- What it has to ask for ("-- needs: ..." at the top of the script).
function allowed()
  local yes = host("allowed")
  return yes
end
function fetch(url, o)
  local s, problem = host("fetch", url, options(o, EVERY).every or nil)
  return s, problem
end
function run(command, o)
  local s, problem = host("run", command, options(o, EVERY).every or nil)
  return s, problem
end
function read(path)
  local s, problem = host("read", path)
  return s, problem
end
function write(path, s)
  local ok, problem = host("write", path, tostring(s))
  return ok, problem
end
function open(what)
  local ok, problem = host("open", what)
  return ok, problem
end
function playing()
  local t = {}
  t.title, t.artist, t.album, t.on, t.can_back, t.can_pause, t.can_next, t.cover, t.position, t.length = host("playing")
  if t.title then return t end
  return nil, t.artist
end
function player(what)
  local ok, problem = host("player", what)
  return ok, problem
end

function print(...)
  local t = {}
  for i = 1, select("#", ...) do t[i] = tostring((select(i, ...))) end
  host("print", concat(t, "  "))
end

-- JSON, the form most websites answer in, as a table. nil and the reason if it is none.
local ESCAPES = { b = "\b", f = "\f", n = "\n", r = "\r", t = "\t", ['"'] = '"', ["\\"] = "\\", ["/"] = "/" }
function json(s)
  if type(s) ~= "string" then return nil, "There is no text to read" end
  local at, value = 1, nil
  local function fail() error("This is not JSON (at letter " .. at .. ")", 0) end
  local function skip() at = find(s, "[^ \t\r\n]", at) or #s + 1 end
  local function words()
    local out = {}
    at = at + 1
    while true do
      local e = find(s, '["\\]', at) or fail()
      out[#out + 1] = sub(s, at, e - 1)
      at = e + 1
      if sub(s, e, e) == '"' then return concat(out) end
      local c = sub(s, at, at)
      if c == "u" then
        local n = tonumber(sub(s, at + 1, at + 4), 16) or fail()
        at = at + 5
        if n >= 0xD800 and n < 0xDC00 and sub(s, at, at + 1) == "\\u" then
          local low = tonumber(sub(s, at + 2, at + 5), 16) or fail()
          n = 0x10000 + (n - 0xD800) * 0x400 + (low - 0xDC00)
          at = at + 6
        end
        if n < 0 or n > 0x10FFFF then fail() end
        out[#out + 1] = utf8char(n)
      else
        out[#out + 1] = ESCAPES[c] or fail()
        at = at + 1
      end
    end
  end
  function value(depth)
    if depth > 60 then fail() end
    skip()
    local c = sub(s, at, at)
    if c == '"' then
      local w = words()
      return w
    elseif c == "{" or c == "[" then
      local t, i, close = {}, 0, c == "{" and "}" or "]"
      at = at + 1
      skip()
      if sub(s, at, at) == close then at = at + 1 return t end
      while true do
        i = i + 1
        local key = i
        if c == "{" then
          skip()
          if sub(s, at, at) ~= '"' then fail() end
          key = words()
          skip()
          if sub(s, at, at) ~= ":" then fail() end
          at = at + 1
        end
        t[key] = value(depth + 1)
        skip()
        local d = sub(s, at, at)
        at = at + 1
        if d == close then return t end
        if d ~= "," then at = at - 1 fail() end
      end
    end
    local _, e = find(s, "^[%w%.%+%-]+", at)
    local w = e and sub(s, at, e) or fail()
    at = e + 1
    if w == "true" then return true elseif w == "false" then return false elseif w == "null" then return nil end
    return tonumber(w) or fail()
  end
  local ok, result = pcall(function()
    local v = value(1)
    skip()
    if at <= #s then fail() end
    return v
  end)
  if ok then return result end
  return nil, result
end

-- Called by Bounds.
function bounds_draw(w, h)
  width, height = w, h
  if type(draw) ~= "function" then error("The script has no function called draw", 0) end
  draw()
end
function bounds_click(x, y)
  if type(click) == "function" then click(x, y) end
end

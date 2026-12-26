-- name: Now Playing on Vinyl
-- icon: music
-- by: Bounds
-- about: The song that is playing, as a record with its cover. The arm moves inwards until the song ends.
-- size: 430 x 230
-- every: 1 second
-- needs: playing

local NAMES = { "back", "pause", "next" }
local buttons = {} -- where they are: { x, y, half their size, what they do }

local function clock(s)
  s = math.floor(s)
  if s >= 3600 then return string.format("%d:%02d:%02d", s // 3600, s // 60 % 60, s % 60) end
  return string.format("%d:%02d", s // 60, s % 60)
end

-- A slice of the record, where the light falls on it. Angles in degrees, clockwise from the top.
local function shine(x, y, r, from, to, color)
  local corners = { x, y }
  for i = 0, 6 do
    local a = math.rad(from + (to - from) * i / 6)
    corners[#corners + 1] = x + r * math.sin(a)
    corners[#corners + 1] = y - r * math.cos(a)
  end
  shape(corners, { color = color })
end

local function record(x, y, r, song)
  circle(x, y, r, { color = "#17181B", edge = "#3B3D43" })
  for _, a in ipairs({ 38, 218 }) do
    shine(x, y, r * 0.97, a - 21, a + 21, "#1F2024")
    shine(x, y, r * 0.97, a - 14, a + 14, "#292B30")
    shine(x, y, r * 0.97, a - 7, a + 7, "#363940")
  end
  if r > 30 then
    for i = 1, 5 do ring(x, y, r * (0.95 - i * 0.068), { thick = 0.7, color = "#0E0F11" }) end
  end
  local label = r * 0.54
  circle(x, y, label + math.max(r * 0.02, 1), { color = "#0E0F11" })
  if song and song.cover then
    picture(song.cover, x - label, y - label, label * 2, label * 2, { fill = true, round = label })
  else
    circle(x, y, label, { color = "accent" })
    icon("music", x, y - label * 0.52, label * 0.72, { align = "center", middle = true, color = "white", second = "white" })
  end
  circle(x, y, math.max(r * 0.035, 1.5), { color = "#17181B", edge = "#8A8D94" })
end

-- The arm stands on the groove the song has come to, or beside the record. `part`: how much of the song is over.
local function arm(x, y, r, part)
  local px, py = x + r * 1.13, y - r * 0.8
  local far, long = math.sqrt((px - x) ^ 2 + (py - y) ^ 2), r * 1.22
  local at = part and r * (0.94 - 0.34 * part) or r * 1.12
  local middle = math.atan(y - py, x - px)
  local a = middle - math.acos((far * far + long * long - at * at) / (2 * far * long))
  local tx, ty = px + long * math.cos(a), py + long * math.sin(a)
  local thick = math.max(r * 0.035, 1.5)
  circle(px, py, r * 0.12, { color = "#6E727A" })
  local hx, hy = tx - r * 0.13 * math.cos(a), ty - r * 0.13 * math.sin(a)
  -- (A darker line round it, or it could not be seen beside the record on a light theme.)
  line(px, py, tx, ty, { thick = thick + 1.6, color = "#6E727A" })
  line(hx, hy, tx, ty, { thick = thick * 2.4 + 1.6, color = "#6E727A" })
  line(px, py, tx, ty, { thick = thick, color = "#D5D8DD" })
  line(hx, hy, tx, ty, { thick = thick * 2.4, color = "#F0F1F4" })
  circle(px, py, r * 0.055, { color = "#E8EAEE" })
end

local function controls(song, x, y, size)
  for i, name in ipairs(NAMES) do
    local cx, can = x + (i - 2) * size * 1.45, song["can_" .. name]
    local shown = i == 1 and "previous" or i == 3 and "next" or song.on and "pause" or "play"
    icon(shown, cx, y, size * (i == 2 and 1 or 0.8), { align = "center", middle = true, color = can and "text" or "back" })
    if can then buttons[#buttons + 1] = { cx, y, size * 0.72, name } end
  end
end

function draw()
  local song, why = playing()
  buttons = {}
  local title = song and (song.title ~= "" and song.title or song.artist) or why == "not allowed" and "Not allowed to look" or "Nothing is playing"
  local artist = song and song.title ~= "" and song.artist ~= "" and song.artist
  local timed = song and song.length

  -- The record on the left with the words beside it, or above them in a high bound.
  local high = height > width * 0.95
  local r = high and math.min(width / 2.45, (height - 92) / 2) or math.min(height / 2, width * 0.22)
  local wide = not high and width - r * 2.45 - 14 or width
  local alone = r < 14 or not high and wide < 80
  if alone then r = math.min(height / 2, width / 2.45) end
  if r < 6 then return end
  local x, y = (high or alone) and (width - r * 2.45) / 2 + r or r, high and r or height / 2
  record(x, y, r, song)
  arm(x, y, r, song and (timed and song.position / song.length or 0.5))
  if alone then
    if song and song.can_pause then buttons[1] = { x, y, r, "pause" } end
    return
  end

  local left = high and 0 or r * 2.45 + 14
  local size = math.max(math.min(wide / 11, high and 20 or height / 7, 22), 11)
  local small = math.max(size * 0.76, 11)
  local push = math.max(math.min(size * 1.6, 34), 18)
  local room = high and height - r * 2 - 8 or height

  -- A long title is made a little smaller, or goes on in a second line, before it is cut off.
  local long = text_width(title, { size = size, bold = true })
  if long > wide then size = math.max(size * wide / long - 0.3, size * 0.8, 11) end
  local titles = { title }
  if text_width(title, { size = size, bold = true }) > wide and room >= size * 2.6 + small * 4.5 + push + 12 then
    local parts = wrap(title, wide, { size = size, bold = true })
    if #parts > 1 then titles = { parts[1], table.concat(parts, " ", 2) } end
  end
  local lines = size * 1.35 * #titles + (artist and small * 1.5 or 0)
  local with_time = timed and room >= lines + push + small * 2.6 + 8
  local with_buttons = song and room >= lines + push + 4
  local all = lines + (with_time and small * 2.6 + 4 or 0) + (with_buttons and push + 4 or 0)
  local top = high and r * 2 + 8 + math.max(room - all, 0) / 2 or math.max(height - all, 0) / 2
  local middle, align = left + wide / 2, high and "center" or "left"
  local at = high and middle or left

  for _, line in ipairs(titles) do
    text(line, at, top, { size = size, bold = true, align = align, cut = wide, color = song and "text" or "dim" })
    top = top + size * 1.35
  end
  if artist then
    text(artist, at, top, { size = small, align = align, cut = wide, color = "dim" })
    top = top + small * 1.5
  end
  if with_time then
    top = top + small * 0.6
    bar(left, top, wide, 4, song.position / song.length * 100)
    top = top + 8
    text(clock(song.position), left, top, { size = small * 0.86, color = "dim" })
    text(clock(song.length), left + wide, top, { size = small * 0.86, color = "dim", align = "right" })
    top = top + small * 1.4
  end
  if with_buttons then controls(song, high and middle or left + push * 1.75, top + 4 + push / 2, push) end
  if song and song.can_pause then buttons[#buttons + 1] = { x, y, r, "pause" } end
end

-- The buttons, and the record itself: it stops and goes on.
function click(x, y)
  for _, b in ipairs(buttons) do
    if math.abs(x - b[1]) <= b[3] and math.abs(y - b[2]) <= b[3] then
      player(b[4])
      return
    end
  end
end

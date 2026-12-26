-- name: Now Playing Plus
-- icon: music
-- by: Bounds
-- about: The song that is playing, with its album art and how far it is. The buttons go back, pause and go on.
-- size: 420 x 180
-- every: 1 second
-- needs: playing

local NAMES = { "back", "pause", "next" }
local buttons = {} -- where they are: { x, y, half their size, what they do }

local function clock(s)
  s = math.floor(s)
  if s >= 3600 then return string.format("%d:%02d:%02d", s // 3600, s // 60 % 60, s % 60) end
  return string.format("%d:%02d", s // 60, s % 60)
end

-- The album art, always square.
local function cover(song, x, y, side)
  local round = math.min(side * 0.06, 10)
  if song and song.cover then
    picture(song.cover, x, y, side, side, { round = round })
  else
    rect(x, y, side, side, { round = round, color = "back" })
    icon("music", x + side / 2, y + side / 2, side * 0.36, { align = "center", middle = true, color = "dim" })
  end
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

  -- The album art on the left with the words beside it, or above them in a high bound.
  local high = height > width * 0.9
  local size = high and math.max(math.min(width / 11, 20), 11)
  -- (In a high bound: as wide as it is, less if the song, the time and the buttons need the room.)
  local below = high and size * 1.35 + math.max(size * 0.76, 11) * 4.1 + math.max(math.min(size * 1.6, 34), 18) + 20
  if high and text_width(title, { size = math.max(size * 0.8, 11), bold = true }) > width then below = below + size * 1.7 end
  if high and height - below < height * 0.45 then below = below - math.max(size * 0.76, 11) * 2.6 - 4 end -- (without the time)
  local side = high and math.min(width, math.max(height - below, height * 0.4)) or math.min(height, width * 0.42)
  local wide = high and width or width - side - 16
  local alone = side < 28 or wide < 80
  if alone then side = math.min(height, width) end
  local x, y = (high or alone) and (width - side) / 2 or 0, high and not alone and 0 or (height - side) / 2
  cover(song, x, y, side)
  local whole = song and song.can_pause and { x + side / 2, y + side / 2, side / 2, "pause" } or nil
  if alone then
    buttons[1] = whole
    return
  end

  local left = high and 0 or side + 16
  size = size or math.max(math.min(wide / 11, height / 7, 22), 11)
  local small = math.max(size * 0.76, 11)
  local push = math.max(math.min(size * 1.6, 34), 18)
  local room = high and height - side - 10 or height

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
  local top = high and side + 10 + math.max(room - all, 0) / 2 or math.max(height - all, 0) / 2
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
  if whole then buttons[#buttons + 1] = whole end
end

-- The buttons, and the album art itself: it pauses the song and lets it go on.
function click(x, y)
  for _, b in ipairs(buttons) do
    if math.abs(x - b[1]) <= b[3] and math.abs(y - b[2]) <= b[3] then
      player(b[4])
      return
    end
  end
end

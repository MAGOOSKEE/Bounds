-- name: Now Playing
-- icon: music
-- by: Bounds
-- about: The song or video that is playing, with its album art, how far it is, and buttons to pause or skip it.
-- size: 420 x 180
-- every: 1 second
-- needs: playing
-- option: Progress bar
-- option: Buttons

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

  -- The album art on the left with the words beside it, or above them in a high bound.
  local high = height > width * 0.9
  local side = math.min(height, width * 0.42)
  local wide = high and width or width - side - 16
  local size = math.max(math.min(wide / 11, high and 20 or height / 7, 22), 11)
  local small = math.max(size * 0.76, 11)
  local push = math.max(math.min(size * 1.6, 34), 18)
  -- How much height the bar and the buttons take, unless the user turned them off.
  local for_bar = option("Progress bar") and small * 2.6 + 4 or 0
  local for_buttons = option("Buttons") and push + 4 or 0
  if high then
    -- As wide as the bound, less if what is below it needs the room.
    local below = size * 1.35 + small * 1.5 + for_bar + for_buttons + 12
    if text_width(title, { size = math.max(size * 0.8, 11), bold = true }) > width then below = below + size * 1.7 end
    if height - below < height * 0.45 then below = below - for_bar end
    side = math.min(width, math.max(height - below, height * 0.4))
  end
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
  local room = high and height - side - 10 or height
  -- In a low bound the buttons go behind the words.
  local behind = song and for_buttons > 0 and not high and room < size * 1.35 + (artist and small * 1.5 or 0) + for_buttons and wide > push * 4 + 90
  if behind then
    controls(song, left + wide - push * 1.85, height / 2, push)
    wide, for_buttons = wide - push * 4, 0
  end

  -- A long title is made a little smaller, or goes on in a second line, before it is cut off.
  local long = text_width(title, { size = size, bold = true })
  if long > wide then size = math.max(size * wide / long - 0.3, size * 0.8, 11) end
  local titles = { title }
  if text_width(title, { size = size, bold = true }) > wide and room >= size * 2.7 + small * 1.5 + for_bar + for_buttons then
    local parts = wrap(title, wide, { size = size, bold = true })
    if #parts > 1 then titles = { parts[1], table.concat(parts, " ", 2) } end
  end
  local all = size * 1.35 * #titles + (artist and small * 1.5 or 0)
  local with_buttons = song and for_buttons > 0 and room >= all + for_buttons
  if with_buttons then all = all + for_buttons end
  local with_bar = song and song.length and for_bar > 0 and room >= all + for_bar
  if with_bar then all = all + for_bar end
  local top = height - room + math.max(room - all, 0) / 2
  local at, align = high and width / 2 or left, high and "center" or "left"

  for _, line in ipairs(titles) do
    text(line, at, top, { size = size, bold = true, align = align, cut = wide, color = song and "text" or "dim" })
    top = top + size * 1.35
  end
  if artist then
    text(artist, at, top, { size = small, align = align, cut = wide, color = "dim" })
    top = top + small * 1.5
  end
  if with_bar then
    top = top + small * 0.6
    bar(left, top, wide, 4, song.position / song.length * 100)
    text(clock(song.position), left, top + 8, { size = small * 0.86, color = "dim" })
    text(clock(song.length), left + wide, top + 8, { size = small * 0.86, color = "dim", align = "right" })
    top = top + 8 + small * 1.4
  end
  if with_buttons then controls(song, high and at or left + push * 1.75, top + 4 + push / 2, push) end
  buttons[#buttons + 1] = whole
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

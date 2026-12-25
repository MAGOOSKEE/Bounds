-- name: Focus timer
-- icon: stopwatch
-- by: Bounds
-- about: 25 minutes of work, then a break of 5. Click it to start and to pause.
-- size: 230 x 250
-- every: 1 second

local work, rest = 25, 5 -- minutes

local function resting() return recall("part") == "break" end
local function whole() return (resting() and rest or work) * 60 end
local function left()
  local ends = recall("ends")
  return ends and ends - seconds() or recall("left", whole())
end
local function done_today() return recall("day") == days() and recall("done", 0) or 0 end

-- After work comes the break by itself. After the break it waits for a click.
local function go_on()
  while recall("ends") and left() <= 0 do
    local ended = recall("ends")
    if resting() then
      remember("part", nil)
      remember("ends", nil)
    else
      remember("done", done_today() + 1)
      remember("day", days())
      remember("part", "break")
      remember("ends", ended + rest * 60)
    end
    remember("left", nil)
  end
end

function draw()
  go_on()
  local x, r = width / 2, math.min(width, height - 28) / 2 - 4
  local y, now = r + 4, math.max(left(), 0)
  local color = resting() and "green" or "accent"
  ring(x, y, r, { thick = 8, color = "back" })
  if now > 0 then ring(x, y, r, { thick = 8, color = color, to = now / whole() * 100 }) end

  text(string.format("%d:%02d", now // 60, now % 60), x, y - r * 0.1, { size = r * 0.52, bold = true, align = "center", middle = true })
  icon(recall("ends") and "pause" or "play", x, y + r * 0.42, 22, { align = "center", middle = true, color = "dim" })

  local n = done_today()
  text(resting() and "Break" or "Work", 0, height - 18, { size = 13, color = "dim" })
  text(n == 1 and "1 round today" or n .. " rounds today", width, height - 18, { size = 13, color = "dim", align = "right", fit = width - 60 })
end

function click(x, y)
  -- On the word at the bottom: go to the other part, from its beginning.
  if y > height - 24 then
    remember("part", not resting() and "break" or nil)
    remember("ends", nil)
    remember("left", nil)
  elseif recall("ends") then
    remember("left", left())
    remember("ends", nil)
  else
    remember("ends", seconds() + left())
  end
end

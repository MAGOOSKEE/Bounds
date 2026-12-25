-- name: Clock with hands
-- icon: clock
-- by: Bounds
-- about: A clock face with hour, minute and second hands.
-- size: 220 x 220
-- every: 1 second

local x, y, r

-- A line from the middle outwards. `part` is how far round it points, from 0 to 1.
local function hand(part, from, to, thick, color)
  local a = part * 2 * math.pi
  local dx, dy = math.sin(a), -math.cos(a)
  line(x + dx * from, y + dy * from, x + dx * to, y + dy * to, { thick = thick, color = color })
end

function draw()
  x, y, r = width / 2, height / 2, math.min(width, height) / 2 - 4
  local t = now()

  circle(x, y, r, { color = "back", edge = "dim" })
  for i = 1, 12 do
    hand(i / 12, r * 0.86, r * 0.94, i % 3 == 0 and 3 or 1.5, "text")
  end
  hand((t.hour % 12 + t.minute / 60) / 12, 0, r * 0.5, 5, "text")
  hand((t.minute + t.second / 60) / 60, 0, r * 0.76, 3.5, "text")
  hand(t.second / 60, -r * 0.14, r * 0.84, 1.5, "red")
  circle(x, y, 4, { color = "red" })
end

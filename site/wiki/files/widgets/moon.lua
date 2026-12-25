-- name: Moon
-- icon: moon
-- by: Bounds
-- about: The moon as it looks tonight, and the days until the next full or new moon.
-- size: 220 x 230
-- every: 30 minutes

local south = false -- true if you live south of the equator, where it is the other way round

-- How far the moon is round its path, 0 to 360: 0 is a new moon, 180 a full one.
local function phase(day)
  local t = day - 10957.5
  local sin, rad = math.sin, math.rad
  local d, sun, moon = rad(297.85 + 12.19074912 * t), rad(357.53 + 0.98560028 * t), rad(134.96 + 13.06499295 * t)
  return (math.deg(d) + 6.289 * sin(moon) - 2.1 * sin(sun) + 1.274 * sin(2 * d - moon) + 0.658 * sin(2 * d) + 0.214 * sin(2 * moon) + 0.11 * sin(d)) % 360
end

local names = { "New moon", "Growing crescent", "First quarter", "Growing moon", "Full moon", "Shrinking moon", "Last quarter", "Shrinking crescent" }

function draw()
  local t = now("UTC") -- (the moon looks the same all over the world, whatever the clocks say)
  local today = days(t.year, t.month, t.day) + t.hour / 24
  local p = phase(today)
  local x, r = width / 2, math.min(width, height - 50) / 2 - 2
  local y = r + 2

  -- The bright part: down one side of the disc, and back along the line between day and night.
  circle(x, y, r, { color = "#3A3F4B" })
  local side = (p < 180) ~= south and 1 or -1
  local bend, points = math.cos(math.rad(p)), {}
  for i = 0, 40 do
    local a = math.pi * i / 40
    points[#points + 1] = x + side * r * math.sin(a)
    points[#points + 1] = y - r * math.cos(a)
  end
  for i = 40, 0, -1 do
    local a = math.pi * i / 40
    points[#points + 1] = x + side * bend * r * math.sin(a)
    points[#points + 1] = y - r * math.cos(a)
  end
  shape(points, { color = "#F1EBD8" })

  text(names[math.floor(p / 45 + 0.5) % 8 + 1], x, height - 42, { bold = true, align = "center", fit = width })
  local next, n = p < 180 and "Full" or "New", 0
  while n < 20 and (next == "Full" and phase(today + n) < 180 or next == "New" and phase(today + n) > 90) do n = n + 0.25 end
  n = math.floor(n + 0.5)
  text(next .. (n == 0 and " tonight" or n == 1 and " tomorrow" or " in " .. n .. " days"), x, height - 20, { size = 13, align = "center", color = "dim", fit = width })
end

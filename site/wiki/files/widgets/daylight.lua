-- name: Daylight
-- icon: sun
-- by: Bounds
-- about: When the sun rises and sets, and where it is now. Put your place in the script.
-- size: 290 x 180
-- every: 1 minute

-- Your place. Right-click a spot on most online maps to see its two numbers.
local latitude, longitude = 51.51, -0.13

-- When it rises and sets on a day, in hours by the clock on the wall. (nil: it does not, near the poles.)
local function rise_and_set(day)
  local rad, deg = math.rad, math.deg
  local n = day - 10957 + 0.0008 - longitude / 360
  local m = rad((357.5291 + 0.98560028 * n) % 360)
  local c = 1.9148 * math.sin(m) + 0.02 * math.sin(2 * m) + 0.0003 * math.sin(3 * m)
  local along = rad((math.deg(m) + c + 282.9372) % 360)
  local noon = n + 0.0053 * math.sin(m) - 0.0069 * math.sin(2 * along)
  local tilt = math.asin(math.sin(along) * math.sin(rad(23.4397)))
  local angle = (math.sin(rad(-0.833)) - math.sin(rad(latitude)) * math.sin(tilt)) / (math.cos(rad(latitude)) * math.cos(tilt))
  if angle < -1 then return nil, "The sun does not set today" elseif angle > 1 then return nil, "The sun does not rise today" end
  local half = deg(math.acos(angle)) / 360
  -- From Greenwich's time to yours.
  local here, there = now(), now("UTC")
  local ahead = (days() - days(there.year, there.month, there.day)) * 24 + here.hour - there.hour + (here.minute - there.minute) / 60
  local function clock(t) return (t - (day - 10957) + 0.5) * 24 + ahead end
  return clock(noon - half), clock(noon + half)
end

local function at(hours)
  local minutes = math.floor(hours * 60 + 0.5) % 1440
  return time_text({ hour = minutes // 60, minute = minutes % 60 })
end

function draw()
  local up, down = rise_and_set(days())
  if not up then
    icon("sun", width / 2, height / 2 - 16, 40, { align = "center", middle = true, color = "dim" })
    text(down, width / 2, height / 2 + 20, { align = "center", middle = true, fit = width })
    return
  end
  local t = now()
  local hour = t.hour + t.minute / 60
  if hour < up and hour + 24 < down then hour = hour + 24 end -- (a place far from here, past midnight)
  local part = (hour - up) / (down - up)
  local r = math.min(width / 2 - 16, height - 58)
  local x, y = width / 2, r + 12

  -- The sun's way across the sky, and as much of it as is behind it.
  local function on_way(f) return x - r * math.cos(math.pi * f), y - r * math.sin(math.pi * f) end
  if part > 0 and part < 1 then
    local points = { on_way(0) }
    for i = 1, 30 do
      local a, b = on_way(part * i / 30)
      points[#points + 1] = a
      points[#points + 1] = b
    end
    points[#points + 1] = (on_way(part))
    points[#points + 1] = y
    shape(points, { color = "back" })
  end
  ring(x, y, r + 1, { thick = 2, from = 75, to = 125, color = "dim" })
  line(x - r - 14, y, x + r + 14, y, { thick = 1, color = "dim" })
  if part > 0 and part < 1 then
    local a, b = on_way(part)
    circle(a, b, 13, { color = "orange" })
    icon("sun", a, b, 18, { align = "center", middle = true, color = "white" })
  end

  local long = math.floor((down - up) * 60 + 0.5)
  text(long // 60 .. " h " .. long % 60 .. " min", x, y - r * 0.36, { size = 18, bold = true, align = "center", middle = true, fit = r * 1.5 })
  text("of daylight", x, y - r * 0.36 + 18, { size = 12, color = "dim", align = "center", middle = true })
  icon("up", 0, height - 12, 18, { middle = true, color = "orange" })
  text(at(up), 22, height - 12, { middle = true })
  text(at(down), width - 22, height - 12, { middle = true, align = "right" })
  icon("down", width - 18, height - 12, 18, { middle = true, color = "orange" })
end

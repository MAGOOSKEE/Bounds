-- name: Battery
-- icon: battery
-- by: Bounds
-- about: How full the battery of your laptop is, and about how long it will last.
-- size: 230 x 150
-- every: 1 minute

local function long(minutes)
  local step = minutes > 60 and 10 or 5
  minutes = math.max(math.floor(minutes / step + 0.5) * step, 5)
  local h, m = minutes // 60, minutes % 60
  if h == 0 then return m .. " min" end
  return m == 0 and h .. " h" or h .. " h " .. m .. " min"
end

-- Minutes until it is empty (or full, plugged in), going by how it went since the plug was last pulled or put in.
-- nil until that can be told.
local function left(percent, plugged)
  local now, last = seconds(), recall("last", 0)
  local from, began = recall("from", percent), recall("began", now)
  local gone = plugged and percent - from or from - percent
  if recall("plugged") ~= plugged or gone < 0 then
    from, began, gone = percent, now, 0
  elseif now - last > 300 then
    began = began + now - last -- (the PC was asleep or off for that long)
  end
  remember("plugged", plugged)
  remember("from", from)
  remember("began", began)
  remember("last", now)
  if gone < 3 or now - began < 600 then return nil end
  return (plugged and 100 - percent or percent) * (now - began) / gone / 60
end

function draw()
  local pc = system()
  if not pc.battery then
    text("This PC has no battery", width / 2, height / 2, { align = "center", middle = true, color = "dim", fit = width })
    return
  end
  local percent, plugged = pc.battery, pc.charging
  local minutes = left(percent, plugged)
  local color = percent <= 10 and not plugged and "red" or percent <= 25 and not plugged and "orange" or plugged and "green" or "accent"

  local says = plugged and (percent >= 100 and "Fully charged" or minutes and "Full in about " .. long(minutes) or "Plugged in")
    or minutes and "About " .. long(minutes) .. " left" or "On battery"

  -- The battery itself, about twice as wide as high. In a low bound the percent stand beside it, not below.
  local low = height < 92
  local h = math.max(math.min(height - (low and 28 or 52), (width - (low and 62 or 12)) / 2.2), 12)
  local w = h * 2.2
  local x, gap = (width - w - 8 - (low and 52 or 0)) / 2, math.max(h * 0.09, 2)
  rect(x, 4, w, h, { color = "back", round = h * 0.2, edge = "dim" })
  rect(x + w + 3, 4 + h * 0.33, 5, h * 0.34, { color = "dim", round = 2 })
  local room = w - 2 * gap
  rect(x + gap, 4 + gap, math.max(room * percent / 100, 4), h - 2 * gap, { color = color, round = math.min(h * 0.12, room * percent / 200) })
  if plugged then icon("bolt", x + w / 2, 4 + h / 2, h * 0.55, { align = "center", middle = true, color = "white", second = "white" }) end

  if low then
    text(percent .. "%", x + w + 18, 4 + h / 2, { size = 18, bold = true, middle = true })
  else
    text(percent .. "%", width / 2, h + 10, { size = 18, bold = true, align = "center" })
  end
  text(says, width / 2, h + (low and 9 or 33), { size = 13, align = "center", color = "dim", fit = width })
end

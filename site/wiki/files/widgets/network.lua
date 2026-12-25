-- name: Network
-- icon: wifi
-- by: Bounds
-- about: How fast data comes in and goes out, now and over the last minute.
-- size: 280 x 170
-- every: 1 second

local keep = 60 -- seconds
local past = { down = {}, up = {} }

local function speed(kb)
  if kb >= 1000 * 1000 then return string.format("%.1f GB/s", kb / 1000000) end
  if kb >= 1000 then return string.format("%.1f MB/s", kb / 1000) end
  return string.format("%.0f KB/s", kb)
end

local function graph(list, most, color, full)
  local bottom, tall, points = height, height - 40, {}
  for i = 1, #list do
    points[#points + 1] = width - (#list - i) * width / (keep - 1)
    points[#points + 1] = bottom - 2 - list[i] / most * (tall - 4)
  end
  if #list < 2 then return end
  if full then
    local area = { table.unpack(points) }
    for _, n in ipairs({ width, bottom, points[1], bottom }) do area[#area + 1] = n end
    shape(area, { color = "back" })
  end
  for i = 1, #points - 3, 2 do line(points[i], points[i + 1], points[i + 2], points[i + 3], { thick = 2, color = color }) end
end

function draw()
  local net = network()
  local most = 100
  for name, list in pairs(past) do
    list[#list + 1] = net[name] or 0
    if #list > keep then table.remove(list, 1) end
    for _, n in ipairs(list) do most = math.max(most, n) end
  end

  graph(past.down, most, "accent", true)
  graph(past.up, most, "orange")
  icon("down", 0, 12, 20, { middle = true, color = "accent" })
  text(speed(net.down or 0), 24, 12, { size = 16, bold = true, middle = true })
  icon("up", width / 2, 12, 20, { middle = true, color = "orange" })
  text(speed(net.up or 0), width / 2 + 24, 12, { size = 16, bold = true, middle = true })
end

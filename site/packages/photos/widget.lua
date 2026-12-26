-- name: Photos
-- icon: picture
-- by: Bounds
-- about: Your own pictures, a new one every 10 seconds. Click for the next one.
-- size: 300 x 240
-- every: 10 seconds

-- To put yours in: right-click the widget and choose Add pictures. To take one out, choose Open widgets folder, and
-- delete it from the folder with the name of this widget.

local whole = false -- true shows all of each picture, with room left beside it
local each = 10     -- seconds

local at, since = seconds() // each, seconds()

-- The one that came with the widget is only there until you add some.
local function yours()
  local all = {}
  for _, name in ipairs(pictures()) do
    if name ~= "hills.jpg" then all[#all + 1] = name end
  end
  return all
end

function draw()
  local all = yours()
  if #all == 0 then
    picture("hills.jpg", 0, 0, width, height, { fill = true, round = 6 })
    if height > 60 then
      local size = math.min(14, width / 16)
      rect(0, height - size * 2.2, width, size * 2.2, { color = "#2B3A4A", round = 6 })
      text("Right-click to add your pictures", width / 2, height - size * 1.1, { size = size, align = "center", middle = true, color = "white", fit = width - 12 })
    end
  else
    if seconds() - since >= each then at, since = at + 1, seconds() end
    picture(all[at % #all + 1], 0, 0, width, height, { fill = not whole, round = 6 })
  end
end

function click()
  at, since = at + 1, seconds()
end

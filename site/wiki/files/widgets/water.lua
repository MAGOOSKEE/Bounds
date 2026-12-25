-- name: Water
-- icon: drop
-- by: Bounds
-- about: Counts your glasses of water. Click a drop to fill it. Every day starts at 0.
-- size: 260 x 150
-- every: 1 minute

local goal = 8

-- The glasses of today. On a new day there are none yet.
local function glasses()
  if recall("day") ~= days() then return 0 end
  return recall("glasses", 0)
end

-- One row of drops, or two if they would get too small.
local rows, columns, size
local function lay_out()
  rows = width / goal < 34 and 2 or 1
  columns = math.ceil(goal / rows)
  size = math.min(width / columns, (height - 30) / rows, 56)
end
local function place(i)
  local column, row = (i - 1) % columns, (i - 1) // columns
  return (width - columns * size) / 2 + column * size, (height - 30 - rows * size) / 2 + row * size
end

function draw()
  local n = glasses()
  lay_out()
  for i = 1, goal do
    local x, y = place(i)
    icon(i <= n and "drop_full" or "drop", x + size * 0.1, y + size * 0.1, size * 0.8, { color = i <= n and "blue" or "dim" })
  end
  text(n >= goal and "All " .. goal .. " glasses. Well done!" or n .. " of " .. goal .. " glasses", width / 2, height - 22, { align = "center", fit = width })
end

-- Fill the drops up to the one that was clicked. A click on the last full one empties it again.
function click(x, y)
  lay_out()
  for i = 1, goal do
    local left, top = place(i)
    if x >= left and x < left + size and y >= top and y < top + size then
      remember("glasses", i == glasses() and i - 1 or i)
      remember("day", days())
      return
    end
  end
end

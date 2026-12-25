-- name: Water
-- by: Bounds
-- about: Counts your glasses of water. Click for one more. Every day starts at 0.
-- size: 260 x 150
-- every: 1 minute

local goal = 8

-- The glasses of today. On a new day there are none yet.
local function glasses()
  if recall("day") ~= days() then return 0 end
  return recall("glasses", 0)
end

function draw()
  local n = glasses()
  local r = math.min(width, height) / 2 - 6

  ring(width / 2, height / 2, r, { thick = 10, color = "back" })
  ring(width / 2, height / 2, r, { thick = 10, to = math.min(n / goal, 1) * 100, color = n >= goal and "green" or "blue" })
  text(n .. " / " .. goal, width / 2, height / 2 - 8, { size = 24, bold = true, align = "center", middle = true })
  text("glasses", width / 2, height / 2 + 14, { size = 12, align = "center", middle = true, color = "dim" })
end

-- One more with every click. After the goal it starts again.
function click()
  local n = glasses()
  remember("day", days())
  remember("glasses", n >= goal and 0 or n + 1)
end

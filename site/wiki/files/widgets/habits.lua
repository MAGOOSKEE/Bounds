-- name: Habits
-- icon: check_circle
-- by: Bounds
-- about: Tick off what you want to do every day. Shows the last seven days and how long you have kept it up.
-- size: 300 x 190
-- every: 1 minute

local habits = { "Read", "Walk", "Stretch", "Practise" }

-- Each habit keeps the days it was done, as numbers with a comma between them.
local function kept(i) return "," .. recall("habit" .. i, "") end
local function done(i, day) return kept(i):find("," .. day .. ",", 1, true) ~= nil end

local function streak(i)
  local n, day = 0, days()
  if not done(i, day) then day = day - 1 end
  while done(i, day - n) do n = n + 1 end
  return n
end

local left, cell, row
local function lay_out()
  cell = math.min(24, (width - 90) / 7)
  left = width - 7 * cell
  row = (height - 20) / #habits
end

function draw()
  lay_out()
  local today = days()
  for d = 0, 6 do
    text(date_text("ddd", today - 6 + d):sub(1, 2), left + (d + 0.5) * cell, 0, { size = 12, align = "center", color = d == 6 and "accent" or "dim" })
  end
  for i, name in ipairs(habits) do
    local y, n = 20 + row * (i - 0.5), streak(i)
    local r = math.min(cell, row) / 2 - 3
    text(name, 0, n > 1 and row > 32 and y - 8 or y, { middle = true, cut = left - 8 })
    if n > 1 and row > 32 then text(n .. " days", 0, y + 9, { size = 12, middle = true, color = "dim", fit = left - 8 }) end
    for d = 0, 6 do
      local x = left + (d + 0.5) * cell
      if done(i, today - 6 + d) then
        circle(x, y, r, { color = "accent" })
        icon("check", x, y, r * 1.5, { align = "center", middle = true, color = "white" })
      else
        circle(x, y, r, { color = "back" })
      end
    end
  end
end

function click(x, y)
  lay_out()
  local i, d = math.floor((y - 20) / row) + 1, math.floor((x - left) / cell)
  if not habits[i] or y < 20 then return end
  -- A click on the name counts for today.
  if d < 0 then d = 6 end
  if d > 6 then return end
  local day, all = days() - 6 + d, kept(i)
  if done(i, day) then
    all = all:gsub("," .. day .. ",", ",", 1)
  else
    all = all .. day .. ","
  end
  -- (A year of it is enough to keep.)
  local short = {}
  for n in all:gmatch("%d+") do
    if tonumber(n) > days() - 366 then short[#short + 1] = n .. "," end
  end
  remember("habit" .. i, table.concat(short))
end

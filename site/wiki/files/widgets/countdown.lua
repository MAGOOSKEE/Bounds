-- name: Countdown
-- by: Bounds
-- about: Days until a date. Set the title and the date at the top of the script.
-- size: 260 x 164
-- every: 1 minute

local title = "Summer holidays"
local year, month, day = 2027, 7, 24

function draw()
  local left = days(year, month, day) - days()

  text(title, width / 2, 6, { align = "center", color = "dim" })
  if left > 0 then
    text(left, width / 2, 26, { size = 54, bold = true, align = "center" })
    text(left == 1 and "day to go" or "days to go", width / 2, 96, { align = "center" })
  else
    text("It is here!", width / 2, height / 2, { size = 32, bold = true, align = "center", middle = true })
  end
end

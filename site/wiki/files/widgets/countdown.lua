-- name: Countdown
-- icon: hourglass
-- by: Bounds
-- about: Days until a date. Set the title, the date and an icon at the top of the script.
-- size: 260 x 164
-- every: 1 minute

local title = "Summer holidays"
local year, month, day = 2027, 7, 24
local picture = "sun" -- gift, heart, star, flag, bell, home, music, coffee …

function draw()
  local left = days(year, month, day) - days()
  local top = math.max((height - 116) / 2, 0)

  local w = text_width(title) + 22
  icon(picture, (width - w) / 2, top, 16, { color = "accent" })
  text(title, (width - w) / 2 + 22, top + 8, { middle = true })
  if left > 0 then
    text(left, width / 2, top + 22, { size = 54, bold = true, align = "center" })
    text(left == 1 and "day to go" or "days to go", width / 2, top + 94, { align = "center", color = "dim" })
  else
    text(left == 0 and "Today!" or "It is here!", width / 2, top + 64, { size = 32, bold = true, align = "center", middle = true })
  end
end

-- name: The year
-- icon: calendar
-- by: Bounds
-- about: A dot for every day, a row for every month, and how much of the year is left.
-- size: 340 x 200
-- every: 1 minute

function draw()
  local t = now()
  local left_edge, rows = 34, height - 26
  local wide, tall = (width - left_edge) / 31, rows / 12
  local r = math.min(wide, tall) / 2 - 1

  for month = 1, 12 do
    local first = days(t.year, month, 1)
    local long = days(month == 12 and t.year + 1 or t.year, month % 12 + 1, 1) - first
    local y = (month - 0.5) * tall
    text(date_text("MMM", first), 0, y, { size = math.min(12, tall), middle = true, color = month == t.month and "text" or "dim", cut = left_edge - 4 })
    for day = 1, long do
      local past = first + day - 1 - days()
      circle(left_edge + (day - 0.5) * wide, y, r, { color = past == 0 and "orange" or past < 0 and "accent" or "back" })
    end
  end

  local left = days(t.year + 1, 1, 1) - days() - 1
  text(t.year, 0, height - 20, { bold = true })
  text(left == 0 and "The last day" or left == 1 and "1 day left" or left .. " days left", width, height - 20, { align = "right", color = "dim", fit = width - 50 })
end

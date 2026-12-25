-- name: My widget
-- icon: star
-- size: 260 x 150
-- every: 1 minute

-- This is a widget of your own. Change something, save, and look at the desktop: it is drawn again at once.
-- Everything a script can use: https://magooskee.github.io/Bounds/wiki/widget-reference.html

local title = "Days until New Year"

function draw()
  local today = now()
  local left = days(today.year + 1, 1, 1) - days()

  text(title, width / 2, 8, { align = "center", color = "dim" })
  text(left, width / 2, 28, { size = 52, bold = true, align = "center" })
  bar(10, height - 16, width - 20, 6, today.yearday / 365 * 100)
end

-- It can answer a click too. Take away the two dashes in front of these lines to try it.
-- function click(x, y)
--   title = "Not long now!"
-- end

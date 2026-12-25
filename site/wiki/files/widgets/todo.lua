-- name: To do
-- icon: check
-- by: Bounds
-- about: Shows todo.txt from the widgets folder. Click a line to cross it out.
-- size: 280 x 220
-- every: 5 seconds
-- needs: read todo.txt
-- needs: write todo.txt

-- Shows the file todo.txt in the widgets folder, one line for each thing to do. A click crosses a line out in the file
-- with an x in front of it, and another click takes that away again.
local lines = {}
local top, row = 0, 24

function draw()
  local list, problem = read("todo.txt")
  if not list then
    text(problem == "loading" and "" or "Write a file called todo.txt", width / 2, height / 2 - 10, { align = "center", color = "dim", fit = width })
    text(problem == "loading" and "" or "in the widgets folder", width / 2, height / 2 + 8, { align = "center", color = "dim", fit = width })
    return
  end

  -- In a theme with ruled paper, such as Notebook, the rows follow its lines.
  local first, apart = paper()
  local on_paper = first and apart > 17
  top, row = 0, 24
  if on_paper then top, row = first - apart, apart end

  lines = {}
  for l in list:gmatch("[^\r\n]+") do lines[#lines + 1] = l end
  for i, l in ipairs(lines) do
    local y = top + (i - (on_paper and 0.36 or 0.5)) * row
    if y + row / 2 > height then break end
    local done = l:sub(1, 2) == "x "
    local words = done and l:sub(3) or l
    icon(done and "check_circle" or "circle", 0, y, 18, { middle = true, color = done and "accent" or "dim" })
    local w = text(words, 26, y, { middle = true, color = done and "dim" or "text", fit = width - 26 })
    if done then line(26, y, 26 + w, y, { color = "dim" }) end
  end
end

function click(x, y)
  local i = math.floor((y - top) / row) + 1
  if not lines[i] then return end
  if lines[i]:sub(1, 2) == "x " then lines[i] = lines[i]:sub(3) else lines[i] = "x " .. lines[i] end
  write("todo.txt", table.concat(lines, "\r\n") .. "\r\n")
end

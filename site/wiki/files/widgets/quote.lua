-- name: A saying a day
-- icon: quote
-- by: Bounds
-- about: An old saying, another one every day. Put your own lines in the script. Click it for the next.
-- size: 320 x 150
-- every: 1 minute

local sayings = {
  "A journey of a thousand miles begins with a single step.",
  "Little strokes fell great oaks.",
  "Well begun is half done.",
  "The best time to plant a tree was twenty years ago. The second best time is now.",
  "Smooth seas do not make skilful sailors.",
  "Fall seven times, stand up eight.",
  "Many hands make light work.",
  "Measure twice, cut once.",
  "What we learn with pleasure we never forget.",
  "A smooth stone was once a rough one.",
  "Slow and steady wins the race.",
  "He who asks is a fool for five minutes. He who does not ask remains a fool forever.",
  "Every cloud has a silver lining.",
  "Rome was not built in a day.",
}

function draw()
  local words = sayings[(days() + recall("on", 0)) % #sayings + 1]
  icon("quote", 0, 0, 26, { color = "accent" })

  -- As large as fits.
  local size, lines = 22, nil
  repeat
    size = size - 1
    lines = wrap(words, width - 38, { size = size })
  until #lines * size * 1.35 <= height or size <= 9
  local top = math.max((height - #lines * size * 1.35) / 2, 0)
  for i, line in ipairs(lines) do
    text(line, 38, top + (i - 0.5) * size * 1.35, { size = size, middle = true, fit = width - 38 })
  end
end

function click()
  remember("on", recall("on", 0) + 1)
end

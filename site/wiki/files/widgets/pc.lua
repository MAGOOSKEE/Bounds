-- name: This PC
-- by: Bounds
-- about: Processor, memory and battery, or the disk on a PC without a battery.
-- size: 280 x 110
-- every: 2 seconds

local function gauge(i, name, percent, words)
  local r = math.min(width / 6 - 8, height / 2 - 14)
  local x, y = width / 3 * (i - 0.5), r + 2

  ring(x, y, r, { thick = 7, color = "back" })
  ring(x, y, r, { thick = 7, to = percent, color = percent > 85 and "orange" or "accent" })
  text(words, x, y, { size = r * 0.5, bold = true, align = "center", middle = true })
  text(name, x, height - 18, { size = 12, align = "center", color = "dim" })
end

function draw()
  local pc = system()
  gauge(1, "Processor", pc.cpu, pc.cpu .. "%")
  gauge(2, "Memory", pc.memory, pc.memory .. "%")
  if pc.battery then
    gauge(3, pc.charging and "Charging" or "Battery", pc.battery, pc.battery .. "%")
  else
    gauge(3, "Disk", pc.disk, pc.disk .. "%")
  end
end

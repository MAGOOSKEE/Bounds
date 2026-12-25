-- name: This PC
-- icon: processor
-- by: Bounds
-- about: Processor, memory and battery, or the disk on a PC without a battery.
-- size: 280 x 150
-- every: 2 seconds

local function gauge(i, picture, name, percent)
  local r = math.max(math.min(width / 6 - 8, (height - 42) / 2), 8)
  local x, y = width / 3 * (i - 0.5), (height - 2 * r - 42) / 2 + r

  ring(x, y, r, { thick = 6, color = "back" })
  ring(x, y, r, { thick = 6, to = percent, color = percent > 85 and "orange" or "accent" })
  icon(picture, x, y, r * 0.8, { align = "center", middle = true, second = "accent" })
  text(percent .. "%", x, y + r + 5, { bold = true, align = "center" })
  text(name, x, y + r + 24, { size = 12, align = "center", color = "dim" })
end

function draw()
  local pc = system()
  gauge(1, "processor", "Processor", pc.cpu)
  gauge(2, "memory", "Memory", pc.memory)
  if pc.battery then
    gauge(3, pc.charging and "bolt" or "battery", pc.charging and "Charging" or "Battery", pc.battery)
  else
    gauge(3, "disk", "Disk", pc.disk)
  end
end

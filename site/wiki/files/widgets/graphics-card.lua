-- name: Graphics card
-- by: Bounds
-- about: Temperature, load and fan of an NVIDIA card.
-- size: 260 x 146
-- every: 5 seconds
-- needs: run nvidia-smi --query-gpu=temperature.gpu,utilization.gpu,fan.speed --format=csv,noheader,nounits

-- For NVIDIA cards: nvidia-smi comes with their driver and prints a line such as "46, 12, 30".
local command = "nvidia-smi --query-gpu=temperature.gpu,utilization.gpu,fan.speed --format=csv,noheader,nounits"

local function row(y, name, value, unit, percent)
  text(name, 0, y)
  text(value .. unit, width, y, { align = "right", color = "dim" })
  bar(0, y + 21, width, 5, percent, { color = percent > 85 and "red" or "accent" })
end

function draw()
  local answer, problem = run(command, { every = "5 seconds" })
  local heat, load, fan = (answer or ""):match("(%d+), (%d+), (%S+)")
  if not heat then
    text(problem == "loading" and "One moment…" or problem or "No NVIDIA card found", width / 2, height / 2,
      { align = "center", middle = true, color = "dim", fit = width })
    return
  end

  row(0, "Temperature", heat, " °C", tonumber(heat))
  row(36, "Load", load, "%", tonumber(load))
  if tonumber(fan) then row(72, "Fan", fan, "%", tonumber(fan)) end
end

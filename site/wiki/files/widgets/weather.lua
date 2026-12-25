-- name: Weather
-- by: Bounds
-- about: Now and the next three days. Put your place in the script. Data from Open-Meteo (CC BY 4.0).
-- size: 280 x 160
-- every: 1 minute
-- needs: internet api.open-meteo.com
-- needs: open https://open-meteo.com

-- Your place. Right-click a spot on most online maps to see its two numbers.
local place = "London"
local latitude, longitude = 51.51, -0.13
local unit = "celsius" -- or "fahrenheit"

local address = "https://api.open-meteo.com/v1/forecast?latitude=" .. latitude .. "&longitude=" .. longitude
  .. "&current=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min"
  .. "&timezone=auto&forecast_days=4&temperature_unit=" .. unit

-- What the weather codes mean.
local function sky(code)
  if code == 0 then return "Clear" end
  if code <= 2 then return "Some clouds" end
  if code == 3 then return "Cloudy" end
  if code <= 48 then return "Fog" end
  if code <= 57 then return "Drizzle" end
  if code <= 67 then return "Rain" end
  if code <= 77 then return "Snow" end
  if code <= 82 then return "Showers" end
  if code <= 86 then return "Snow showers" end
  return "Thunderstorm"
end

local function degrees(n) return math.floor(n + 0.5) .. "°" end

function draw()
  local answer, problem = fetch(address, { every = "30 minutes" })
  local data = json(answer)
  if not data then
    text(problem == "loading" and "Looking outside…" or "No weather: " .. (problem or "strange answer"), width / 2, height / 2,
      { align = "center", middle = true, color = "dim", fit = width })
    return
  end

  text(place, 0, 0, { color = "dim" })
  text(degrees(data.current.temperature_2m), 0, 16, { size = 44, bold = true })
  text(sky(data.current.weather_code), width, 34, { size = 16, align = "right" })

  -- The next three days.
  for i = 2, 4 do
    local x = width / 3 * (i - 1.5)
    text(date_text("ddd", days() + i - 1), x, height - 52, { size = 12, align = "center", color = "dim" })
    text(degrees(data.daily.temperature_2m_max[i]) .. "  " .. degrees(data.daily.temperature_2m_min[i]), x, height - 36, { align = "center" })
    text(sky(data.daily.weather_code[i]), x, height - 17, { size = 11, align = "center", color = "dim", fit = width / 3 - 6 })
  end
end

function click()
  open("https://open-meteo.com")
end

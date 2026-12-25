-- name: Weather
-- icon: sun_cloud
-- by: Bounds
-- about: Now and the next three days. Put your place in the script. Data from Open-Meteo (CC BY 4.0).
-- size: 290 x 180
-- every: 1 minute
-- needs: internet api.open-meteo.com
-- needs: open https://open-meteo.com

-- Your place. Right-click a spot on most online maps to see its two numbers.
local place = "London"
local latitude, longitude = 51.51, -0.13
local unit = "celsius" -- or "fahrenheit"

local address = "https://api.open-meteo.com/v1/forecast?latitude=" .. latitude .. "&longitude=" .. longitude
  .. "&current=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min"
  .. "&timezone=auto&forecast_days=4&temperature_unit=" .. unit

-- What the weather codes mean, and the icon for each.
local function sky(code, night)
  if code == 0 then return "Clear", night and "moon" or "sun" end
  if code <= 2 then return "Some clouds", night and "moon_cloud" or "sun_cloud" end
  if code == 3 then return "Cloudy", "cloud" end
  if code <= 48 then return "Fog", "fog" end
  if code <= 57 then return "Drizzle", "rain" end
  if code <= 67 then return "Rain", "rain" end
  if code <= 77 then return "Snow", "snow" end
  if code <= 82 then return "Showers", "rain" end
  if code <= 86 then return "Snow showers", "snow" end
  return "Thunderstorm", "storm"
end

local parts = { sun = "orange", sun_cloud = "orange", moon_cloud = "orange", storm = "orange", rain = "blue", snow = "blue", fog = "dim" }
local function picture(name, x, y, size)
  icon(name, x, y, size, { color = name == "sun" and "orange" or "text", second = parts[name] })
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

  -- Now.
  local now, daily = data.current, data.daily
  local words, name = sky(now.weather_code, now.is_day == 0)
  picture(name, 0, 4, 52)
  text(degrees(now.temperature_2m), 64, 24, { size = 38, bold = true, middle = true })
  text(words, 65, 43, { size = 13, color = "dim", fit = width - 65 })
  text(place, width, 6, { align = "right", fit = width - 150 })
  text(degrees(daily.temperature_2m_max[1]) .. "  " .. degrees(daily.temperature_2m_min[1]), width, 25, { size = 13, align = "right", color = "dim" })
  if height < 130 then return end

  -- The next three days.
  local top = math.max(height - 66, 68)
  for i = 2, 4 do
    local x = width / 3 * (i - 1.5)
    local _, name = sky(daily.weather_code[i])
    text(date_text("ddd", days() + i - 1), x, top, { size = 12, align = "center", color = "dim" })
    picture(name, x - 12, top + 18, 24)
    text(degrees(daily.temperature_2m_max[i]) .. "  " .. degrees(daily.temperature_2m_min[i]), x, top + 46, { size = 13, align = "center" })
  end
end

function click()
  open("https://open-meteo.com")
end

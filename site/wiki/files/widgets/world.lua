-- name: World clock
-- icon: globe
-- by: Bounds
-- about: The time in other cities, and whether it is day or night there. Put yours in the script.
-- size: 260 x 190
-- every: 1 minute

local cities = { "London", "New York", "Tokyo", "Sydney" }

-- What Windows calls the time in each place. For another city, add a line. (Windows' list: run "tzutil /l".)
local zones = {
  Amsterdam = "W. Europe Standard Time", Athens = "GTB Standard Time", Auckland = "New Zealand Standard Time",
  Bangkok = "SE Asia Standard Time", Beijing = "China Standard Time", Berlin = "W. Europe Standard Time",
  Brisbane = "E. Australia Standard Time", Brussels = "Romance Standard Time", ["Buenos Aires"] = "Argentina Standard Time",
  Cairo = "Egypt Standard Time", Chicago = "Central Standard Time", Delhi = "India Standard Time", Denver = "Mountain Standard Time",
  Dubai = "Arabian Standard Time", Dublin = "GMT Standard Time", Helsinki = "FLE Standard Time", ["Hong Kong"] = "China Standard Time",
  Istanbul = "Turkey Standard Time", Jakarta = "SE Asia Standard Time", Johannesburg = "South Africa Standard Time",
  Kyiv = "FLE Standard Time", Lagos = "W. Central Africa Standard Time", Lisbon = "GMT Standard Time", London = "GMT Standard Time",
  ["Los Angeles"] = "Pacific Standard Time", Madrid = "Romance Standard Time", Melbourne = "AUS Eastern Standard Time",
  ["Mexico City"] = "Central Standard Time (Mexico)", Mumbai = "India Standard Time", Nairobi = "E. Africa Standard Time",
  ["New York"] = "Eastern Standard Time", Oslo = "W. Europe Standard Time", Paris = "Romance Standard Time", Perth = "W. Australia Standard Time",
  Prague = "Central Europe Standard Time", ["Rio de Janeiro"] = "E. South America Standard Time", Rome = "W. Europe Standard Time",
  ["San Francisco"] = "Pacific Standard Time", ["Sao Paulo"] = "E. South America Standard Time", Seoul = "Korea Standard Time",
  Singapore = "Singapore Standard Time", Stockholm = "W. Europe Standard Time", Sydney = "AUS Eastern Standard Time",
  Tokyo = "Tokyo Standard Time", Toronto = "Eastern Standard Time", Vancouver = "Pacific Standard Time",
  Vienna = "W. Europe Standard Time", Warsaw = "Central European Standard Time", Zurich = "W. Europe Standard Time",
}

function draw()
  local row = height / #cities
  for i, city in ipairs(cities) do
    local t = now(zones[city] or city)
    local y = row * (i - 0.5)
    if i > 1 then rect(0, row * (i - 1), width, 1, { color = "back" }) end
    if t then
      local day = t.hour >= 6 and t.hour < 18
      icon(day and "sun" or "moon", 0, y, 20, { middle = true, color = day and "orange" or "dim", second = "orange" })
      local w = text_width(time_text(t), { size = 20, bold = true })
      text(time_text(t), width, y, { size = 20, bold = true, align = "right", middle = true })
      local apart = days(t.year, t.month, t.day) - days()
      local word = apart == 0 and "" or apart > 0 and "  tomorrow" or "  yesterday"
      local n = text_width(city)
      text(city, 30, y, { middle = true, cut = width - w - 40 })
      if n + text_width(word, { size = 12 }) < width - w - 40 then text(word, 30 + n, y, { size = 12, middle = true, color = "dim" }) end
    else
      text("Windows does not know " .. city, 30, y, { middle = true, color = "dim", fit = width - 30 })
    end
  end
end

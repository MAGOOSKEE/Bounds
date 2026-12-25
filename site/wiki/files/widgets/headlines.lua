-- name: Headlines
-- icon: globe
-- by: Bounds
-- about: The latest from a news site or blog. Put its RSS address in the script. Click a line to read it.
-- size: 340 x 230
-- every: 5 minutes
-- needs: internet feeds.bbci.co.uk
-- needs: open https://www.bbc.co.uk
-- needs: open https://www.bbc.com

local feed = "https://feeds.bbci.co.uk/news/world/rss.xml" -- for another one, change the "needs" lines at the top too

-- The words of a feed are written for web pages: put back what stands for a sign.
local signs = { amp = "&", lt = "<", gt = ">", quot = '"', apos = "'", nbsp = " " }
local function plain(s)
  s = s:gsub("<!%[CDATA%[(.-)%]%]>", "%1"):gsub("<[^>]->", "")
  s = s:gsub("&#x(%x+);", function(n) return utf8.char(tonumber(n, 16)) end):gsub("&#(%d+);", function(n) return utf8.char(tonumber(n)) end)
  return (s:gsub("&(%a+);", signs):gsub("%s+", " "):gsub("^ ", ""):gsub(" $", ""))
end

local list = {}
local function lines_shown() return math.max(1, math.min(#list, math.floor(height / 26))) end

function draw()
  local page, problem = fetch(feed, { every = "20 minutes" })
  if not page then
    text(problem == "loading" and "Getting the news…" or "No news: " .. problem, width / 2, height / 2, { align = "center", middle = true, color = "dim", fit = width })
    return
  end
  list = {}
  for _, tag in ipairs({ "item", "entry" }) do
    for item in page:gmatch("<" .. tag .. "[ >].-</" .. tag .. ">") do
      if #list >= 30 then break end
      local title, address = item:match("<title[^>]*>(.-)</title>"), item:match("<link>(.-)</link>") or item:match('<link[^>]-href="(.-)"')
      if title then list[#list + 1] = { title = plain(title), address = address and plain(address) } end
    end
  end
  if #list == 0 then
    text("This address has no headlines", width / 2, height / 2, { align = "center", middle = true, color = "dim", fit = width })
    return
  end
  local n = lines_shown()
  local row = height / n
  for i = 1, n do
    local y = row * (i - 0.5)
    if i > 1 then rect(0, row * (i - 1), width, 1, { color = "back" }) end
    text(list[i].title, 0, y, { size = 13, middle = true, cut = width })
  end
end

function click(x, y)
  local one = list[math.floor(y / (height / lines_shown())) + 1]
  if one and one.address then open(one.address) end
end

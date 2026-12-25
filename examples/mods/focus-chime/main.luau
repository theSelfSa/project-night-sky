-- Focus chime: a chip on the island when one of your apps comes to the front.
-- Needs windows.read (the focus event) and island (the chip and the notice).
-- It counts how often each app came to the front in nightsky.store, so the
-- count lasts across restarts, and its "reset" command (the action
-- mod:focus-chime:reset, on any key or wheel) starts the counts again.

local last_exe = ""
local quiet_until = 0

local function watched(exe: string): boolean
	local apps = nightsky.settings.apps
	if #apps == 0 then
		return true
	end
	for _, app in apps do
		if string.lower(app) == string.lower(exe) then
			return true
		end
	end
	return false
end

nightsky.on("focus", function(w)
	-- The same app again (another of its windows, a new title) isn't news.
	if w.exe == last_exe then
		return
	end
	last_exe = w.exe
	if not watched(w.exe) then
		return
	end
	local now = nightsky.time()
	if now < quiet_until then
		return
	end
	quiet_until = now + nightsky.settings.quiet_ms

	local counts = nightsky.store.get("counts") or {}
	local key = string.lower(w.exe)
	counts[key] = (counts[key] or 0) + 1
	nightsky.store.set("counts", counts)

	local name = if w.program ~= "" then w.program else w.exe
	local words = string.gsub(nightsky.settings.message, "{(%a+)}", function(word)
		if word == "app" then
			return name
		elseif word == "count" then
			return tostring(counts[key])
		end
		return nil
	end)
	if nightsky.settings.style == "chip" then
		nightsky.chip(words, { icon = "apps" })
	else
		nightsky.notify(words, if nightsky.settings.with_title then w.title else nil)
	end
end)

nightsky.on("command", function(c)
	if c.name == "reset" then
		nightsky.store.set("counts", nil)
		nightsky.log("counts reset")
	end
end)

nightsky.on("settings", function(change)
	-- A new list or style counts from the next app that comes to the front.
	last_exe = ""
end)

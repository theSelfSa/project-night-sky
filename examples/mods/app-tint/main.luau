-- App tint: a coloured wash or frame over the apps you choose, while they're in front.
-- Needs windows.read (focus), overlay (the drawing) and input.hotkeys (the on/off key).
-- The tint follows the window, and Project Night Sky hides it while the window is minimized.

local on = true
local tint = nil -- the overlay, while a listed app is in front

local function listed(exe: string): boolean
	for _, app in nightsky.settings.apps do
		if string.lower(app) == string.lower(exe) then
			return true
		end
	end
	return false
end

local function paint(window_id: number)
	local s = nightsky.settings
	if not tint then
		tint = nightsky.overlay.new({ window = window_id, inset = 0 })
	else
		tint:move({ window = window_id, inset = 0 })
	end
	local w, h = tint:size()
	tint:clear()
	if s.mode == "wash" then
		tint:rect({ x = 0, y = 0, w = w, h = h, fill = s.colour })
	else
		tint:rect({ x = 0, y = 0, w = w, h = h, stroke = s.colour, width = s.frame_px })
	end
	tint:present()
	tint:show(true)
end

local function clear()
	if tint then
		tint:show(false)
	end
end

nightsky.on("focus", function(w)
	if on and listed(w.exe) then
		paint(w.id)
	else
		clear()
	end
end)

nightsky.on("hotkey", function(k)
	if k.key == "toggle" then
		on = not on
		local w = nightsky.focus()
		if on and listed(w.exe) then
			paint(w.id)
		else
			clear()
		end
	end
end)

nightsky.on("settings", function()
	local w = nightsky.focus()
	if on and listed(w.exe) then
		paint(w.id)
	else
		clear()
	end
end)

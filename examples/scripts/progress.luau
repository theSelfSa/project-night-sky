-- A live activity of your own: a key starts it, the knob moves it along, and
-- its Finish button (or the key again) ends it. On a key and the knob:
--   top_middle = "script:progress"
--   knob_turn = "script:progress"
-- Turning calls this with -1 or +1 and a key with nil. A button's name comes
-- back as the input, so Finish calls this with "finish".

local percent = nil

return function(input)
	if percent == nil then
		-- Nothing going: a key starts it; a turn or an old button does nothing.
		if input ~= nil then
			return
		end
		percent = 0
		nightsky.activity.start("steps", {
			title = "Steps",
			detail = "Turn the knob to move it along",
			icon = "check",
			percent = 0,
			actions = {
				{ label = "Finish", icon = "check", name = "finish" },
				{ label = "Put away", icon = "close", name = "hide" },
			},
		})
	elseif input == nil or input == "finish" then
		nightsky.activity.finish("steps", { detail = `Finished at {percent}%` })
		percent = nil
	else
		percent = math.clamp(percent + input * 10, 0, 100)
		nightsky.activity.update("steps", { percent = percent, detail = `{percent / 10} of 10 steps` })
	end
end

-- A knob that steps through a list and says where it is. On a knob:
--   knob_turn = "script:stepper"
-- Turning calls this with -1 or +1; a key calls it with nil (here: back to the start).
-- Locals at the top keep their value between calls until the file changes.

local items = { "Draft", "Review", "Final" }
local at = 1

return function(step)
	if step == nil then
		at = 1
	else
		at = math.clamp(at + step, 1, #items)
	end
	nightsky.notify(items[at], `{at} of {#items}`)
end

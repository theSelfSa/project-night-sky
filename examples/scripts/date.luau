-- Types today's date. Put it on a key:  top_middle = "script:date"
-- Text after the name comes in as `input`, so this one types the time as well:  top_right = "script:date:time"
return function(input)
	if input == "time" then
		nightsky.text(os.date("%Y-%m-%d %H:%M"))
	else
		nightsky.text(os.date("%Y-%m-%d"))
	end
end

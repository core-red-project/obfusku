local function make(d) if d==0 then return false end return {make(d-1),make(d-1)} end
local function count(t) if not t then return 1 end return count(t[1])+count(t[2]) end
local a=0 for i=1,50 do a=a+count(make(15)) end print(a)

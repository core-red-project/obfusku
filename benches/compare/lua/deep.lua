local function s(n) if n==0 then return 0 end return n+s(n-1) end
local ok,r=pcall(s,200000) print(ok and r or "stack overflow")

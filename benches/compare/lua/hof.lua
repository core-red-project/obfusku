local function map(t,f) local r={} for i=1,#t do r[i]=f(t[i]) end return r end
local function filter(t,f) local r={} for i=1,#t do if f(t[i]) then r[#r+1]=t[i] end end return r end
local function reduce(t,f,a) for i=1,#t do a=f(a,t[i]) end return a end
local xs={} for i=0,999999 do xs[#xs+1]=i end
print(reduce(filter(map(xs,function(n) return n*2 end),function(n) return n%3==0 end),function(a,n) return a+n end,0))

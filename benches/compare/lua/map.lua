local function main() local m={} for i=0,199999 do m[i]=i end local a=0 for i=0,199999 do a=a+(m[i] or 0) end print(a) end main()

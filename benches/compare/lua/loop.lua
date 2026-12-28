local function main() local i,acc=0,0 while i~=10000000 do acc=acc+i%7; i=i+1 end print(acc) end main()

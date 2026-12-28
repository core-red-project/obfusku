local function main() local a={} for i=0,999 do a[i]=0 end for i=0,999999 do a[i%1000]=a[i%1000]+1 end print(a[7]) end main()

def main
  a=Array.new(1000,0); i=0
  while i<1000000; a[i%1000]+=1; i+=1; end
  puts a[7]
end
main

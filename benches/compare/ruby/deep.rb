def s(n) = n==0 ? 0 : n+s(n-1)
begin; p s(200000); rescue SystemStackError; puts "SystemStackError"; end

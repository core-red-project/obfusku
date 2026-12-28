p (0...1000000).to_a.map{|n| n*2}.select{|n| n%3==0}.reduce(0){|a,n| a+n}

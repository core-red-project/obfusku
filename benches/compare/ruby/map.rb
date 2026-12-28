m={}; 200000.times{|i| m[i]=i}; a=0; 200000.times{|i| a+=m.fetch(i,0)}; p a

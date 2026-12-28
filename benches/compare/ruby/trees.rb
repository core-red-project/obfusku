def make(d) = d==0 ? nil : [make(d-1), make(d-1)]
def count(t) = t.nil? ? 1 : count(t[0])+count(t[1])
a=0; 50.times{a+=count(make(15))}; p a

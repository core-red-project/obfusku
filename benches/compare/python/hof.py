from functools import reduce
xs = list(map(lambda n: n*2, range(1000000)))
ys = list(filter(lambda n: n%3==0, xs))
print(reduce(lambda a,n: a+n, ys, 0))

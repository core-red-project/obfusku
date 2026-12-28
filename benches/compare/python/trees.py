def make(d): return None if d==0 else (make(d-1), make(d-1))
def count(t): return 1 if t is None else count(t[0])+count(t[1])
print(sum(count(make(15)) for _ in range(50)))

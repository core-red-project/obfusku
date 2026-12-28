import sys
def s(n): return 0 if n==0 else n+s(n-1)
try: print(s(200000))
except RecursionError: print("RecursionError")

def main():
    m={}
    for i in range(200000): m[i]=i
    print(sum(m.get(i,0) for i in range(200000)))
main()

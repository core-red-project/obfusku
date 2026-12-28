def main():
    a=[0]*1000
    for i in range(1000000): a[i%1000]+=1
    print(a[7])
main()

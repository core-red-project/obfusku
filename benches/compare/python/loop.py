def main():
    i = acc = 0
    while i != 10000000:
        acc += i % 7; i += 1
    print(acc)
main()

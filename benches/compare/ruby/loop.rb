def main
  i = 0; acc = 0
  while i != 10000000
    acc += i % 7; i += 1
  end
  puts acc
end
main

def custom_open(path): pass
open("above.txt")
def init():
    global open, counter
    open = custom_open
    counter = 1
def read(): return open("b.txt"), input()
init()
open("a.txt")
counter = 0
print(counter)

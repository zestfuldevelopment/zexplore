class Box:
    size: int
class Crate:
    sizes: int
def make(table, kind):
    table[kind](size=1)
    table[kind](colour=2)

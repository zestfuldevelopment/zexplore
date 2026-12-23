class Pair: pass
class Item: pass
def f():
    type Item[T] = list[T]
    return Item
type Plain = list[Pair]
def g(x: Plain): pass

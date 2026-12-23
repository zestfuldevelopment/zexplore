from typing import overload
class Item: pass
@overload
def f[Item](x: Item) -> Item: ...
def f(x): return x
Other = 42
def g[Other](x: Other = Other): pass
class Outer:
    class Item: pass
    def h[T](self, x: Item) -> Item: pass
    def k(self, x: T) -> Item:
        Item = 1

import sys
class Base:
    size = 1
    sizes = 1
class Sub(Base):
    if sys.argv:
        size = 2
        sizes = 2
    sizes = 3
    def go(self): return self.size, self.sizes
class Alone:
    if sys.argv:
        size = 2
    else:
        size = 3
    both = size
    def go(self): return self.size
Sub.size

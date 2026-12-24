import sys
def pick(): pass
class Base:
    def step(self): pass
    def stop(self): pass
    def run(self): self.step(); self.stop()
class Sub(Base):
    if sys.argv:
        def step(self): pass
    def go(self): self.step(); self.stop()
Sub().step()
class Outer:
    if sys.argv:
        def pick(): pass
    val = pick()
class Two:
    if sys.argv:
        def open(self): pass
    else:
        def open(self): pass
class Child(Two):
    def open(self): pass
class Alone:
    if sys.argv:
        def lone(self): pass
Alone().lone()

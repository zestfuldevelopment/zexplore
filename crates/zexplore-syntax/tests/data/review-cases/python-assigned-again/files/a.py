class F:
    def read(self): pass
class M:
    def read(self): pass
def two():
    s = F()
    s.read()
    s = M()
    s.read()
def maybe(cond, other):
    s = other
    if cond:
        s = M()
    s.read()
def from_within():
    s = F()
    def swap():
        nonlocal s
        s = M()
    swap()
    s.read()
def added(x):
    s = F()
    s += x
    s.read()
def imported():
    s = F()
    import b as s
    s.read()
def once():
    s = F()
    s.read()

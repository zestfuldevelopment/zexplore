import dataclasses
@dataclasses.dataclass
class One:
    a: int
class Old:
    def __init__(self): pass
@dataclasses.dataclass
class Two(Old):
    a: int
One(a=1)
Two(a=1)

import dataclasses
import dataclasses as dc
from dataclasses import dataclass, field, KW_ONLY
from dataclasses import dataclass as record
from typing import ClassVar
from outside import Base
from own import dataclass as made
@dataclass
class Options:
    depth: int
    depths: int = 1
@dataclasses.dataclass(frozen=True)
class Dotted:
    depth: int
@record()
class Renamed:
    depth: int = field(default=1)
@dc.dataclass
class Short:
    depth: int
@made
class Made:
    depth: int
class Plain:
    depth: int
@dataclass
class Written:
    depth: int
    def __init__(self, depth): pass
@dataclass(init=False)
class Bare:
    depth: int
@dataclass
class Parts:
    depth: int = field(init=False)
    width: int = field(init=True)
    count: ClassVar[int] = 1
    size = 2
    opts: int = field(**{})
@dataclass
class Child(Options):
    more: int = 0
@dataclass
class Far(Base):
    near: int = 0
@dataclass
class Farther(Far):
    last: int = 0
@dataclass
class Under(Written):
    top: int = 0
class Undecorated(Options): pass
@dataclass
class Twice:
    depth: int = 1
    if Options:
        depth: int = field(init=False)
def run():
    Options(depth=1, depths=2)
    Dotted(depth=1)
    Renamed(depth=1)
    Short(depth=1)
    Made(depth=1)
    Plain(depth=1)
    Written(depth=1)
    Bare(depth=1)
    Parts(depth=1, width=2, count=3, size=4, opts=5)
    Child(depth=1, more=2)
    Far(near=1)
    Farther(near=1, last=2)
    Under(depth=1, top=2)
    Undecorated(depth=1)
    Twice(depth=1)

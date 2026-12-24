import dataclasses
from dataclasses import dataclass, field, InitVar
from dataclasses import InitVar as IV
from typing import ClassVar as CV
from outside import Base, mixins, opts
from own import field as made, Meta
@dataclass
class Init:
    a: InitVar[int]
    b: dataclasses.InitVar[int] = 1
    c: IV[int] = 1
    d: "InitVar[int]" = 1
    e: CV[int] = 1
    f: int = made()
    g: int = dataclasses.field(default=1)
@dataclass
class Unpacked(**opts):
    a: int
class WithMeta(metaclass=Meta): pass
class WithNew:
    def __new__(cls, **k): return None
class WithInit(metaclass=Meta):
    def __init__(self): pass
@dataclass
class UnderMeta(WithMeta):
    a: int
@dataclass
class UnderNew(WithNew):
    a: int
@dataclass
class UnderInit(WithInit):
    a: int
@dataclass
class Star(*mixins):
    a: int
@dataclass
class Called(Base()):
    a: int
@dataclass
class Plain(object):
    a: int
@dataclass
class OwnNew:
    a: int
    def __new__(cls, **k): return None
@dataclass
class Ext(Base):
    a: int
class Hook:
    def __init_subclass__(cls):
        cls.__new__ = made
@dataclass
class UnderHook(Hook):
    a: int
@dataclass
class Good:
    a: int
Init(a=1, b=1, c=1, d=1, e=1, f=1, g=1)
Unpacked(a=1)
UnderMeta(a=1)
UnderNew(a=1)
UnderInit(a=1)
Star(a=1)
Called(a=1)
Plain(a=1)
OwnNew(a=1)
Ext(a=1)
UnderHook(a=1)
Good(a=1)
IA = InitVar[int]
@dataclass
class More:
    a: IA
    field: int = 1
    b: int = field(default=1)
@dataclass
class Real:
    a: int = field(default=1)
More(a=1, b=1)
Real(a=1)
Made = opts
HELD = {}
@dataclass
class OfMade(Made):
    a: int
@dataclass
class OfHeld(HELD["k"]):
    a: int
class Between(Made): pass
@dataclass
class Through(Between):
    a: int
OfMade(a=1)
OfHeld(a=1)
Through(a=1)

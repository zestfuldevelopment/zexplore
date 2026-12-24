from own import dataclass
from dataclasses import dataclass
from a import Options
@dataclass
class Last:
    depth: int
def dataclass(cls): return cls
@dataclass
class After:
    depth: int
if Options:
    from dataclasses import dataclass as maybe
else:
    from own import dataclass as maybe
@maybe
class Open:
    depth: int
@dataclass
@print
class Both:
    depth: int
Last(depth=1)
After(depth=1)
Open(depth=1)
Both(depth=1)
Options(depth=1)
Options = Last
Options(depth=1)
if Last:
    @dataclass
    class Either:
        depth: int
else:
    @dataclass
    class Either:
        depth: int
Either(depth=1, depths=2)

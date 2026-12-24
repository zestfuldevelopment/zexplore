from dataclasses import dataclass
@dataclass
class Options:
    depth: int
@dataclass
class OptionsLine:
    depth: int
Options(depth=1)
OptionsLine(depth=1)

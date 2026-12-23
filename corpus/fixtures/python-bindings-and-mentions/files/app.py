from dataclasses import dataclass

try:
    from fast import parse_config
except ImportError:
    def parse_config(text):
        return len(text) + 1

HOOKS = ["fast.parse_config_line"]


@dataclass
class Options:
    depth: int = 0
    width: int = 0


def load(text):
    return parse_config(text)


def shadowed(text):
    parse_config = len
    return parse_config(text)


def start():
    return deepen(Options(depth=2))


def deepen(chosen: Options):
    return chosen.depth + 1

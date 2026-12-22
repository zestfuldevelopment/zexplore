import legacy
from config import parse_config


def load():
    return parse_config("a")


def load_legacy():
    return legacy.parse_config("b")


# parse_config is mentioned in this comment but not called.
def shadowed():
    parse_config = len
    return parse_config("c")


HANDLERS = {"legacy": legacy.parse_config}


def run(key):
    return HANDLERS[key]("d")


def reflect(module, name):
    return getattr(module, name)("e")

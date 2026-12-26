from compat import legacy


def parse():
    return 7


def parse_old():
    return legacy()


def helper():
    return 1


class Shape:
    def __init__(self):
        self.size = helper()

    def read(self):
        return parse()


def make():
    return Shape()


def decorate(fn):
    return fn


@decorate
def job():
    return 3


def spare():
    return 9

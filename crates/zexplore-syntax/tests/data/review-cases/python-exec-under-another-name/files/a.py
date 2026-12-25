import builtins
from builtins import exec as run


class Box:
    def exec(self, text):
        pass


def go(box: Box, text):
    builtins.exec(text)
    run(text)
    box.exec(text)

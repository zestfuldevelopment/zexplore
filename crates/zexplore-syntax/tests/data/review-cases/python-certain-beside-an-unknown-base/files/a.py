from typing import Generic, TypeVar

T = TypeVar("T")


def make_base():
    return object


class Plain:
    def make(self):
        pass

    def run(self):
        self.make()


class First(Plain, make_base()):
    pass


class Typed(Plain, Generic[T]):
    def go(self):
        self.make()


class Meta(Plain, metaclass=type):
    def go(self):
        self.make()


class Plains:
    def make(self):
        pass


class Sub[T](Plain, item=T):
    def go(self):
        self.make()

from typing import Generic, TypeVar

T = TypeVar("T")


def make_base():
    return object


class Up:
    val = 1

    def make(self):
        pass

    def run(self):
        self.make()
        return self.val


class Called(make_base(), Up):
    pass


class Star:
    def make(self):
        pass

    def run(self):
        self.make()


class Starred(*[object], Star):
    pass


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


class Attr(make_base().Plain):
    def go(self):
        self.make()
        super().make()


class Either(Plain if T else Star):
    def go(self):
        self.make()


class Part(make_base()[T], Star):
    def go(self):
        self.make()


class Plains:
    def make(self):
        pass


class Sub[T](Plain, item=T):
    def go(self):
        self.make()


REGISTRY = {}


class Held:
    def make(self):
        pass

    def run(self):
        self.make()


class Taken(REGISTRY["k"], Held):
    pass


Made = make_base()


class Kept:
    def make(self):
        pass

    def run(self):
        self.make()


class Named(Made, Kept):
    pass


class Near(Made):
    pass


class Far(Made):
    def make(self):
        pass

    def run(self):
        self.make()


class Both(Near, Far):
    pass


class NearKey(REGISTRY["near"]):
    pass


class FarKey(REGISTRY["far"]):
    def make(self):
        pass

    def run(self):
        self.make()


class BothKeys(NearKey, FarKey):
    pass


class Last:
    def make(self):
        pass

    def run(self):
        self.make()


class Joined(REGISTRY["first"], REGISTRY["second"], Last):
    pass


Again = make_base()


class NearAgain(Again):
    pass


Again = make_base()


class FarAgain(Again):
    def make(self):
        pass

    def run(self):
        self.make()


class BothAgain(NearAgain, FarAgain):
    pass

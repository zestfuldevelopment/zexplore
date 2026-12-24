from b import brought


def target(self=None):
    pass


def targets(self=None):
    pass


class Up:
    def make(self):
        pass

    def draw(self):
        pass

    def load(self):
        pass

    def stay(self):
        pass

    @classmethod
    def open(cls):
        pass

    def run(self):
        self.make()
        self.draw()
        self.load()
        self.stay()

    @classmethod
    def go(cls):
        cls.open()


class Low(Up):
    make = target
    draw = lambda self: targets()
    load = brought
    open = target

    def stay(self):
        pass


class Other:
    stay = target

    def make(self):
        pass

    def run(self):
        self.make()


class Base:
    val = 1

    def shut(self):
        pass


class Left(Base):
    def run(self):
        super().shut()
        return super().val


class Right(Base):
    val = 2
    shut = target


class Both(Left, Right):
    pass


class Plain(Base):
    def run(self):
        super().shut()


class Below(Plain):
    shut = target


class Top:
    def make(self):
        pass

    def stay(self):
        pass

    def run(self):
        self.make()
        self.stay()


class Side:
    make = target


class Mixed(Side, Top):
    pass


class Last:
    def make(self):
        pass

    def run(self):
        self.make()


class After(Last, Side):
    pass

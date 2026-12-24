from elsewhere import External


class Base:
    val = 1

    def make(self):
        pass


class Up(Base):
    val = 2

    def make(self):
        super().make()
        return super().val

    def run(self):
        self.make()

    @classmethod
    def all(cls):
        cls.make(cls())


class Mixed(External, Up):
    pass


class Last(Base):
    val = 3

    def make(self):
        super().make()
        return super().val

    def run(self):
        self.make()

    @classmethod
    def all(cls):
        cls.make(cls())


class After(Last, External):
    pass


class Side(External, Base):
    pass


class Diamond(Base):
    def make(self):
        super().make()
        return super().val

    def run(self):
        self.make()


class Both(Diamond, Side):
    pass


class Other:
    def make(self):
        pass

    def run(self):
        self.make()


Up.make(Up())


class Plain(Base):
    def read(self):
        return super().val


class Held(Base):
    val = 4


class Joined(Plain, Held):
    pass

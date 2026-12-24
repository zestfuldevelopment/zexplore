from outside import Ext


class Up:
    size = 1

    def make(self):
        pass

    def run(self):
        self.make()

    def read(self):
        return self.size

    @classmethod
    def build(cls):
        pass

    @classmethod
    def every(cls):
        cls.build()


class Mid(Up):
    def make(self):
        super().make()


class Side(Up):
    def make(self):
        pass


Mixed = mix(Mid)


class Low(Mixed):
    size = 2

    def make(self):
        pass

    @classmethod
    def build(cls):
        pass


class Direct(mix(Up)):
    def make(self):
        pass


class Beside:
    def make(self):
        pass


class Both(Mixed, Side):
    pass


class Behind(Mixed, Beside):
    pass


class Maker:
    def maker(self):
        pass

    def paint(self):
        pass

    def render(self):
        pass

    def go(self):
        self.maker()
        self.paint()
        self.render()


class Known(Maker):
    pass


class Failed(Exception):
    def paint(self):
        pass


class View(Ext):
    def render(self):
        pass


class Alone:
    def make(self):
        pass

    def run(self):
        self.make()


class Holds:
    def load(self):
        pass

    def run(self):
        self.load()


def target():
    pass


class Field(mix(Holds)):
    load = target


Alone().run()

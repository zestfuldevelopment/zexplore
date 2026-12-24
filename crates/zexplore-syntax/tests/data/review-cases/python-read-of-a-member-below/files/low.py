from up import Up


class Low(Up):
    val = 2
    lone = 2

    @property
    def size(self):
        return 2

    def make(self):
        pass

    def swapped(self, other):
        self.turn = other
        self.wide = 2

    def fill(self):
        self.held = 3
        return [self.val, self.far, self.held]


class Lower(Low):
    far = 2
    val = 3


class Side:
    vals = 4


class Both(Side, Up):
    pass

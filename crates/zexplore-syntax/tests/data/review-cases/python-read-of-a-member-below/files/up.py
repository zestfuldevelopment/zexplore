class Up:
    val = 1
    vals = 1
    held = 1
    far = 1

    @property
    def size(self):
        return 1

    @size.setter
    def size(self, to):
        pass

    def make(self):
        pass

    def turn(self):
        pass

    @property
    def wide(self):
        return 1

    @wide.setter
    def wide(self, to):
        pass

    def read(self):
        return [self.val, self.vals, self.size, self.make, self.far, self.held, self.lone]

    def write(self):
        self.val = 2
        self.vals = 2
        self.size = 2

    def call(self):
        self.val()
        self.size()
        self.make()

    def swap(self):
        self.turn()
        return [self.turn, self.wide]

    @classmethod
    def sort(cls):
        return [cls.val, cls.vals]


class Other:
    val = 1
    size = 1

    def read(self):
        return [self.val, self.size]


Up.val
Up().val

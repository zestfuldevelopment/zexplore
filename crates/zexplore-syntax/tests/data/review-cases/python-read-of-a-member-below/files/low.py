from up import Up


class Low(Up):
    val = 2
    lone = 2

    @property
    def size(self):
        return 2

    def make(self):
        pass

    def fill(self):
        self.held = 3
        return [self.val, self.far, self.held]


class Lower(Low):
    far = 2
    val = 3

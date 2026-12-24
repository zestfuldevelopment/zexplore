class Box:
    @property
    def value(self): pass
    @value.setter
    def value(self, given): pass
    @property
    def size(self): pass
    @property
    def held(self): pass
    @held.setter
    def held(self, given): pass
    @property
    def depth(self): pass
    @depth.setter
    def depth(self, given): pass
    def read(self):
        return (self.value, self.size, self.held, self.depth)
def fill(box: Box, other, kind: type[Box]):
    box.value = 1
    box.size = 1
    made = Box()
    made.value = 2
    setattr(made, "value", 3)
    other.held = 1
    kind.depth = 1

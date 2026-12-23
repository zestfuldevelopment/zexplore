class Box:
    @property
    def value(self): pass
    @property
    def values(self): pass
    @property
    def size(self): pass
    @property
    def sizes(self): pass
    @classmethod
    def patch(cls):
        cls.value = 1
    def read(self):
        self.values = 2
        return (self.value, self.values, self.size, self.sizes)
Box.size = 1
setattr(Box, "sizes", 1)

class Box:
    @property
    def value(self): pass
    @property
    def values(self): pass
    @classmethod
    def patch(cls):
        cls.value = 1
    def read(self):
        return self.value
    def read_all(self):
        self.values = 2
        return self.values

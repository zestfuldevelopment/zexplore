class Box:
    @property
    def value(self):
        return self.held()
    @value.setter
    def value(self, given):
        self.store(given)
    def held(self): pass
    def store(self, given): pass
    @value.deleter
    def value(self):
        self.held()
    def grow(self):
        self.value = self.value + 1
    def values(self): pass
class Bag:
    def value(self): pass
    def values(self):
        self.value()

from abc import ABCMeta
class Meta(type):
    def reset(self):
        self.value = 1
class Deep(Meta):
    def reset(self):
        self.size = 1
class Outside(ABCMeta):
    def reset(self):
        self.count = 1
class Box(metaclass=Meta):
    @property
    def value(self): pass
    @property
    def values(self): pass
    @property
    def size(self): pass
    @property
    def count(self): pass
    def reset(self):
        self.values = 1
    def read(self):
        return (self.value, self.values, self.size, self.count)

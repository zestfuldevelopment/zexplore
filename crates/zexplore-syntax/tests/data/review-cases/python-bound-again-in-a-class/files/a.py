class Box:
    def open(self): pass
    def open(self): pass
    def close(self): pass
    close = print
    def run(self):
        self.open()
        self.close()
class Bag:
    def open(self): pass
    if print:
        def open(self): pass
    def run(self):
        self.open()
Box().open()
class Low(Box):
    def run(self):
        super().open()
        super().close()
class Lower(Low):
    def close(self): pass
def tool(): pass
tool = print
tool.open()
class Root:
    def shut(self): pass
    def show(self): pass
    def run(self):
        self.shut()
        self.show()
class Leaf(Root):
    def shut(self): pass
    shut = print

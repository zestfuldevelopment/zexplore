class A:
    def __init__(self, f):
        self.read = f
    def read(self): pass
    def close(self): pass
    def run(self):
        self.read()
        later = self.read
        A.read(self)
        self.close()

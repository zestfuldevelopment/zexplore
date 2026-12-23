class A:
    def read(self): pass
    def close(self): pass
    def run(self):
        self.read()
        self.close()
class B(A):
    def __init__(self, f):
        self.read, x = f, 1

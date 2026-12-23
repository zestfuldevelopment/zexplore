class A:
    def read(self): pass
    def close(self): pass
    def run(self):
        self.read()
        self.close()
class Other:
    def __init__(self):
        self.read = 1

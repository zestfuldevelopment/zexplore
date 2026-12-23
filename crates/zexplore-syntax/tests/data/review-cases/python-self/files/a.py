class A:
    def helper(self): pass
    @staticmethod
    def s(self): self.helper()
    def run(self):
        def inner(self): self.helper()
        f = lambda self: self.helper()
        def closure(): self.helper()
def helper(): pass

class A:
    def m(self): pass
class B(A):
    def go(self): self.m()
    def up(self): super().m()
class C(A):
    def m(self): pass
class D(B, C):
    def run(self): self.m()
class E(D):
    def run(self): super().m()

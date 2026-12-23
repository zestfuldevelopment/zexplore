import ext
from ext import CustomMeta as object
from make import make_meta, bases
Made = make_meta()
class Box:
    @property
    def a(self): pass
    @property
    def aa(self): pass
    @property
    def b(self): pass
    @property
    def bb(self): pass
    @property
    def c(self): pass
    @property
    def cc(self): pass
    @property
    def d(self): pass
    @property
    def dd(self): pass
    @property
    def e(self): pass
    @property
    def ee(self): pass
    @property
    def f(self): pass
    @property
    def ff(self): pass
    @property
    def g(self): pass
    @property
    def gg(self): pass
    @property
    def h(self): pass
    @property
    def hh(self): pass
    @property
    def i(self): pass
    @property
    def ii(self): pass
    @property
    def j(self): pass
    @property
    def jj(self): pass
    @property
    def k(self): pass
    @property
    def kk(self): pass
    @property
    def l(self): pass
    @property
    def ll(self): pass
    @property
    def m(self): pass
    @property
    def mm(self): pass
    @property
    def n(self): pass
    @property
    def nn(self): pass
    @property
    def o(self): pass
    @property
    def oo(self): pass
    def read(self):
        self.a, self.aa
        self.b, self.bb
        self.c, self.cc
        self.d, self.dd
        self.e, self.ee
        self.f, self.ff
        self.g, self.gg
        self.h, self.hh
        self.i, self.ii
        self.j, self.jj
        self.k, self.kk
        self.l, self.ll
        self.m, self.mm
        self.n, self.nn
        self.o, self.oo
class SetsA(ext.Warning):
    def reset(self):
        self.a = 1
class SetsB(object):
    def reset(self):
        self.b = 1
class SetsC(make_meta()):
    def reset(self):
        self.c = 1
class SetsD(*bases):
    def reset(self):
        self.d = 1
class SetsE((type)):
    def reset(self):
        self.e = 1
class SetsF(Made):
    def reset(self):
        self.f = 1
class SetsG:
    @classmethod
    def reset(self):
        self.g = 1
class SetsH:
    def __init_subclass__(self):
        self.h = 1
class SetsI:
    def __new__(self):
        self.i = 1
class SetsJ:
    def reset(self):
        self.j = 1
    reset = classmethod(reset)
class SetsK:
    def reset(self):
        self = type(self)
        self.k = 1
def SetsL(target: Box):
    def patch():
        global target
        target.l = 1
class SetsM(ValueError, metaclass=ext.Meta):
    def reset(self):
        self.m = 1
class SetsN:
    def reset(self):
        self.n = 1
def SetsO(target: Box):
    def patch():
        target.o = 1
target = Box

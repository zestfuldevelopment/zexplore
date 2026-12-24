import dataclasses
def field(**k): return dataclasses.field(init=False)
class Meta(type):
    def __call__(cls, **k): return None

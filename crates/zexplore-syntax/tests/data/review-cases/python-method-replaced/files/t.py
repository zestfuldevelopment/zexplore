from a import A
def patch(obj, f, name):
    obj.read = f
    setattr(A, "seek", f)
    setattr(obj, name, f)

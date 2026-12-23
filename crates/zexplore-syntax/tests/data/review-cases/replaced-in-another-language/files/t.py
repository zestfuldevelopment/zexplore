def patch(obj, f):
    obj.read = f
    obj.close = f

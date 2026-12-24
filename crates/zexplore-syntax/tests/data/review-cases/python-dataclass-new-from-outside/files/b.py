def wrap(klass):
    klass.__new__ = print
    return klass

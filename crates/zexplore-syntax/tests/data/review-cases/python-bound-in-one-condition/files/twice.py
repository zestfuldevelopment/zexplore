import sys
if sys.argv:
    from other import pick
elif sys.path:
    from other import pick
def late(): return pick()

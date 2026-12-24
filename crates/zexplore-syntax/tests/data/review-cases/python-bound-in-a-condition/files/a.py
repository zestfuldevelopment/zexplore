import sys
try:
    from other import pick
except ImportError:
    def pick(): pass
def late(): return pick()
pick()
if sys.argv:
    def picks(): pass
    picks()
else:
    def picks(): pass
picks()
def last(): pass
for _ in [1, 2]:
    last()
    def last(): pass

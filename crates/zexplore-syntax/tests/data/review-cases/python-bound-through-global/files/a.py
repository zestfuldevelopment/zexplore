def other(): pass
def pick(): pass
def picks(): pass
pick()
def swap():
    global pick
    pick = other
def look():
    global picks
    return picks()
pick()
def late(): return pick()
picks()

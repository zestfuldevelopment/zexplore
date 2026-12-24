def pick(): pass
pick()
def swap():
    def inner():
        global pick
        pick = 1
pick()

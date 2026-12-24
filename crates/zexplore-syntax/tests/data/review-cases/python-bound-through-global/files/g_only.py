def init():
    global pick, other
    from a import other as pick
    import a as other
def late():
    pick()
    register(other)
pick()

from b import run, limit
def ran(): pass
limits = 2
limit = 3
limit = 5
def clear():
    global run, ran
    run = None
    ran = None
def outer():
    limits = 10
    def swap():
        global limits
        limits = 4
        return limits
def reset():
    global run
    run()

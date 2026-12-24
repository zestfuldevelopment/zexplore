from other import pick
def other_name(): pass
def one(flag):
    def helper(): pass
    def helpers(): pass
    if flag:
        helper = print
    helpers()
    return helper()
def two(flag):
    from other import pick
    if flag:
        pick = print
    return pick()

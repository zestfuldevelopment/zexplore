import shapes
class Color:
    RED = 1
    GREEN = 2
class Other:
    RED = 3
def f(c):
    match c:
        case Color.RED:
            pass
        case Other.RED:
            pass
        case {Color.GREEN: _}:
            pass
        case shapes.Point():
            pass

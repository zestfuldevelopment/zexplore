from shapes import Shape, Side, Square


def area(width, height):
    return width * height


def total(square: Square):
    return square.area() + area(2, 3)


def is_left(side):
    return side is Side.LEFT


def make():
    return Shape.create()


def measure(thing):
    return thing.area()

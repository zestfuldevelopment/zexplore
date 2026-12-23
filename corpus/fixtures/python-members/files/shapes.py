from enum import Enum


class Side(Enum):
    LEFT = "left"
    RIGHT = "right"


class Shape:
    sides = 0

    @staticmethod
    def create():
        return Shape()

    def area(self):
        return self.sides

    def describe(self):
        return self.area() + Shape.sides


class Square(Shape):
    def area(self):
        return super().area() * 2

    def label(self):
        return self.describe()

    def areas(self, count):
        return [self.area() for _ in range(count)]

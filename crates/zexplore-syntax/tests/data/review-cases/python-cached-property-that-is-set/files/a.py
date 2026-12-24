from functools import cached_property

from django.utils import functional


class Up:
    @cached_property
    def val(self):
        return 1

    @functional.cached_property
    def held(self):
        return 1

    @cached_property
    def vals(self):
        return 1

    @property
    def size(self):
        return 1

    @size.setter
    def size(self, to):
        pass

    def read(self):
        return [self.val, self.held, self.vals, self.size]


class Low(Up):
    def fill(self):
        self.val = 2
        self.held = 2
        self.size = 2


class Other:
    @cached_property
    def vals(self):
        return 1

    def read(self):
        return self.vals

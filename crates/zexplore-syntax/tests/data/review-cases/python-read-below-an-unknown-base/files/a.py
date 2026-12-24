from elsewhere import External


class Up:
    val = 1

    def read(self):
        return self.val


class Mixed(External, Up):
    pass


class Last:
    val = 1

    def read(self):
        return self.val


class After(Last, External):
    pass


class Other:
    val = 1

    def read(self):
        return self.val

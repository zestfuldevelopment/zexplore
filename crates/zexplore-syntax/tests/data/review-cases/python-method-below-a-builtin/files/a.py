class Name(str):
    def load(self):
        pass


class Other:
    def load(self):
        pass

    def save(self):
        pass


def run(x: str):
    x.load()
    x.save()

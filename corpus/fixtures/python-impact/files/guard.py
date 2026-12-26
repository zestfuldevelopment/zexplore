def opened():
    return 1


class Guard:
    def __enter__(self):
        return opened()

    def __exit__(self, exc_type, exc_value, traceback):
        return False

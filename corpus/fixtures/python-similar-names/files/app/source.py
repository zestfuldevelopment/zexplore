class FileSource:
    def read(self):
        return "file"


class MemorySource:
    def read(self):
        return "memory"


def read_any(source):
    return source.read()


def read_memory():
    return MemorySource().read()

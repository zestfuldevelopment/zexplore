def load(): pass
def save(): pass
def path(): pass
def run():
    load()
    save()
    path()
    seek()
class C:
    def __init__(self):
        self.path = 1
def seek(): pass
def swap(f):
    global seek
    seek = f

class Client:
    def __init__(self, retry=True): pass
    def retry(self): pass
class Row:
    retry: int = 0
def f():
    Client(retry=False)
    Row(retry=1)

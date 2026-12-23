class Box:
    @property
    def handler(self): pass
    def handlers(self): pass
    def run(self):
        self.handler()
        self.handlers()

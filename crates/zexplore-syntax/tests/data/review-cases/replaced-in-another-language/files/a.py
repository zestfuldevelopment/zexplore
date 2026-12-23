class A:
    def read(self): pass
    def seek(self): pass
    def run(self):
        self.read()
        self.seek()

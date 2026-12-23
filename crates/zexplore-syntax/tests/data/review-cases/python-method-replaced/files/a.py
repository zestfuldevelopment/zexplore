class A:
    def read(self): pass
    def close(self): pass
    def seek(self): pass
    def run(self):
        self.read()
        self.close()
        self.seek()

class A:
    def read(self): pass
    def seek(self): pass
    def tell(self): pass
    def wipe(self): pass
    def close(self): pass
    def run(self):
        self.read()
        self.seek()
        self.tell()
        self.wipe()
        self.close()

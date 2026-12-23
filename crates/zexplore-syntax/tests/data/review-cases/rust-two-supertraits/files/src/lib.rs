trait Read { fn close(&self) {} }
trait Write { fn close(&self) {} }
trait Both: Read + Write {
    fn run(&self) { self.close(); }
}

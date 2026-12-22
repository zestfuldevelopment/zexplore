pub trait Source {
    fn read(&self) -> String;
}

pub struct FileSource;
pub struct MemorySource;

impl Source for FileSource {
    fn read(&self) -> String {
        String::from("file")
    }
}

impl Source for MemorySource {
    fn read(&self) -> String {
        String::from("memory")
    }
}

pub fn read_any(source: &dyn Source) -> String {
    source.read()
}

pub fn read_memory() -> String {
    MemorySource.read()
}

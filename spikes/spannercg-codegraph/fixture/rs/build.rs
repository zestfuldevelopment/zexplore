// Harmless marker: it exists only if something executed this build script.
fn main() {
    std::fs::write("BUILD_MARKER", "executed").unwrap();
}

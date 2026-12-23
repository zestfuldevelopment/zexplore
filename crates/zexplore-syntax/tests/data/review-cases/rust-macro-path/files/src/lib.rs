mod m;
macro_rules! info { () => {} }
pub fn f() {
    tracing::info!();
    crate::m::info!();
    std::vec![1];
    vec![2];
    info!();
}

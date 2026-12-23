pub trait Make {}
pub trait Makes {}
pub struct Holder<T>(T);
impl<T> Holder<T>
where
    T: Make,
{
    pub fn f() {}
}

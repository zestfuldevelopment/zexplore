pub fn outer() {}
pub trait Shown {}
use Shown as _;
pub struct View<'outer>(&'outer str);
pub fn f<'outer>(x: &'outer str) -> Option<View<'outer>> {
    'outer: loop { break 'outer; }
    let _v = x.chars().collect::<Vec<_>>();
    outer();
    None
}

pub struct Item;
pub struct Items;
pub struct Box<Item>(Item);
impl<Item> Box<Item> {
    pub fn take(x: Item) -> Items { let _ = Item::default(); todo!() }
}
pub fn other(x: Item) {}

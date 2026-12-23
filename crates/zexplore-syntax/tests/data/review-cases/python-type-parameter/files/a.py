class Item: pass
class Items: pass
def first[Item](x: Item) -> Item:
    y: Item = x
    return y
class Box[Item]:
    held: Item
    def take(self, x: Item) -> Items:
        pass
def other(x: Item): pass
type Pair[Item] = list[Item]
type Plain = list[Item]

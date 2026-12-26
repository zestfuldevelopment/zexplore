fn parse() -> usize {
    7
}

fn parse_line() -> usize {
    parse()
}

#[test]
fn accepts_line() {
    let n = parse_line();
    assert_eq!(n, 7);
}

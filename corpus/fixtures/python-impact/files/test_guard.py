from guard import Guard


def test_guard():
    guard = Guard()
    with guard as active:
        assert active == 1

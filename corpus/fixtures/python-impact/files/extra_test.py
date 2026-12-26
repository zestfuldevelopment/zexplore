from bridge import unrelated


class TestShared:
    def test_number(self, shared):
        assert shared == 5


def check_bridge():
    return unrelated()


def test_bridge():
    assert check_bridge() == 2

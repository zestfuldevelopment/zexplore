import pytest

from core import make, parse_old


def test_shape():
    assert make()


@pytest.fixture
def value():
    return 3


def test_value(value):
    assert value == 3


def local_only():
    return 1

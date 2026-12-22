from .registry import traced


def parse_config(text):
    return len(text)


@traced
def parse_yaml(text):
    return len(text) + 1


def check(text):
    # parse_config("in a comment") is not a call.
    label = "parse_config(text)"
    return "é" not in label and parse_config(text) > 0

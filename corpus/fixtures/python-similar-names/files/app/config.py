from .registry import traced


@traced
def parse_config(text):
    if text.startswith("include "):
        return include(text[8:])
    return parse_config_line(text)


def include(rest):
    return parse_config(rest) + 1


def parse_config_line(line):
    return len(line.strip())


def unused_config():
    return 0

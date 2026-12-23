def parse_config(text):
    return parse_config_line(text) + 1


def parse_config_line(line):
    return len(line)


def unused_config():
    return 0

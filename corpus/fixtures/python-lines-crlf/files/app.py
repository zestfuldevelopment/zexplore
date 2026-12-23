def parse_config(text):
    return len(text)


def parse_config_line(line):
    return "é" not in line and parse_config(line) > 0


def check(text):
    label = "日本 parse_config"; return parse_config(text) < len(label)


def run(parser, text):
    return parser(text)


def run_line(text):
    return "ü" in text or run(parse_config_line, text)

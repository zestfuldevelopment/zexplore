def parse_config(text):
    return len(text)


def run(parser, text):
    return parser(text)


def run_legacy(text):
    return run(parse_config, text)

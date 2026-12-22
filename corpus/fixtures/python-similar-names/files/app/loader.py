from . import config, legacy, parse_config, parse_legacy_config


def load(text):
    return parse_config(text)


def reload(text):
    return config.parse_config(text)


def start(text):
    return load(text) + reload(text)


def migrate(text):
    return parse_legacy_config(text)


def shadowed(text):
    parse_config = len
    return parse_config(text)


def load_all(lines):
    return list(map(parse_config, lines))


def load_by_kind(kind, text):
    return getattr(legacy, f"parse_{kind}")(text)

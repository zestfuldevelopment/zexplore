class Plugin:
    pass


def parse_config(text):
    return len(text)


def parse_yaml(text):
    return len(text) + 1


def unused(text):
    return 0


def build(kind):
    plugin = Plugin()
    plugin.run = parse_config
    setattr(plugin, kind, parse_yaml)
    return plugin


def call(plugin, text):
    return plugin.run(text)

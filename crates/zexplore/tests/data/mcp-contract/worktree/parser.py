def parse_label(value):
    return value.strip()

def parse_labels(values):
    return [value.strip() for value in values]

def read_label(value):
    return parse_label(value)

def read_labels(values):
    return parse_labels(values)

def dispatch(name, value):
    return globals()[name](value)

import json
import sys
from a import fake
def put(name):
    setattr(json, name, fake)
sys.modules["extlib"] = made

def test(monkeypatch, obj, f):
    monkeypatch.setattr("a.A.read", f)
    monkeypatch.setattr(obj, name="seek", value=f)
    monkeypatch.setattr("a.A.tell", f, raising=False)
    object.__setattr__(obj, "wipe", f)
    monkeypatch.setattr("m.load", "text.save")

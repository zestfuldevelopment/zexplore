"""Check: the FETCH_WARN fetch mode warns on each lazy load and loads one instance."""

import pickle
import warnings

import django
from django.conf import settings

settings.configure(
    INSTALLED_APPS=["checkapp"],
    DATABASES={"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": ":memory:"}},
    DEFAULT_AUTO_FIELD="django.db.models.AutoField",
)
django.setup()

from django.core.exceptions import FieldFetchWarning  # noqa: E402
from django.db import connection  # noqa: E402
from django.db.models import FETCH_WARN  # noqa: E402
from django.test.utils import CaptureQueriesContext  # noqa: E402

from checkapp.models import Item, Owner, Profile  # noqa: E402


def observe(load):
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        with CaptureQueriesContext(connection) as queries:
            value = load()
    messages = [str(w.message) for w in caught if issubclass(w.category, FieldFetchWarning)]
    return value, messages, len(queries)


def lazy(load, value, field):
    got, messages, queries = observe(load)
    assert got == value, (got, value)
    assert len(messages) == 1 and field in messages[0], (field, messages)
    assert queries == 1, (field, queries)


def cached(load, value):
    got, messages, queries = observe(load)
    assert got == value and not messages and queries == 0, (got, messages, queries)


def main():
    with connection.schema_editor() as editor:
        for model in (Owner, Profile, Item):
            editor.create_model(model)
    for number in (1, 2):
        owner = Owner.objects.create(name=f"owner{number}")
        Profile.objects.create(owner=owner)
        Item.objects.create(title=f"item{number}", owner=owner)

    assert issubclass(FieldFetchWarning, Warning)

    items, messages, queries = observe(lambda: list(Item.objects.defer("title").fetch_mode(FETCH_WARN).order_by("pk")))
    assert not messages and queries == 1, (messages, queries)
    lazy(lambda: items[0].title, "item1", "Item.title")
    cached(lambda: items[0].title, "item1")
    # Only the instance being accessed is loaded, not the others of the result.
    lazy(lambda: items[1].title, "item2", "Item.title")

    lazy(lambda: items[0].owner.name, "owner1", "Item.owner")
    lazy(lambda: items[1].owner.name, "owner2", "Item.owner")

    # A lazily loaded related object keeps the mode, also across a reverse one-to-one.
    owner = items[0].owner
    lazy(lambda: owner.profile.owner_id, owner.pk, "Owner.profile")

    joined = Item.objects.select_related("owner").fetch_mode(FETCH_WARN).order_by("pk")[0]
    cached(lambda: joined.owner.name, "owner1")

    assert pickle.loads(pickle.dumps(FETCH_WARN)) is FETCH_WARN
    print("ok")


main()

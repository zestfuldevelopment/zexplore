"""Check: listurls --namespace keeps the URL patterns under a namespace chain."""

import io
import json
import sys

import django
from django.conf import settings
from django.core.management import CommandError, call_command
from django.http import HttpResponse
from django.urls import include, path


def view(request):
    return HttpResponse()


manage_patterns = [path("edit/", view, name="edit"), path("raw/", view)]
plain_patterns = [path("extra/", view, name="extra")]
blog_patterns = [
    path("", view, name="index"),
    path("manage/", include((manage_patterns, "manage"))),
    path("more/", include(plain_patterns)),
]
urlpatterns = [
    path("home/", view, name="home"),
    path("blog/", include((blog_patterns, "blog"))),
    path("blogging/", include(([path("", view, name="index")], "blogging"))),
]

BLOG = [
    ("/blog/", "blog:index"),
    ("/blog/manage/edit/", "blog:manage:edit"),
    ("/blog/manage/raw/", ""),
    ("/blog/more/extra/", "blog:extra"),
]
MANAGE = BLOG[1:3]
EVERYTHING = sorted(BLOG + [("/blogging/", "blogging:index"), ("/home/", "home")])


def listed(*args):
    out = call_command("listurls", "--format", "json", *args, stdout=io.StringIO())
    return sorted((entry["route"], entry["name"]) for entry in json.loads(out))


def expect(args, wanted):
    got = listed(*args)
    assert got == wanted, f"{args}: got {got}, wanted {wanted}"


def expect_error(*args):
    try:
        got = listed(*args)
    except CommandError:
        return
    raise AssertionError(f"{args}: expected CommandError, got {got}")


def main():
    settings.configure(ROOT_URLCONF=__name__, INSTALLED_APPS=[], SECRET_KEY="check")
    django.setup()

    expect(["--namespace", "blog"], BLOG)
    expect(["--namespace", "blog:manage"], MANAGE)
    expect(["--namespace", "blogging"], [("/blogging/", "blogging:index")])
    expect(["--namespace", "blog", "--prefix", "/blog/manage"], MANAGE)
    expect([], EVERYTHING)
    expect_error("--namespace", "blo")
    expect_error("--namespace", "manage")
    expect_error("--namespace", "blog:man")
    expect_error("--namespace", "blog", "--prefix", "/home")
    print("ok")


if __name__ == "__main__":
    sys.exit(main())

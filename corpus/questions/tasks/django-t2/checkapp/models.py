from django.db import models


class Owner(models.Model):
    name = models.CharField(max_length=20)


class Profile(models.Model):
    owner = models.OneToOneField(Owner, models.CASCADE, related_name="profile")


class Item(models.Model):
    title = models.CharField(max_length=20)
    owner = models.ForeignKey(Owner, models.CASCADE)

#!/bin/sh
exec python3 -c "import config; print(config.parse_config('a'))"

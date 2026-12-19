#!/bin/sh
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"
DESTDIR="${1:-$HERE/out}"

mkdir -p "$DESTDIR/usr/bin"
# shellcheck disable=SC2046
cc -std=gnu17 -O2 -s -Wall -Wextra -Werror -Wno-unused-parameter -Wno-cast-function-type \
    -o "$DESTDIR/usr/bin/miop-portal" "$HERE/miop-portal.c" $(pkg-config --cflags --libs webkitgtk-6.0 gio-unix-2.0)
echo "installed miop-portal into $DESTDIR"

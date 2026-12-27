#!/bin/sh
# Takes the repository away with the package: its key goes too, and apt reports
# an error for a source whose key is missing. An upgrade calls this as well
# (with "upgrade") and must leave the file.
set -e

case "$1" in
  remove | purge) rm -f "${DPKG_ROOT:-}/etc/apt/sources.list.d/oxitide.sources" ;;
esac

exit 0

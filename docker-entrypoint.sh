#!/bin/sh
set -e

# The store's clone belongs to whoever cloned it, which git refuses to work in for another user unless it is trusted.
# Added once: the config is in the data volume, and every start would add the same line again.
store="${HANGAR_DATA_DIR}/app-store"

if ! git config --global --get-all safe.directory | grep -qxF "$store"; then
    git config --global --add safe.directory "$store"
fi

# `exec` puts the server in the shell's place, so that tini hands it the SIGTERM of `docker stop`.
exec hangar-server

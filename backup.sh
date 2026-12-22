#!/bin/sh
# Backs up the database to the folder it is given, and deletes the backups there
# that are 14 days old. compose.yaml runs this every day.
#
# Which database that is, pg_dump reads from its own PG* variables.

set -eu
umask 077

folder=$1
backup=$folder/$(date -u +%Y-%m-%dT%H%M%SZ).dump

# Under its final name, a backup is always complete.
if ! pg_dump --format=custom --file="$backup.partial"; then
    rm -f "$backup.partial"
    echo "The backup failed" >&2
    exit 1
fi
mv "$backup.partial" "$backup"
echo "Backed up the database to $(basename "$backup")"

# Only after a success, so that old backups stay while new ones fail.
find "$folder" \( -name '*.dump' -o -name '*.dump.partial' \) -mtime +13 -delete

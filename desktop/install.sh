#!/bin/sh
# Installs the desktop app on a Mac, or updates the one that is there:
#
#   curl -fsSL https://raw.githubusercontent.com/two-net/twominal-lounge/main/desktop/install.sh | sh
#
# Apple does not know who has made this app. For one that a browser has
# downloaded, macOS would send the user to the system settings first.
#
# install.ps1 is the same for Windows.

set -eu

release=https://github.com/two-net/twominal-lounge/releases/latest/download

stop() {
    echo "$1" >&2
    exit 1
}

# If the download of this script breaks off, nothing happens, because the call at
# the end is missing.
install() {
    [ "$(uname -s)" = Darwin ] || stop "This only works on a Mac"
    # The same as minimumSystemVersion in tauri.conf.json
    system=$(sw_vers -productVersion)
    [ "${system%%.*}" -ge 26 ] || stop "Twominal Lounge needs macOS 26 or later, and this is $system"

    app="Twominal Lounge.app"
    if pgrep -f "/$app/Contents/MacOS/" >/dev/null; then
        stop "Twominal Lounge is open. Quit it first, and then try again"
    fi

    # Only admins of this Mac may change the first one.
    folder=/Applications
    [ -w "$folder" ] || folder=$HOME/Applications
    mkdir -p "$folder"

    temporary=$(mktemp -d)
    trap 'rm -rf "$temporary"' EXIT
    echo "Downloading Twominal Lounge"
    curl -fL --progress-bar "$release/twominal-lounge-darwin-universal.app.tar.gz" \
        | tar -xz -C "$temporary"
    # A download that broke off does not get past this.
    codesign --verify --strict "$temporary/$app"

    if [ -e "$folder/$app" ]; then
        mv "$folder/$app" "$temporary/old.app"
    fi
    mv "$temporary/$app" "$folder"
    echo "Twominal Lounge is in $folder"
    open "$folder/$app"
}

install

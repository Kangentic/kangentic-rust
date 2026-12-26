#!/bin/sh
# Runs after the app was installed. Chromium shuts the pages of the Browser pane in with this program, which has to be
# root's and to run as root. The bundler does not keep that in a deb.
set -e
sandbox=/usr/lib/KangenticPort/chromium/chrome-sandbox
chown root:root "$sandbox"
chmod 4755 "$sandbox"

#!/bin/sh
# Runs after the files of the app were removed. The bundler makes the rpm own the folder of the app, but none of the folders
# in it, so rpm leaves those behind, empty. `$1` is how many versions stay installed: an update has one.
folder=/usr/lib/KangenticPort
if [ "$1" = 0 ] && [ -d "$folder" ]; then
  find "$folder" -depth -type d -empty -delete
fi

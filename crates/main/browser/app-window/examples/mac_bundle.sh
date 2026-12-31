#!/bin/sh
# Puts a built program, Chromium and its helper apps into an app bundle, for a check on a Mac:
#
#   sh crates/main/browser/app-window/examples/mac_bundle.sh <program> <helper> <framework> <folder>
#
# Chromium finds its parts only in a bundle. This one is signed for this Mac alone and has a name of its own, so it
# is nothing to ship. In a real installer one team signs every part: the framework first, then the
# helpers, then the app.
set -eu

if [ $# -ne 4 ]; then
  echo "usage: mac_bundle.sh <program> <helper> <framework> <folder>" >&2
  exit 2
fi
# Without the last slash, with which macOS copies what is in the framework and not the folder.
program=$1 helper=$2 framework=${3%/} folder=$4
name=$(basename "$program")
app="$folder/$name.app"
identifier="local.chromium-pane.$(echo "$name" | tr '_' '-')"
# Taken before anything is written, so a wrong path leaves an old bundle as it was.
for part in "$program" "$helper" "$framework/Chromium Embedded Framework" \
  "$framework/Libraries/libcef_sandbox.dylib"; do
  if [ ! -e "$part" ]; then
    echo "not there: $part" >&2
    exit 1
  fi
done

# An app around one program: make_app <folder.app> <program> <name> <identifier> <more lines for Info.plist>
make_app() {
  mkdir -p "$1/Contents/MacOS"
  # First, so a run that stops early leaves an app that the next run knows as its own.
  cat > "$1/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>$3</string>
  <key>CFBundleExecutable</key><string>$3</string>
  <key>CFBundleIdentifier</key><string>$4</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>$3</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSEnvironment</key><dict><key>MallocNanoZone</key><string>0</string></dict>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  $5
</dict>
</plist>
EOF
  cp "$2" "$1/Contents/MacOS/$3"
}

# Only what this script made before.
if [ -e "$app" ]; then
  if ! grep -q "<string>$identifier</string>" "$app/Contents/Info.plist"; then
    echo "$app is something else" >&2
    exit 1
  fi
  rm -r "$app"
fi

make_app "$app" "$program" "$name" "$identifier" ""
frameworks="$app/Contents/Frameworks"
mkdir -p "$frameworks"
# With its links as links, or its signature breaks.
cp -R "$framework" "$frameworks/"
codesign --force --sign - "$frameworks/Chromium Embedded Framework.framework"/Libraries/*.dylib
codesign --force --sign - "$frameworks/Chromium Embedded Framework.framework"
for kind in "" " (GPU)" " (Renderer)"; do
  part="$name Helper$kind"
  suffix=$(echo "$kind" | tr -d ' ()' | tr '[:upper:]' '[:lower:]')
  make_app "$frameworks/$part.app" "$helper" "$part" "$identifier.helper${suffix:+.$suffix}" \
    "<key>LSUIElement</key><string>1</string>"
  codesign --force --sign - "$frameworks/$part.app"
done
codesign --force --sign - "$app"
echo "$app/Contents/MacOS/$name"

#!/bin/bash
# Installs a package of the port on a plain system, starts it and takes it away again. For `port-box.mjs install`, in a
# container of its own kind, as root. No agent can start in it: it has not the mark that `TestBox` looks for.
#
#   install.sh fetch deb|rpm   with a network: installs the package with all that it asks for, looks for libraries that are
#                              still missing, takes it away, and only then installs what the check itself needs
#   install.sh play deb|rpm    without a network: installs it again, drives its window and its panes, and takes it away
set -euo pipefail

what=$1 kind=$2
# As setup.sh has them.
NODE=24.15.0
NODE_SHA256=472655581fb851559730c48763e0c9d3bc25975c59d518003fc0849d3e4ba0f6

say() { echo "== $kind: $*"; }
fail() { echo "== $kind: FAILED: $*"; exit 1; }

package=$(find /box/in -maxdepth 1 -name "*.$kind")
[ -f "$package" ] || fail "there is not one package: $package"
if [ "$kind" = deb ]; then
  name=$(dpkg-deb --field "$package" Package)
else
  name=$(rpm --query --package --queryformat '%{NAME}' "$package")
fi

# What a person types is a link to the program, which lies with the files of the app.
program=/usr/bin/$name
find_folder() {
  folder=$(dirname "$(readlink --canonicalize-existing "$program")") || fail "$program leads nowhere"
  case "$folder" in /usr/lib/?*) ;; *) fail "$program leads to $folder" ;; esac
}

files() {
  if [ "$kind" = deb ]; then dpkg --listfiles "$name"; else rpm --query --list "$name"; fi
}

# Every library that something in the package asks for is there.
check_libraries() {
  local missing=''
  while read -r file; do
    # An empty answer of ldd is a file that is no program.
    [ -f "$file" ] && head -c 4 "$file" | grep -q ELF || continue
    missing+=$(ldd "$file" 2>/dev/null | grep 'not found' | sed "s|^|$file: |" || true)
  done < <(files)
  [ -z "$missing" ] || fail "libraries are missing: $missing"
  say 'every library that the package asks for is there'
}

check_sandbox() {
  local about sandbox=$folder/chromium/chrome-sandbox
  about=$(stat --format '%U:%G %a' "$sandbox")
  [ "$about" = 'root:root 4755' ] || fail "the sandbox of Chromium is $about"
  say "the sandbox of Chromium is $about"
}

# Opens the engines of dictation and of search from where they lie, with every name they ask for, as the app does when a
# person uses one. They are no modules of Node, and it says so once such a file is open.
check_engines() {
  local engine place said
  for engine in libsherpa-onnx-c-api.so libonnxruntime.so.1; do
    place=$(files | grep "/$engine\$" || true)
    [ -f "$place" ] || fail "the package has not one $engine: $place"
    said=$(runuser -u dev -- node -e '
      try { process.dlopen({ exports: {} }, process.argv[1], os.constants.dlopen.RTLD_NOW); } catch (error) { console.log(error.message); }
    ' "$place" 2>&1 || true)
    [[ "$said" == *'did not self-register'* ]] || fail "$place does not open: $said"
  done
  say 'the engines of dictation and of search open'
}

check_gone() {
  local left=''
  while read -r file; do
    if [ -L "$file" ] || { [ -e "$file" ] && [ ! -d "$file" ]; }; then left+=" $file"; fi
  done < /tmp/files.txt
  [ ! -e "$folder" ] || left+=" $folder"
  [ -z "$left" ] || fail "the package left behind:$left"
  say 'nothing is left of it'
}

if [ "$what" = fetch ]; then
  if [ "$kind" = deb ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq "$package" > /tmp/install.txt 2>&1 || { tail -40 /tmp/install.txt; fail 'apt does not install it'; }
  else
    dnf install -y -q "$package" > /tmp/install.txt 2>&1 || { tail -40 /tmp/install.txt; fail 'dnf does not install it'; }
  fi
  say "installed $name with what it asks for, on $(. /etc/os-release && echo "$PRETTY_NAME")"
  find_folder
  check_sandbox
  check_libraries
  files > /tmp/files.txt
  if [ "$kind" = deb ]; then
    apt-get remove -y -qq "$name" > /dev/null
    check_gone
    apt-get install -y -qq --no-install-recommends \
      ca-certificates curl git xz-utils procps xvfb xauth dbus openbox x11-utils xdotool > /dev/null
  else
    dnf remove -y -q --setopt=clean_requirements_on_remove=False "$name" > /dev/null
    check_gone
    dnf install -y -q --setopt=install_weak_deps=False \
      ca-certificates curl git xz tar procps-ng util-linux xorg-x11-server-Xvfb xorg-x11-xauth dbus-daemon openbox \
      xwininfo xdotool > /dev/null
  fi
  curl -fsSL --retry 3 "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz" -o /tmp/node.tar.xz
  echo "$NODE_SHA256  /tmp/node.tar.xz" | sha256sum --check --quiet
  tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner
  useradd --create-home --shell /bin/bash dev
  install -d -o dev -g dev /box/work
  # scripts/port-spec/box.mjs looks for it, before it lets a script drive a window, and so does the browser of the app.
  echo 'The container of `port-box.mjs install`.' > /etc/kangentic-port-box-install
  rm -rf /tmp/*
  exit 0
fi

# Neither this package nor the one of 0.74.0 is signed, and rpm itself refuses such a one from Fedora 45 on.
if [ "$kind" = deb ]; then dpkg --install "$package" > /dev/null; else rpm --install --nosignature "$package"; fi
say "installed $name again, with no network"
find_folder
check_sandbox
# As an update does it: over the one that is there, whose scripts for a removal run too.
if [ "$kind" = deb ]; then dpkg --install "$package" > /dev/null; else rpm --upgrade --replacepkgs --nosignature "$package"; fi
say 'installed over itself'
find_folder
check_sandbox
check_engines
files > /tmp/files.txt

cat > /tmp/drive.sh <<'DRIVE'
set -eu
cd /box/in/checkout
openbox > /dev/null 2>&1 &
node crates/app/drive-panes.mjs "$1"
node crates/app/drive.mjs "$1"
# It leaves the terminal out: no agent starts here. `port-box.mjs window installed` has it.
node crates/app/drive-installed.mjs "$1"
DRIVE
status=0
runuser -u dev -- env HOME=/home/dev xvfb-run -a -s '-screen 0 1920x1200x24' dbus-run-session -- bash /tmp/drive.sh "$program" || status=$?
[ "$status" = 0 ] || fail "driving the installed app ended with $status"
say 'the installed app shows its board and its panes, and finds after a start what a person left in it'

if [ "$kind" = deb ]; then dpkg --remove "$name" > /dev/null; else rpm --erase "$name"; fi
check_gone
echo "== $kind: passed"

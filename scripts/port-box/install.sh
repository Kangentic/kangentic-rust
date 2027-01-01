#!/bin/bash
# Installs a package of the port on a plain system, starts it and takes it away again. For `port-box.mjs install`, in a
# container of its own kind, as root. No agent can start in it: it has not the mark that `TestBox` looks for.
#
#   install.sh fetch deb|rpm   with a network: installs the package with all that it asks for, looks for libraries that are
#                              still missing, takes it away, and only then installs what the check itself needs
#   install.sh play deb|rpm    without a network: installs it again, drives its window and its panes, and takes it away
#   install.sh move deb|rpm    without a network, for `port-box.mjs moves`: installs the app of Electron in /box/in/old, which then updates
#                              itself to the package as it does at a person, and takes that away
#   install.sh update deb|rpm  without a network, for the same: installs the version of /box/in/before, which then updates itself in the home
#                              folder, and takes it away. Then once more with a deb that needs a newer package, so that the system installs it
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

# The app of Electron under the names of the port, for `move`.
old=$(find /box/in/old -name "*.$kind" 2>/dev/null || true)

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
      binutils ca-certificates curl git xz-utils procps xvfb xauth dbus openbox x11-utils xdotool > /dev/null
  else
    dnf remove -y -q --setopt=clean_requirements_on_remove=False "$name" > /dev/null
    check_gone
    # RHEL and its rebuilds have some of these only in EPEL, and a smaller package with curl. The package above needed none of it.
    (. /etc/os-release && [ "$ID" = fedora ]) || dnf install -y -q epel-release > /dev/null
    dnf install -y -q --setopt=install_weak_deps=False \
      binutils ca-certificates /usr/bin/curl git xz tar procps-ng util-linux xorg-x11-server-Xvfb xorg-x11-xauth dbus-daemon openbox \
      xwininfo xdotool > /dev/null
  fi
  if [ -n "$old" ]; then
    # Only for what it asks for, which stays.
    if [ "$kind" = deb ]; then
      apt-get install -y -qq "$old" sudo gnome-keyring > /tmp/install.txt 2>&1 || { tail -40 /tmp/install.txt; fail "apt does not install the old app"; }
      apt-get remove -y -qq "$name" > /dev/null
    else
      dnf install -y -q --nogpgcheck "$old" sudo gnome-keyring > /tmp/install.txt 2>&1 || { tail -40 /tmp/install.txt; fail "dnf does not install the old app"; }
      dnf remove -y -q --setopt=clean_requirements_on_remove=False "$name" > /dev/null
    fi
  fi
  curl -fsSL --retry 3 --retry-all-errors "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz" -o /tmp/node.tar.xz
  echo "$NODE_SHA256  /tmp/node.tar.xz" | sha256sum --check --quiet
  tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner
  useradd --create-home --shell /bin/bash dev
  install -d -o dev -g dev /box/work
  # scripts/port-spec/box.mjs looks for it, before it lets a script drive a window, and so does the browser of the app.
  echo 'The container of `port-box.mjs install`.' > /etc/kangentic-port-box-install
  rm -rf /tmp/*
  exit 0
fi

version_of_installed() {
  if [ "$kind" = deb ]; then dpkg-query --show --showformat '${Version}' "$name"; else rpm --query --queryformat '%{VERSION}' "$name"; fi
}

# The dialog that asks for a password, answered.
answer_passwords() {
  echo 'dev ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/dev
  chmod 440 /etc/sudoers.d/dev
  install -m 666 /dev/null /box/work/asked.txt
  cat > /usr/local/bin/pkexec <<'PKEXEC'
#!/bin/bash
[ "$1" != --disable-internal-agent ] || shift
echo "$*" >> /box/work/asked.txt
exec sudo --non-interactive "$@"
PKEXEC
  chmod 755 /usr/local/bin/pkexec
}

# An update asks every source of packages for news, and there is no network. Fedora has had the files of its sources in more than one
# folder, and this holds for each of them.
forget_sources() {
  [ "$kind" = rpm ] || return 0
  mkdir -p /etc/dnf/repos.override.d
  printf '[*]\nenabled=0\n' > /etc/dnf/repos.override.d/99-trial.repo
  local sources
  sources=$(dnf repo list --enabled --quiet) || fail 'dnf does not say which sources it has'
  [ -z "$sources" ] || fail "dnf still asks a source: $sources"
}

version_of() {
  if [ "$kind" = deb ]; then dpkg-deb --field "$1" Version; else rpm --query --package --queryformat '%{VERSION}' "$1"; fi
}

# As a person has it: a desktop with a bus, and somebody in front of it.
on_a_desktop() {
  cat > /tmp/drive.sh <<'DRIVE'
set -eu
cd /box/in/checkout
openbox > /dev/null 2>&1 &
exec node "$@"
DRIVE
  runuser -u dev -- env HOME=/home/dev XDG_CURRENT_DESKTOP=GNOME xvfb-run -a -s '-screen 0 1920x1200x24' dbus-run-session -- \
    bash /tmp/drive.sh "$@"
}

# The deb of /box/in once more as `$2`, with these members in its manifest. Each system takes it as it takes the first one.
repack() {
  local tree manifest
  tree=$(mktemp -d /box/work/repack-XXXXXX)
  mkdir -p "$(dirname "$2")" "$tree/files"
  (cd "$tree" && ar x "$deb")
  tar --extract --xz --preserve-permissions --same-owner --file "$tree/data.tar.xz" --directory "$tree/files"
  manifest=$(find "$tree/files" -path '*/resources/linux-base.json')
  [ -f "$manifest" ] || fail "the deb has not one manifest: $manifest"
  node -e '
    const [file, members] = process.argv.slice(1);
    fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, "utf8")), ...JSON.parse(members) }));
  ' "$manifest" "$1"
  tar --create --numeric-owner --directory "$tree/files" . | xz -0 --threads=0 > "$tree/data.tar.xz"
  (cd "$tree" && ar rc "$2" debian-binary control.tar.* data.tar.xz)
  rm -rf "$tree"
}

# The package of the version before, which looks for updates on this computer.
install_before() {
  if [ "$kind" = deb ]; then dpkg --install "$before" > /dev/null; else rpm --install --nosignature "$before"; fi
  find_folder
  [ ! -e "$folder/app-update.yml" ] || fail 'the package says where its updates are, and a package of the port never does'
  [ "$(cat "$folder/package-type")" = "$kind" ] || fail "the package says that it is $(cat "$folder/package-type")"
  printf 'provider: generic\nurl: http://127.0.0.1:%s/\nupdaterCacheDirName: %s-updater\n' "$feed" "$name" > "$folder/app-update.yml"
}

# One way of `update.mjs`, and how often it asked for a password.
updates() {
  local status=0 way=$1 passwords=$2
  shift 2
  : > /box/work/asked.txt
  on_a_desktop scripts/port-box/update.mjs "$way" "$program" "$from" "$to" "$@" || status=$?
  say "what asked for a password: $(cat /box/work/asked.txt)"
  [ "$status" = 0 ] || fail "the update ended with $status"
  [ "$(wc -l < /box/work/asked.txt)" = "$passwords" ] || fail "it did not ask for the password $passwords times"
}

take_away() {
  rm -f "$folder/app-update.yml"
  files > /tmp/files.txt
  if [ "$kind" = deb ]; then dpkg --remove "$name" > /dev/null; else rpm --erase "$name"; fi
  check_gone
}

if [ "$what" = update ]; then
  before=$(find /box/in/before -name "*.$kind")
  [ -f "$before" ] || fail "there is not one package of the version before: $before"
  from=$(version_of "$before") to=$(version_of "$package")
  [ "$from" != "$to" ] || fail "both packages have the version $to, and nobody updates to the one that is there"
  deb=$(find /box/in -maxdepth 1 -name '*.deb')
  [ -f "$deb" ] || fail "there is not one deb, which every system unpacks in the home folder: $deb"
  later=${to%.*}.$((${to##*.} + 1))
  repack "{\"version\":\"$later\"}" "/box/work/later/$(basename "${deb/$to/$later}")"
  repack '{"revision":99}' "/box/work/needs-package/$(basename "$deb")"
  if [ "$kind" = rpm ]; then
    cp "$package" "/box/work/later/$(basename "${package/$to/$later}")"
    cp "$package" /box/work/needs-package/
  fi
  answer_passwords
  forget_sources
  feed=$(cd /box/in/checkout && node --input-type=module -e "import { FEED_PORT } from './scripts/port-old-app.mjs'; console.log(FEED_PORT);")

  install_before
  updates home 0 "$later"
  [ "$(version_of_installed)" = "$from" ] || fail "the system has $(version_of_installed), and nobody asked it for another"
  say "$from updated itself in the home folder, and no package changed"
  take_away
  rm -rf "/home/dev/.local/share/$name"

  install_before
  updates system 1
  [ "$(version_of_installed)" = "$to" ] || fail "the system has $(version_of_installed), and not $to"
  find_folder
  check_sandbox
  say "$from updated itself to $to"
  take_away
  echo "== $kind: passed"
  exit 0
fi

if [ "$what" = move ]; then
  [ -f "$old" ] || fail "there is not one package of the old app: $old"
  version=$(version_of "$package")
  if [ "$kind" = deb ]; then dpkg --install "$old" > /dev/null; else rpm --install --nosignature "$old"; fi
  forget_sources
  before=$(version_of_installed)
  [ "$before" != "$version" ] || fail "both packages have the version $version, and nobody updates to the one that is there"
  # An rpm of the old app lists its files, and none of their folders.
  mapfile -t places < <(files | sed -nE 's|^(/opt/[^/]+)/.+$|\1|p' | sort -u)
  [ "${#places[@]}" = 1 ] || fail "$before is not in one folder of /opt: ${places[*]}"
  place=${places[0]}
  say "installed $before in $place"
  # A plain Ubuntu lets the app shut its pages in through a profile of AppArmor, which no container has.
  chmod 4755 "$place/chrome-sandbox"

  answer_passwords
  status=0
  on_a_desktop scripts/port-box/move.mjs "$place/$name" "$version" || status=$?
  say "what asked for a password: $(cat /box/work/asked.txt)"
  [ "$status" = 0 ] || fail "the update ended with $status"
  [ "$(wc -l < /box/work/asked.txt)" = 1 ] || fail 'it did not ask for the password once'

  [ "$(version_of_installed)" = "$version" ] || fail "the system has $(version_of_installed), and not $version"
  find_folder
  check_sandbox
  [ "$(readlink --canonicalize-existing "$place/$name")" = "$folder/$name" ] || fail "$place/$name does not lead to the new program"
  if [ "$kind" = deb ] && update-alternatives --query "$name" > /dev/null 2>&1; then fail "the command of $before is still an alternative"; fi
  [ ! -e "/etc/apparmor.d/$name" ] || fail "the AppArmor profile of $before is still there"
  # So that one leaves its empty folders behind, as it does when a person takes it away.
  left_of_old() { if [ "$kind" = deb ]; then find "$place" -mindepth 1; else find "$place" -not -type d; fi; }
  [ "$(left_of_old)" = "$place/$name" ] || fail "files of $before are left: $(left_of_old | head)"
  say "$before is gone, and both its command and its program lead to $folder"

  files > /tmp/files.txt
  if [ "$kind" = deb ]; then dpkg --remove "$name" > /dev/null; else rpm --erase "$name"; fi
  check_gone
  [ ! -e "$program" ] && [ ! -L "$program" ] || fail "$program is left"
  if [ "$kind" = deb ]; then [ ! -e "$place" ] || fail "$place is left"; fi
  [ ! -e "$place" ] || [ -z "$(left_of_old)" ] || fail "files are left in $place: $(left_of_old | head)"
  echo "== $kind: passed"
  exit 0
fi

# Neither this package nor the one of the old app is signed, and rpm itself refuses such a one from Fedora 45 on.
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
node crates/app/drive/drive-panes.mjs "$1"
node crates/app/drive/drive.mjs "$1"
# It leaves the terminal out: no agent starts here. `port-box.mjs window installed` has it.
node crates/app/drive/drive-installed.mjs "$1"
DRIVE
status=0
runuser -u dev -- env HOME=/home/dev xvfb-run -a -s '-screen 0 1920x1200x24' dbus-run-session -- bash /tmp/drive.sh "$program" || status=$?
[ "$status" = 0 ] || fail "driving the installed app ended with $status"
say 'the installed app shows its board and its panes, and finds after a start what a person left in it'

if [ "$kind" = deb ]; then dpkg --remove "$name" > /dev/null; else rpm --erase "$name"; fi
check_gone
echo "== $kind: passed"

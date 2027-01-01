#!/bin/bash
# Tries to install a package of the port on a system that is too old for it. For `port-box.mjs refuse`, in a container of such a
# system, as root and with a network. It passes only when the install fails, names the C library as the reason and leaves nothing
# behind. An unreachable server fails too, so the reason is read.
#
# A deb is also installed over an older version with the commands of an update. That one has to stay, because it is the one that works.
#
#   refuse.sh deb|rpm <package> <the C library that `npx kangentic` asks for>
set -uo pipefail

kind=$1 package=$2 launcher=$3
export DEBIAN_FRONTEND=noninteractive LC_ALL=C

say() { echo "== $kind: $*"; }
fail() { echo "== $kind: FAILED: $*"; exit 1; }

# Runs an install that has to fail for the C library.
refused() {
  local output status
  echo "+ $*"
  output=$("$@" 2>&1)
  status=$?
  printf '%s\n' "$output"
  [ "$status" != 0 ] || fail "'$*' installed it on a system that cannot run it"
  grep -qF "$reason" <<< "$output" || fail "'$*' failed, and not for the C library"
}

say "this system has $(ldd --version 2>&1 | head -n 1)"
if [ "$kind" = deb ]; then
  name=$(dpkg-deb --field "$package" Package) || fail 'the package cannot be read'
  oldest=$(dpkg-deb --field "$package" Pre-Depends | sed -nE 's/^libc6 \(>= ([0-9.]+)\).*$/\1/p')
  reason="libc6 (>= $oldest)"
else
  name=$(rpm --query --package --queryformat '%{NAME}' "$package" 2> /dev/null) || fail 'the package cannot be read'
  # It asks for each library of glibc by itself.
  oldest=$(rpm --query --package --requires "$package" 2> /dev/null | sed -nE 's/^.+\(GLIBC_([0-9.]+)\)\(64bit\)$/\1/p' | sort --version-sort | tail -n 1)
  reason="(GLIBC_$oldest)"
fi
[ -n "$oldest" ] || fail 'the package does not say which C library it needs'
# It refuses before it downloads, so it has to ask for the same.
[ "$oldest" = "$launcher" ] || fail "the package needs glibc $oldest, and packages/launcher/bin/kangentic.js says $launcher"

if [ "$kind" = deb ]; then
  apt-get update -qq || fail 'apt has no list of packages, so nothing was tried'
  refused apt-get install -y "$package"
  [[ "$(dpkg-query --show --showformat '${Status}' "$name" 2> /dev/null)" != *' installed' ]] || fail 'the refused package is installed'

  older=$(mktemp -d)
  mkdir -p "$older/DEBIAN" "$older/usr/lib/older"
  echo older > "$older/usr/lib/older/mark"
  printf 'Package: %s\nVersion: 0.0.1\nArchitecture: %s\nMaintainer: nobody <nobody@example.com>\nDescription: A version that runs here\n' \
    "$name" "$(dpkg --print-architecture)" > "$older/DEBIAN/control"
  dpkg-deb --build "$older" /tmp/older.deb > /dev/null || fail 'the older version cannot be made'
  dpkg --install /tmp/older.deb > /dev/null || fail 'the older version cannot be installed'
  refused dpkg -i "$package"
  apt-get install -f -y || fail 'apt-get install -f failed after the refused update'
  [ "$(dpkg-query --show --showformat '${Status} ${Version}' "$name")" = 'install ok installed 0.0.1' ] || fail 'the older version is not installed any more'
  [ -f /usr/lib/older/mark ] || fail 'the files of the older version are gone'
  say 'an older version stays as it was'
else
  refused dnf install -y --nogpgcheck "$package"
  ! rpm --query "$name" > /dev/null || fail 'the refused package is installed'
fi
say "refused, because it needs glibc $oldest"

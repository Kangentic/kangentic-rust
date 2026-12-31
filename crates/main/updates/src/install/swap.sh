new=$1
old=$2
user=$3
is_root=$4
fresh="${old%/*}/.${old##*/}.new"
kept="${old%/*}/.${old##*/}.old"

runs() {
  /bin/ps -axo comm= | while IFS= read -r program; do
    case "$program" in
      "$old"/*) echo yes; break ;;
    esac
  done
}

opens() {
  [ -n "$user" ] || return 0
  if [ -n "$is_root" ]; then
    /bin/launchctl asuser "$user" /usr/bin/sudo -u "#$user" /usr/bin/open "$old"
  else
    /usr/bin/open "$old"
  fi
}

tries=0
while [ -n "$(runs)" ]; do
  tries=$((tries + 1))
  if [ "$tries" -gt 300 ]; then
    exit 1
  fi
  /bin/sleep 0.2
done

/bin/rm -rf "$fresh" "$kept"
if /bin/mv "$new" "$fresh" && /bin/mv "$old" "$kept"; then
  if /bin/mv "$fresh" "$old"; then
    /bin/rm -rf "$kept"
  else
    /bin/mv "$kept" "$old"
  fi
fi
/bin/rm -rf "$fresh"
opens

new=$1
old=$2
user=$3
is_root=$4
signer=$5
fresh="${old%/*}/.${old##*/}.new"
kept="${old%/*}/.${old##*/}.old"

# The terminals go on while the app is replaced, or they end a moment after the rest. Nobody waits for them.
runs() {
  /bin/ps -axo pid=,comm= | while read -r pid program; do
    case "$program" in
      "$old"/*)
        case "$(/bin/ps -o args= -p "$pid")" in
          *" terminals") ;;
          *) echo yes; break ;;
        esac
        ;;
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

# The user could still change what lies in a folder of theirs. So it gets the owner of the old app first, and is checked then.
takes() {
  /bin/mv "$new" "$fresh" || return 1
  if [ -n "$is_root" ]; then
    /usr/sbin/chown -R "$(/usr/bin/stat -f %u:%g "$old")" "$fresh" || return 1
  fi
  /usr/bin/codesign --verify --deep --strict "$signer" "$fresh"
}

tries=0
while [ -n "$(runs)" ]; do
  tries=$((tries + 1))
  if [ "$tries" -gt 300 ]; then
    opens
    exit 1
  fi
  /bin/sleep 0.2
done

/bin/rm -rf "$fresh" "$kept"
if takes && /bin/mv "$old" "$kept"; then
  if /bin/mv "$fresh" "$old"; then
    /bin/rm -rf "$kept"
  else
    /bin/mv "$kept" "$old"
  fi
fi
/bin/rm -rf "$fresh"
opens

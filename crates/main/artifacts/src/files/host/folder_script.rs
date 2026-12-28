/// Lists, measures, hashes, renames and removes folders on a host. It refuses a path outside its root and the home folder.
pub const FOLDER_SCRIPT: &str = r#"op=$1; root=$2; target=$3; second=$4; realroot=
home=$(cd "$HOME" 2>/dev/null && pwd -P) || { echo KG:error:no-home; exit 3; }
case "$root" in /*) ;; *) echo KG:refused; exit 0 ;; esac
case "$root/" in */../*|*/./*) echo KG:refused; exit 0 ;; esac
check() {
  case "$1" in "$root"/*) ;; *) return 1 ;; esac
  case "$1/" in */../*|*/./*) return 1 ;; esac
  return 0
}
check "$target" || { echo KG:refused; exit 0; }
if [ -n "$second" ]; then check "$second" || { echo KG:refused; exit 0; }; fi
if [ -d "$root/" ]; then
  realroot=$(cd "$root/" && pwd -P) || { echo KG:error:no-root; exit 3; }
  case "$realroot/" in "$home"/*) ;; *) echo KG:refused; exit 0 ;; esac
  case "$realroot" in */.kangentic/artifacts|*/.kangentic/drawings|*/.kangentic/design-kit) ;; *) echo KG:refused; exit 0 ;; esac
fi
parent_inside() {
  p=${1%/*}
  while [ -n "$p" ] && [ ! -d "$p/" ]; do p=${p%/*}; done
  [ -z "$p" ] && return 1
  real=$(cd "$p/" && pwd -P) || return 1
  # With the root in place, a link between it and the target must not lead out of it.
  if [ -n "$realroot" ]; then
    case "$real" in "$realroot"|"$realroot"/*) return 0 ;; *) return 1 ;; esac
  fi
  case "$real/" in "$home"/*) return 0 ;; *) return 1 ;; esac
}
parent_inside "$target" || { echo KG:refused; exit 0; }
case "$op" in
  list)
    [ -d "$target/" ] && [ ! -L "$target" ] || { echo KG:missing; exit 0; }
    for entry in "$target"/* "$target"/.[!.]* "$target"/..?*; do
      [ -e "$entry" ] || [ -L "$entry" ] || continue
      name=${entry##*/}
      # printf, never echo: dash's echo reads a backslash in the name as an escape.
      if [ -d "$entry" ] && [ ! -L "$entry" ]; then printf 'KG:dir:%s\n' "$name"; else printf 'KG:file:%s\n' "$name"; fi
    done
    ;;
  size)
    if [ -d "$target/" ] && [ ! -L "$target" ]; then
      total=$(find "$target" -type f -exec sh -c 'for f; do wc -c < "$f"; done' sh {} + 2>/dev/null | awk '{ s += $1 } END { print s + 0 }')
      echo "KG:bytes:${total:-0}"
    else
      echo KG:bytes:0
    fi
    ;;
  hash)
    [ -d "$target/" ] && [ ! -L "$target" ] || { echo KG:missing; exit 0; }
    # One line a file: size, SHA-256 (empty when it could not be read), path under the folder.
    find "$target" -type f -exec sh -c '
      base=$1; shift
      for f; do
        bytes=$(wc -c < "$f" 2>/dev/null) || continue
        sum=$(sha256sum < "$f" 2>/dev/null) || sum=
        printf "KG:hash:%s:%s:%s\n" "$((bytes))" "${sum%% *}" "${f#"$base"/}"
      done
    ' sh "$target" {} + || { echo KG:error:hash; exit 3; }
    ;;
  rename)
    [ -n "$second" ] || { echo KG:error:no-target; exit 3; }
    parent_inside "$second" || { echo KG:refused; exit 0; }
    [ -e "$second" ] && { echo KG:error:exists; exit 3; }
    mkdir -p "${second%/*}" || { echo KG:error:no-folder; exit 3; }
    mv "$target" "$second" || { echo KG:error:rename; exit 3; }
    ;;
  remove)
    rm -rf -- "$target" || { echo KG:error:remove; exit 3; }
    ;;
  *) echo KG:error:bad-op; exit 3 ;;
esac
echo KG:ok"#;

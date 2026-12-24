unset {tag}
printf 'x\0' | grep -qzx x 2>/dev/null || { echo 'grep has no -z' >&2; exit 3; }
self=$$
pairs=""
ids=""
while [ $# -gt 0 ]; do
  id=$1; count=$2; shift 2
  ids="$ids $id"
  while [ "$count" -gt 0 ]; do
    fold=0
    case "$1" in [A-Za-z]:*) fold=1;; esac
    dir=$(wslpath -u "$1" 2>/dev/null) || dir=$1
    dir=${dir%/}
    [ "$fold" = 1 ] && dir=$(printf %s "$dir" | tr "[:upper:]" "[:lower:]")
    [ -n "$dir" ] && pairs="$pairs$id	$fold	$dir
"
    shift; count=$((count - 1))
  done
done
inside() {
  printf %s "$pairs" | while IFS="	" read -r pairId fold dir; do
    [ "$pairId" = "$1" ] || continue
    subject=$2; [ "$fold" = 1 ] && subject=$3
    case "$subject/" in "$dir"/*) echo yes; break;; esac
  done
}
scan() {
  found=""
  for id in $ids; do
    for file in $(grep -lsxzF "{tag}=$id" /proc/[0-9]*/environ); do
      pid=${file#/proc/}; pid=${pid%/environ}
      [ "$pid" = "$self" ] && continue
      cwd=$(readlink "/proc/$pid/cwd" 2>/dev/null) || continue
      [ -n "$cwd" ] || continue
      lower=$(printf %s "$cwd" | tr "[:upper:]" "[:lower:]")
      [ -n "$(inside "$id" "$cwd" "$lower")" ] && found="$found $pid"
    done
  done
  echo $found
}
first=$(scan)
[ -z "$first" ] && exit 0
kill -TERM $first 2>/dev/null
sleep 1
second=$(scan)
[ -n "$second" ] && kill -KILL $second 2>/dev/null
echo "$first $second"

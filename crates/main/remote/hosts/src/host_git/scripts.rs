//! The original's scripts, word for word. `32768` is its `STDERR_BYTES`, `8192` its `COUNT_BINARY_BYTES` and
//! `20971520` its `COUNT_CAP_BYTES`.

macro_rules! prelude {
    () => {
        r#"first=$1; shift
spool="${HOME:-/tmp}/.kangentic/tmp"
mkdir -p "$spool" 2>/dev/null || spool=/tmp
find "$spool" -maxdepth 1 -type f \( -name 'git-[0-9]*.out' -o -name 'git-[0-9]*.err' \) -mmin +120 -exec rm -f {} \; 2>/dev/null
id="git-$$-$(date +%s)"
out="$spool/$id.out"; err="$spool/$id.err"
emit() {
  size=$(wc -c <"$out" | tr -d ' ')
  echo "KG:size:$size"
  echo "KG:id:$id"
  echo "KG:out:$(head -c "$first" "$out" | base64 | tr -d '\n')"
  if [ "$size" -le "$first" ]; then rm -f "$out"; fi
}"#
    };
}

pub(super) const RUN_SCRIPT: &str = concat!(
    prelude!(),
    r#"
GIT_OPTIONAL_LOCKS=0 GIT_TERMINAL_PROMPT=0 git "$@" >"$out" 2>"$err"
code=$?
echo "KG:code:$code"
echo "KG:err:$(head -c 32768 "$err" | base64 | tr -d '\n')"
rm -f "$err"
emit"#
);

pub(super) const OBJECT_SCRIPT: &str = concat!(
    prelude!(),
    r#"
name=$1; max=$2; known=$3
header=$(printf '%s\n' "$name" | GIT_OPTIONAL_LOCKS=0 git cat-file --batch-check 2>/dev/null)
case "$header" in ''|*' missing'|*' ambiguous') echo KG:missing; exit 0 ;; esac
oid=$(printf '%s' "$header" | awk '{print $(NF-2)}')
type=$(printf '%s' "$header" | awk '{print $(NF-1)}')
objsize=$(printf '%s' "$header" | awk '{print $NF}')
[ "$type" = blob ] || { echo KG:missing; exit 0; }
echo "KG:oid:$oid"
if [ "$oid" = "$known" ]; then echo KG:unchanged; exit 0; fi
if [ "$objsize" -gt "$max" ]; then echo "KG:toobig:$objsize"; exit 0; fi
GIT_OPTIONAL_LOCKS=0 git cat-file blob "$oid" >"$out" 2>/dev/null || { rm -f "$out"; echo KG:missing; exit 0; }
emit"#
);

pub(super) const FILE_SCRIPT: &str = concat!(
    prelude!(),
    r#"
file=$1; max=$2
case "$file" in ''|/*|..|../*|*/..|*/../*) echo KG:missing; exit 0 ;; esac
file="./$file"
root=$(pwd -P)
parent=$(cd "${file%/*}" 2>/dev/null && pwd -P) || { echo KG:missing; exit 0; }
case "$parent/" in "$root"/*) ;; *) echo KG:missing; exit 0 ;; esac
{ [ -f "$file" ] && [ ! -L "$file" ]; } || { echo KG:missing; exit 0; }
filesize=$(wc -c <"$file" | tr -d ' ')
echo "KG:mtime:$(stat -c %Y "$file" 2>/dev/null || echo 0)"
if [ "$filesize" -gt "$max" ]; then echo "KG:toobig:$filesize"; exit 0; fi
cp "$file" "$out" 2>/dev/null || { rm -f "$out"; echo KG:missing; exit 0; }
emit"#
);

pub(super) const COUNT_SCRIPT: &str = r#"position=0
for file; do
  position=$((position + 1))
  case "$file" in ''|/*|..|../*|*/..|*/../*) echo "KG:count:$position:0:0"; continue ;; esac
  file="./$file"
  if [ ! -f "$file" ] || [ -L "$file" ]; then echo "KG:count:$position:0:0"; continue; fi
  size=$(wc -c <"$file")
  nonnull=$(head -c 8192 "$file" | tr -d '\000' | wc -c)
  if [ "$nonnull" -lt "$size" ] && [ "$nonnull" -lt 8192 ]; then echo "KG:count:$position:0:1"; continue; fi
  lines=$(head -c 20971520 "$file" | grep -c '')
  echo "KG:count:$position:$lines:0"
done"#;

pub(super) const FINGERPRINT_SCRIPT: &str = r#"export GIT_OPTIONAL_LOCKS=0
fp=$( {
  git rev-parse HEAD
  git status --porcelain=v1 -b -z | tr '\000' '\n'
  git ls-files -m -o --exclude-standard -z | xargs -0 -r stat -c '%n %y %s' --
  stat -c '%y %s' "$(git rev-parse --git-path index)"
} 2>/dev/null | cksum )
echo "KG:fp:$fp""#;

pub(super) const PULL_SCRIPT: &str = r#"case "$1" in git-*) ;; *) echo KG:error:bad-id; exit 3 ;; esac
case "$1" in *[!0-9a-z-]*) echo KG:error:bad-id; exit 3 ;; esac
case "$2$3$4" in ''|*[!0-9]*) echo KG:error:bad-number; exit 3 ;; esac
spool="${HOME:-/tmp}/.kangentic/tmp"
[ -f "$spool/$1.out" ] || spool=/tmp
out="$spool/$1.out"
[ -f "$out" ] || { echo KG:error:gone; exit 3; }
echo "KG:out:$(tail -c +$(($2 + 1)) "$out" | head -c "$3" | base64 | tr -d '\n')"
if [ $(($2 + $3)) -ge "$4" ]; then rm -f "$out"; fi"#;

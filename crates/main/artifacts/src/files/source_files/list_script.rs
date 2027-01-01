/// Lists a folder of the host. The host's own sh runs it.
pub const LIST_SOURCE_SCRIPT: &str = r#"home=$(cd "$HOME" 2>/dev/null && pwd -P) || { echo KG:error:no-home; exit 3; }
src=$1; max=$2
case "$src" in /*) ;; *) echo KG:refused; exit 0 ;; esac
case "$max" in ''|*[!0-9]*) echo KG:error:bad-number; exit 3 ;; esac
[ -L "$src" ] && { echo KG:refused; exit 0; }
if [ -f "$src" ]; then
  parent=$(cd "$(dirname "$src")" 2>/dev/null && pwd -P) || { echo KG:missing; exit 0; }
  case "$parent/" in "$home"/*) echo KG:single ;; *) echo KG:refused ;; esac
  exit 0
fi
[ -d "$src/" ] || { echo KG:missing; exit 0; }
real=$(cd "$src/" 2>/dev/null && pwd -P) || { echo KG:error:cd; exit 3; }
case "$real/" in "$home"/*) ;; *) echo KG:refused; exit 0 ;; esac
cd "$real" 2>/dev/null || { echo KG:error:cd; exit 3; }
count=0
{ find . \( -name .git -o -name node_modules -o -name .kangentic -o -name kit-markup \) -prune -o -type f -print || echo KG:error:find; } | while IFS= read -r file; do
  case "$file" in KG:error:*) echo "$file"; continue ;; esac
  count=$((count + 1))
  if [ "$count" -gt "$max" ]; then echo KG:toomany; break; fi
  echo "KG:file:${file#./}"
done
echo KG:ok"#;

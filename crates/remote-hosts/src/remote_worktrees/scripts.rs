//! The original's scripts, word for word. `kangentic-task` is `TASK_MARK_FILE` of `src/main/git/worktree-task-mark.ts`,
//! and `2000` is `HOOK_OUTPUT_LOG_CHARS` of `src/main/git/worktree-add.ts`.

macro_rules! fail_function {
    () => {
        r#"fail() { printf 'KG:error:%s\n' "$(printf '%s' "$1" | tr '\n\r' '  ')"; exit 3; }"#
    };
}

macro_rules! owner_functions {
    () => {
        r#"owner_of() {
  owned=unreadable; current=
  if [ ! -e "$1" ] && [ ! -L "$1" ]; then owned=free; return 0; fi
  if [ ! -d "$1" ]; then owned=husk; return 0; fi
  entries=$(ls -A "$1" 2>/dev/null) || return 0
  if [ ! -e "$1/.git" ] && [ ! -L "$1/.git" ]; then
    if [ -z "$entries" ]; then owned=free; else owned=husk; fi
    return 0
  fi
  here=$(cd "$1" 2>/dev/null && pwd -P) || return 0
  [ "$(cd "$1" && git rev-parse --show-toplevel 2>/dev/null)" = "$here" ] || return 0
  mark_file=$(cd "$1" && git rev-parse --git-path kangentic-task 2>/dev/null) || return 0
  held=
  if (cd "$1" && [ -e "$mark_file" ]); then held=$(cd "$1" && cat "$mark_file" 2>/dev/null) || return 0; fi
  if [ -n "$held" ]; then
    if [ "$held" = "$2" ]; then owned=ours; else owned=other-task; fi
    return 0
  fi
  current=$(cd "$1" && git symbolic-ref --short -q HEAD 2>/dev/null)
  if [ -z "$3" ] || [ "$current" != "$3" ]; then owned=other-branch; return 0; fi
  owned=ours
  [ "$4" = 1 ] && mark_worktree "$1" "$2"
  return 0
}
mark_worktree() { (cd "$1" && mark_file=$(git rev-parse --git-path kangentic-task) && printf '%s\n' "$2" > "$mark_file") 2>/dev/null; }
clear_worktree() {
  (cd "$1" && find . ! -name . -prune ! -name .git -exec rm -rf {} +) >/dev/null 2>&1
  [ "$(ls -A "$1" 2>/dev/null)" = .git ] || return 1
  git worktree remove --force "$1" >/dev/null 2>&1 || rm -rf "$1" 2>/dev/null
  git worktree prune >/dev/null 2>&1
  [ ! -e "$1" ]
}"#
    };
}

pub(super) const CREATE_SCRIPT: &str = concat!(
    fail_function!(),
    r#"
"#,
    owner_functions!(),
    r#"
repo=$1; id=$2; branch=$3; explicit=$4; own=$5; mode=$6; folder=$7; spare=$8; shift 8
first=$1
cd "$repo" 2>/dev/null || fail "The folder $repo does not exist on this host."
[ "$(git rev-parse --is-inside-work-tree 2>/dev/null)" = true ] || { echo KG:skip:not-a-repo; exit 0; }
[ -z "$(git rev-parse --show-prefix 2>/dev/null)" ] || { echo KG:skip:not-a-repo; exit 0; }
[ "$(git rev-parse --git-dir 2>/dev/null)" = "$(git rev-parse --git-common-dir 2>/dev/null)" ] || { echo KG:skip:nested-worktree; exit 0; }
git rev-parse --verify --quiet HEAD >/dev/null 2>&1 || { echo KG:skip:no-commits; exit 0; }
fetched=0
if git remote get-url origin >/dev/null 2>&1; then
  GIT_TERMINAL_PROMPT=0 git fetch --quiet origin -- "$first" >/dev/null 2>&1 && fetched=1
fi
resolves() { git rev-parse --verify --quiet "$1^{commit}" >/dev/null 2>&1; }
start=; basename=
for candidate in "$@"; do
  if [ "$candidate" = "$first" ] && [ "$fetched" = 1 ] && resolves "refs/remotes/origin/$candidate"; then start="origin/$candidate"; basename=$candidate; break; fi
  if resolves "refs/heads/$candidate"; then start=$candidate; basename=$candidate; break; fi
  if resolves "refs/remotes/origin/$candidate"; then start="origin/$candidate"; basename=$candidate; break; fi
done
if [ -z "$start" ]; then
  [ "$explicit" = 1 ] && fail "The base branch $first does not exist in the repository on this host."
  start=HEAD; basename=$(git symbolic-ref --short -q HEAD 2>/dev/null)
fi
branch_exists=0
git rev-parse --verify --quiet "refs/heads/$branch" >/dev/null 2>&1 && branch_exists=1
worktrees="$repo/.kangentic/worktrees"
mkdir -p "$worktrees" || fail "Could not make the folder for worktrees in $repo on this host."
refuse() { echo "KG:refused:$1"; echo "KG:folder:$2"; exit 0; }
chosen=
if [ "$mode" = first ]; then
  for name in "$folder" "$spare"; do
    owner_of "$worktrees/$name" "$id" "$own" 0
    if [ "$owned" = ours ]; then
      clear_worktree "$worktrees/$name" || fail "Could not clear $worktrees/$name."
      mkdir "$worktrees/$name" 2>/dev/null && { chosen=$name; break; }
    fi
  done
  if [ -z "$chosen" ]; then
    for name in "$folder" "$spare"; do mkdir "$worktrees/$name" 2>/dev/null && { chosen=$name; break; }; done
  fi
  if [ -z "$chosen" ] && [ -n "$(find "$worktrees/$spare" -prune -mmin +1 2>/dev/null)" ] && rmdir "$worktrees/$spare" 2>/dev/null; then
    mkdir "$worktrees/$spare" 2>/dev/null && chosen=$spare
  fi
  [ -n "$chosen" ] || fail "Could not make $worktrees/$folder or $worktrees/$spare on this host. Both are in use, or the folder cannot be written."
else
  owner_of "$worktrees/$folder" "$id" "$own" 0
  case $owned in
    ours) clear_worktree "$worktrees/$folder" || fail "Could not clear $worktrees/$folder." ;;
    free)
      if [ -d "$worktrees/$folder" ]; then
        [ -n "$(find "$worktrees/$folder" -prune -mmin +1 2>/dev/null)" ] || fail "The folder $worktrees/$folder was only just made, so another start may be using it. Try again in a minute."
        rmdir "$worktrees/$folder" 2>/dev/null
      fi ;;
    unreadable) fail "Git could not read $worktrees/$folder on this host." ;;
    *) refuse "$owned" "$folder" ;;
  esac
  mkdir "$worktrees/$folder" 2>/dev/null || fail "Could not make $worktrees/$folder on this host."
  chosen=$folder
fi
worktree="$worktrees/$chosen"
git worktree prune >/dev/null 2>&1
finished() {
  [ -e "$worktree/.git" ] || return 1
  here=$(cd "$worktree" 2>/dev/null && pwd -P) || return 1
  [ "$(cd "$worktree" && git rev-parse --show-toplevel 2>/dev/null)" = "$here" ] || return 1
  lock_file=$(cd "$worktree" && git rev-parse --git-path locked 2>/dev/null) || return 1
  (cd "$worktree" && [ ! -e "$lock_file" ]) || return 1
  [ "$(cd "$worktree" && git symbolic-ref -q HEAD 2>/dev/null)" = "refs/heads/$branch" ] || return 1
  changes=$(cd "$worktree" && git status --porcelain --untracked-files=all 2>/dev/null) || return 1
  [ -z "$changes" ]
}
add_and_mark() {
  if [ "$1" = 1 ]; then added=$(git worktree add "$worktree" "$branch" 2>&1); else added=$(git worktree add -b "$branch" "$worktree" "$start" 2>&1); fi
  add_exit=$?
  if [ "$add_exit" != 0 ]; then finished || { printf '%s\n' "$added"; return 1; }; fi
  if mark_worktree "$worktree" "$id"; then
    [ "$add_exit" = 0 ] || printf 'KG:add-exit:%s\nKG:add-said:%s\n' "$add_exit" "$(printf '%s' "$added" | tail -c 2000 | tr '\n\r' '  ')"
    return 0
  fi
  clear_worktree "$worktree"
  echo "Could not mark $worktree as this task's."
  return 1
}
cut=1
[ "$branch_exists" = 1 ] && cut=0
if ! out=$(add_and_mark "$branch_exists"); then
  case $out in
    */worktrees/*/locked*) ;;
    *) mkdir "$worktree" 2>/dev/null || { rmdir "$worktree" 2>/dev/null; fail "$out"; } ;;
  esac
  attach=0
  git rev-parse --verify --quiet "refs/heads/$branch" >/dev/null 2>&1 && attach=1
  again=$(add_and_mark "$attach" 2>/dev/null) || { rmdir "$worktree" 2>/dev/null; fail "$out"; }
  out=$again
fi
[ -z "$out" ] || printf '%s\n' "$out"
echo KG:created
echo "KG:folder:$chosen"
echo "KG:branch:$branch"
if [ "$cut" = 1 ]; then echo "KG:base:$basename"; echo "KG:sha:$(git rev-parse "$branch" 2>/dev/null)"; fi"#
);

pub(super) const REMOVE_SCRIPT: &str = concat!(
    fail_function!(),
    r#"
"#,
    owner_functions!(),
    r#"
repo=$1; worktree=$2; id=$3; branch=$4
cd "$repo" 2>/dev/null || fail "The folder $repo does not exist on this host."
owner_of "$worktree" "$id" "$branch" 1
case $owned in
  ours) clear_worktree "$worktree" || fail "Could not remove $worktree." ;;
  free) git worktree prune >/dev/null 2>&1 ;;
  unreadable) fail "Git could not read $worktree on this host." ;;
  *) echo "KG:not-ours:$owned"; exit 0 ;;
esac
echo KG:removed"#
);

pub(super) const OWNERSHIP_SCRIPT: &str = concat!(
    fail_function!(),
    r#"
"#,
    owner_functions!(),
    r#"
owner_of "$1" "$2" "$3" 1
[ "$owned" != unreadable ] || fail "Git could not read $1 on this host."
echo "KG:owner:$owned""#
);

pub(super) const PENDING_SCRIPT: &str = concat!(
    fail_function!(),
    r#"
"#,
    owner_functions!(),
    r#"
worktree=$1
cd "$worktree" 2>/dev/null || fail "The worktree $worktree is not on this host."
[ "$(git rev-parse --show-toplevel 2>/dev/null)" = "$(pwd -P)" ] || fail "$worktree is not a worktree git can read on this host."
if [ -n "$2" ]; then
  owner_of "$worktree" "$2" "$3" 0
  case $owned in
    ours) ;;
    other-task|other-branch) echo KG:uncommitted:0; echo KG:branch:; exit 0 ;;
    *) fail "Git could not read $worktree on this host." ;;
  esac
fi
changes=$(git status --porcelain 2>/dev/null) || fail "Git could not read $worktree on this host."
if [ -z "$changes" ]; then count=0; else count=$(printf '%s\n' "$changes" | wc -l | tr -d ' '); fi
echo "KG:uncommitted:$count"
echo "KG:branch:$(git symbolic-ref --short -q HEAD 2>/dev/null)""#
);

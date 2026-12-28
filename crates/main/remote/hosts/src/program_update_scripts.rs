//! `src/main/remote/program-update-scripts.ts`: what `sh` runs on a host to swap Kangentic's program there.

/// Ends the daemon `$1`, but only while it is the program of version `$2`: a process number is used again.
/// It answers first and ends the daemon a second later, because the answer goes through that daemon.
pub const STOP_DAEMON_SCRIPT: &str = r#"pid=$1; version=$2
case "$pid" in ''|*[!0-9]*) echo kangentic-stop:bad-pid; exit 3;; esac
if [ "$pid" -le 1 ]; then echo kangentic-stop:bad-pid; exit 3; fi
same() {
  tr '\000' '\n' < "/proc/$pid/cmdline" 2>/dev/null | {
    program=no; role=no
    while IFS= read -r arg; do
      case "$arg" in */.kangentic/host/"$version"/app/host.js) program=yes;; daemon) role=yes;; esac
    done
    [ "$program" = yes ] && [ "$role" = yes ]
  }
}
same || { echo kangentic-stop:not-the-program; exit 5; }
( sleep 1; same && kill -TERM "$pid" 2>/dev/null; i=0; while same && [ "$i" -lt 100 ]; do sleep 0.1; i=$((i+1)); done; same && kill -KILL "$pid" 2>/dev/null ) </dev/null >/dev/null 2>&1 &
echo kangentic-stop:scheduled"#;

/// The processes whose parent is one of the arguments, a line each.
pub const LIST_CHILDREN_SCRIPT: &str = r#"wanted=" $* "
for dir in /proc/[0-9]*; do
  set -f
  stat=$(cat "$dir/stat" 2>/dev/null) || continue
  rest=${stat##*) }
  set -- $rest
  case "$wanted" in *" $2 "*) echo "${dir#/proc/}";; esac
done
exit 0"#;

/// Waits up to ten seconds for the processes to end, and says how many are left.
pub const WAIT_FOR_EXIT_SCRIPT: &str = r#"i=0; alive=0
while [ "$i" -lt 100 ]; do
  alive=0
  for pid in "$@"; do kill -0 "$pid" 2>/dev/null && alive=$((alive+1)); done
  if [ "$alive" -eq 0 ]; then echo 0; exit 0; fi
  sleep 0.1; i=$((i+1))
done
echo "$alive""#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn are_the_originals_scripts() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "program-update-scripts")
        {
            case.assert_returns(&[
                STOP_DAEMON_SCRIPT,
                LIST_CHILDREN_SCRIPT,
                WAIT_FOR_EXIT_SCRIPT,
            ]);
        }
    }
}

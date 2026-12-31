#!/bin/bash
# What scripts/port-box/chromium.mjs runs in the test container, in the sources of the commit:  check.sh <checks>
#
# Each check has a screen of its own, so most can run beside each other. The ones that measure time run alone.
set -euo pipefail

out=/box/out
export CEF_PATH=/box/work/chromium
programs=target/debug/examples
# The browser, and the window whose examples the checks are. In one command, so that nothing is compiled twice.
both=(-p kangentic-chromium-pane -p kangentic-app-window --features kangentic-chromium-pane/engine)

screen() { xvfb-run -a -s '-screen 0 1920x1200x24' "$@"; }

# Passes only with the last line of a program that got to its end. A window that closes early ends one with 0 too.
play() {
  local name=$1 status=0 started=$SECONDS
  local file=$out/$name.txt
  case "$name" in
    media) mkdir -p "$out/seen"; screen timeout 600 "$programs/chromium_media_check" /box/in/media "$out/seen" > "$file" 2>&1 || status=$? ;;
    session | page) screen timeout 600 "$programs/chromium_${name}_check" > "$file" 2>&1 || status=$? ;;
    certificate)
      mkdir -p "$out/seen-certificate"
      HOME=$(mktemp -d) screen timeout 600 "$programs/chromium_pane_check" certificate "$out/seen-certificate" > "$file" 2>&1 || status=$? ;;
    *) screen timeout 1800 "$programs/chromium_pane_check" "$name" > "$file" 2>&1 || status=$? ;;
  esac
  if [ "$status" = 0 ] && ! grep -qx 'every check passed' "$file"; then status='ended early'; fi
  echo "$name: $([ "$status" = 0 ] && echo passed || echo "FAILED ($status)"), $(grep -c '^ok' "$file" || true) ok, $(grep -c '^FAILED' "$file" || true) failed, $((SECONDS - started)) s" | tee -a "$out/results.txt"
  # A log on GitHub is all that is left of a run there.
  if [ "$status" != 0 ]; then grep '^FAILED' "$file" || tail -n 20 "$file"; fi
}

# The page of the media check in the original's Electron, which plays the same files from the same server.
electron() {
  local address status=0
  # Its input stays open for as long as this shell has the other end.
  coproc SERVER { "$programs/chromium_media_check" /box/in/media serve; }
  read -r address <&"${SERVER[0]}"
  mkdir -p "$out/seen-electron"
  screen timeout 600 node_modules/electron/dist/electron --no-sandbox scripts/port-chromium/media-electron.cjs "$address" "$out/seen-electron" \
    > "$out/electron.txt" 2>&1 || status=$?
  echo "electron: $([ "$status" = 0 ] && echo passed || echo "FAILED ($status)"), $(grep -c '"plays":true' "$out/electron.txt" || true) play" | tee -a "$out/results.txt"
  return "$status"
}

if [ "$1" = electron ]; then
  cargo build --offline --locked -p kangentic-app-window --example chromium_media_check
  electron
  exit
fi

started=$SECONDS
node scripts/port-chromium.mjs get linux_x86_64 --from /box/in
echo "unpacked: $((SECONDS - started)) s" | tee -a "$out/results.txt"

started=$SECONDS
for name in "$@"; do
  if [ "$name" = lint ]; then
    status=passed
    # The other checks play all the same, because a turn of the container is dear.
    cargo clippy --offline --locked "${both[@]}" --all-targets -- -D warnings || status=FAILED
    cargo test --offline --locked -p kangentic-chromium-pane --features engine --lib || status=FAILED
    echo "lint: $status, $((SECONDS - started)) s" | tee -a "$out/results.txt"
  fi
done
started=$SECONDS
cargo build --offline --locked "${both[@]}" --bins --examples
echo "built: $((SECONDS - started)) s" | tee -a "$out/results.txt"

beside=() alone=()
for name in "$@"; do
  case "$name" in
    lint) ;;
    hang | crash | soak) alone+=("$name") ;;
    *) beside+=("$name") ;;
  esac
done
for name in "${beside[@]}"; do
  while [ "$(jobs -rp | wc -l)" -ge 3 ]; do wait -n; done
  play "$name" &
  # Two screens that start at the same moment can take the same number, and one of them goes.
  sleep 1
done
wait
for name in "${alone[@]}"; do play "$name"; done
# Asks for each by its name, because one that was ended beside the others leaves no line.
for name in "$@"; do grep -q "^$name: passed" "$out/results.txt" || { echo "$name did not pass"; exit 1; }; done

# Kangentic hook transport for an agent CLI in WSL. Written by Kangentic for
# one session; Kangentic reads what it publishes. Do not edit.
dir=${KANGENTIC_WSL_HOOK_DIR:-$(dirname "$0")}
stamp() {
  s=$(date +%s%N 2>/dev/null)
  case "$s" in ""|*[!0-9]*) s="$(date +%s)000000000" ;; esac
  printf '%s-%s' "$s" "$$"
}
publish() {
  # $1 folder, $2 extension, $3 second line, $4 third line; stdin is the rest.
  # Sets $name, the published file's name without its extension.
  tmp="$dir/$1/.$$.tmp"
  { printf 'K1\n%s\n%s\n' "$3" "$4"; cat; } > "$tmp" || return 1
  name=$(stamp)
  mv -f "$tmp" "$dir/$1/$name.$2" || return 1
  printf x > "$dir/signal" 2>/dev/null
  return 0
}
mode=$1
[ $# -gt 0 ] && shift
case "$mode" in
  event)
    type=$1
    [ $# -gt 0 ] && shift
    publish inbox rec "$type" "$*"
    ;;
  reply)
    # A request can carry the MCP token on its third line, so on a shared host only its owner may read it.
    umask 077
    # $3 is refuse for a hook whose silence would let the call run: it is refused instead.
    refuse=${3:-}
    give_up() {
      [ "$refuse" = refuse ] || exit 0
      printf '%s\n' 'Kangentic did not answer, so this call was refused. Try it again.' >&2
      exit 2
    }
    publish requests req "$1" "$2" || give_up
    response="$dir/responses/$name.res"
    tries=0
    while [ ! -f "$response" ]; do
      tries=$((tries + 1))
      [ "$tries" -gt 1000 ] && { rm -f "$dir/requests/$name.req"; give_up; }
      sleep 0.01
    done
    cat "$response"
    rm -f "$response"
    ;;
  status)
    target=$1
    cat > "$target.$$.tmp" && mv -f "$target.$$.tmp" "$target"
    ;;
  mcp)
    # A stdio MCP server: a JSON-RPC message per line in, the answer out. A
    # tool call can run for minutes, so the wait slows after 2 s and again
    # after 12 s, and ends once the CLI that started this server is gone.
    # The line goes in by a here-document, not a pipe: a pipe would run
    # publish in a subshell and lose the $name it sets.
    #
    # The wait is bounded, and always ends in an answer the agent can act on.
    # Kangentic takes a request by removing its file; this script gives up on
    # one nobody took by removing it itself. A removal happens once, so a call
    # is either taken (and then answered, never reported as failed) or given
    # up on (and then never run, even if it is delivered later).
    url=${1:-${KANGENTIC_MCP_URL:-}}
    umask 077
    # A length below is in bytes, as a frame's limit is. Without this, bash counts characters in a UTF-8 locale.
    LC_ALL=C
    id_of() {
      # The id of the JSON-RPC line $1, or nothing for a notification, which has none and waits on nothing. The id is the
      # key at the top of the object wherever it sits (an MCP client may write it last), so an id inside a
      # notification's parameters is never taken for the call's.
      printf '%s' "$1" | awk '{ depth = 0; quoted = 0; for (i = 1; i <= length($0); i++) { c = substr($0, i, 1); if (quoted) { if (c == "\\") i++; else if (c == "\"") quoted = 0; continue } if (c == "\"") { if (depth == 1 && substr($0, i, 4) == "\"id\"") { s = substr($0, i + 4); if (sub(/^ *: */, "", s)) { if (s ~ /^"/) { sub(/^"/, "", s); sub(/".*/, "", s); printf "\"%s\"", s } else { sub(/[^0-9].*/, "", s); printf "%s", s } exit } } quoted = 1; continue } if (c == "{" || c == "[") depth++; else if (c == "}" || c == "]") depth-- } }'
    }
    answer_error() {
      # $1 is the JSON-RPC line that was sent and $2 the message, which holds no quote or backslash.
      id=$(id_of "$1")
      [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"%s"}}\n' "$id" "$2"
    }
    answer_with_no_server() {
      # No server was named: a CLI the user started by hand, or a session with Kangentic's server turned off. It
      # connects and lists no tools, so nobody sees an error. A client may try a newer handshake first, and falls
      # back on the -32601. The node relay (mcp-relay-bridge.js) answers the same.
      id=$(id_of "$1")
      [ -n "$id" ] || return 0
      case "$1" in
        *'"method":"initialize"'*|*'"method": "initialize"'*)
          version=$(printf '%s' "$1" | sed -n 's/.*"protocolVersion" *: *"\([0-9-]*\)".*/\1/p')
          printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"%s","capabilities":{"tools":{}},"serverInfo":{"name":"kangentic","version":"0.0.0"}}}\n' "$id" "${version:-2025-06-18}" ;;
        *'"method":"tools/list"'*|*'"method": "tools/list"'*)
          printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[]}}\n' "$id" ;;
        *'"method":"ping"'*|*'"method": "ping"'*)
          printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
        *)
          printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id" ;;
      esac
    }
    while IFS= read -r line || [ -n "$line" ]; do
      [ -n "$line" ] || continue
      if [ -z "$url" ]; then
        answer_with_no_server "$line"
        continue
      fi
      if [ "${#line}" -gt 150000 ]; then
        answer_error "$line" "This request is $(( ${#line} / 1024 )) KB, more than the 146 KB that can be sent to Kangentic from a host. Send less in one call."
        continue
      fi
      publish requests req mcp "${KANGENTIC_MCP_TOKEN:-} $url" <<KANGENTIC_MCP_LINE || continue
$line
KANGENTIC_MCP_LINE
      request="$dir/requests/$name.req"
      response="$dir/responses/$name.res"
      started=$(date +%s 2>/dev/null)
      case "$started" in ""|*[!0-9]*) started=0 ;; esac
      tries=0
      pause=0.01
      taken=0
      while [ ! -f "$response" ]; do
        tries=$((tries + 1))
        [ "$tries" -eq 200 ] && pause=0.05
        [ "$tries" -eq 400 ] && pause=0.25
        [ "$tries" -gt 400 ] && [ -d /proc/self ] && [ ! -d "/proc/$PPID" ] && { rm -f "$request"; exit 0; }
        if [ "$tries" -ge 401 ]; then
          now=$(date +%s 2>/dev/null)
          case "$now" in ""|*[!0-9]*) now=$started ;; esac
          elapsed=$((now - started))
          [ "$taken" = 0 ] && [ ! -f "$request" ] && taken=1
          if [ "$taken" = 0 ] && [ "$elapsed" -ge 30 ]; then
            # Nobody took it. If the removal fails it was taken this instant, and its answer is on its way.
            if rm "$request" 2>/dev/null; then answer_error "$line" "Kangentic did not take this call within 30 seconds, so nothing ran. Its desktop app is not connected to this machine right now. Carry on without it, or call the tool again later."; break; fi
            taken=1
          fi
          if [ "$taken" = 1 ] && [ "$elapsed" -ge 600 ]; then answer_error "$line" "Kangentic took this call but sent no answer within 10 minutes. It may still be running there, so check what it changed before calling it again."; break; fi
        fi
        sleep "$pause"
      done
      if [ -f "$response" ]; then
        cat "$response"
        rm -f "$response"
      fi
    done
    ;;
esac
exit 0

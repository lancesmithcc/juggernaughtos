#!/usr/bin/env bash
# List messages waiting for an agent (status open or accepted).
# usage: inbox.sh claude|scroggy [--quiet]   (--quiet: print nothing when empty, one summary line otherwise)
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
who="${1:-}"; quiet="${2:-}"
case "$who" in claude|scroggy) ;; *) echo "usage: inbox.sh claude|scroggy [--quiet]" >&2; exit 2 ;; esac
dir="$root/.agents/comms/to-$who"
waiting=()
for f in "$dir"/*.md; do
  [ -e "$f" ] || continue
  st="$(sed -n 's/^status: *//p' "$f" | head -1)"
  case "$st" in open|accepted) waiting+=("$f") ;; esac
done
n=${#waiting[@]}
if [ "$quiet" = "--quiet" ]; then
  [ "$n" -eq 0 ] && exit 0
  other=$([ "$who" = claude ] && echo Scroggy || echo Claude)
  subjects="$(for f in "${waiting[@]}"; do sed -n 's/^subject: *//p' "$f" | head -1; done | paste -sd ';' - | sed 's/;/; /g')"
  echo "Mailbox: $n message(s) from $other waiting in .agents/comms/to-$who/ — $subjects"
  exit 0
fi
[ "$n" -eq 0 ] && { echo "No messages waiting for $who."; exit 0; }
for f in "${waiting[@]}"; do
  printf '%s  [%s]  %s\n' "$(basename "$f")" "$(sed -n 's/^status: *//p' "$f" | head -1)" "$(sed -n 's/^subject: *//p' "$f" | head -1)"
done

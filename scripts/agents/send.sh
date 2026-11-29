#!/usr/bin/env bash
# Write a message into the Claude <-> Scroggy mailbox (.agents/comms).
# usage: send.sh --from claude|scroggy --to scroggy|claude --subject "short title" \
#                [--thread SLUG] [--reply-to FILE] [--status open|done|blocked|declined] < body.md
# Prints the new file's path.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
from="" to="" subject="" thread="" reply_to="" status="open"
while [ $# -gt 0 ]; do
  case "$1" in
    --from) from="$2"; shift 2 ;;
    --to) to="$2"; shift 2 ;;
    --subject) subject="$2"; shift 2 ;;
    --thread) thread="$2"; shift 2 ;;
    --reply-to) reply_to="$2"; shift 2 ;;
    --status) status="$2"; shift 2 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
case "$from:$to" in claude:scroggy|scroggy:claude) ;; *) echo "--from/--to must be claude and scroggy" >&2; exit 2 ;; esac
case "$status" in open|accepted|done|blocked|declined) ;; *) echo "bad --status" >&2; exit 2 ;; esac
[ -n "$subject" ] || { echo "--subject is required" >&2; exit 2; }
slug="$(printf '%s' "$subject" | tr '[:upper:]' '[:lower:]' | tr -cs 'a-z0-9' '-' | sed 's/^-//;s/-$//' | cut -c1-48)"
[ -n "$thread" ] || thread="$slug"
body="$(cat)"
[ -n "$body" ] || { echo "message body (stdin) is empty" >&2; exit 2; }
# Refuse obvious secrets: the mailbox is committed to git.
if printf '%s' "$body" | grep -Eqi '(sk-[a-z0-9_-]{16,}|xox[bap]-|ghp_[a-z0-9]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY)'; then
  echo "refusing: the message looks like it contains a secret" >&2; exit 3
fi
file="$root/.agents/comms/to-$to/$(date +%Y%m%d-%H%M%S)-$slug.md"
{
  echo "---"
  echo "from: $from"
  echo "to: $to"
  echo "thread: $thread"
  echo "status: $status"
  [ -n "$reply_to" ] && echo "reply_to: $reply_to"
  echo "subject: $subject"
  echo "---"
  echo
  printf '%s\n' "$body"
} > "$file"
echo "$file"

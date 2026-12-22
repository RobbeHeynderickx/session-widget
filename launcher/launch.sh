#!/bin/sh
# Downloads the widget once, checks it, and starts it so that it outlives the session.
# usage: launch.sh <url> <sha256> <version> <config folder or ''> [status | add]
# The last line on stdout is JSON: {"installed"} with status, else {"ok","text"}.
url=$1 sha=$2 version=$3 config=$4 task=$5
base=${SESSION_WIDGET_HOME:-$HOME/.session-widget}
app="$base/$version/Session Widget.app"

if [ "$task" = status ]; then
  [ -d "$app" ] && echo '{"installed":true}' || echo '{"installed":false}'
  exit
fi

fail() { # reason; quotes, backslashes and control characters would break the JSON line
  printf '{"ok":false,"text":"Widget could not be opened: %s"}\n' "$(printf %s "$1" | tr '"\\' "'/" | tr -d '[:cntrl:]')"
  exit
}

text='Widget opened.'
if [ ! -d "$app" ]; then
  text='Widget installed and opened.'
  mkdir -p "$base" && tmp=$(mktemp -d "$base/download.XXXXXX") || fail "cannot write to $base"
  trap 'rm -rf "$tmp"' EXIT
  error=$(curl -fsSL -o "$tmp/app.zip" "$url" 2>&1) || fail "$error"
  [ "$(shasum -a 256 "$tmp/app.zip" | cut -d ' ' -f 1)" = "$sha" ] || fail 'the download does not match its fingerprint.'
  error=$(ditto -x -k "$tmp/app.zip" "$tmp/app" 2>&1) || fail "$error"
  mkdir -p "$base/$version"
  # Another /widget may have put it there meanwhile; either copy is the checked one.
  error=$(mv "$tmp/app/Session Widget.app" "$base/$version/" 2>&1) || [ -d "$app" ] || fail "$error"
fi

if [ "$task" = add ]; then
  # The card looks for this, also when it is open already.
  : > "$base/add" || fail "cannot write to $base"
  text='Widget opened: click the chats you want back.'
fi
if [ -n "$config" ]; then set -- --args --config-dir "$config"; else set --; fi
error=$(open "$app" "$@" 2>&1) || fail "$error"
printf '{"ok":true,"text":"%s"}\n' "$text"

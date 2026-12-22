#!/bin/sh
# Downloads the widget once, checks it, and starts it so that it outlives the session.
# usage: launch.sh <url> <sha256> <version> <config folder or ''> [status | add]
# The last line on stdout is JSON: {"installed"} with status, else {"ok","text"}.
url=$1 sha=$2 version=$3 config=$4 task=$5
base=${SESSION_WIDGET_HOME:-$HOME/.session-widget}
[ "$(uname -s)" = Darwin ] && name='Session Widget.app' || name=session-widget
app="$base/$version/$name"

if [ "$task" = status ]; then
  [ -e "$app" ] && echo '{"installed":true}' || echo '{"installed":false}'
  exit
fi

fail() { # reason; quotes, backslashes and control characters would break the JSON line
  printf '{"ok":false,"text":"Widget could not be opened: %s"}\n' "$(printf %s "$1" | tr '"\\' "'/" | tr -d '[:cntrl:]')"
  exit
}

if [ "$name" = session-widget ]; then
  [ "$(uname -m)" = x86_64 ] || fail "there is no Linux version for this processor ($(uname -m)) yet."
  [ -n "$DISPLAY$WAYLAND_DISPLAY" ] || fail 'there is no desktop here to show it on.'
fi

text='Widget opened.'
if [ ! -e "$app" ]; then
  text='Widget installed and opened.'
  mkdir -p "$base" && tmp=$(mktemp -d "$base/download.XXXXXX") || fail "cannot write to $base"
  trap 'rm -rf "$tmp"' EXIT
  error=$(curl -fsSL -o "$tmp/download" "$url" 2>&1) || fail "$error"
  if [ "$name" = session-widget ]; then hash=$(sha256sum "$tmp/download"); else hash=$(shasum -a 256 "$tmp/download"); fi
  [ "${hash%% *}" = "$sha" ] || fail 'the download does not match its fingerprint.'
  if [ "$name" = session-widget ]; then
    error=$(mkdir "$tmp/app" && mv "$tmp/download" "$tmp/app/$name" && chmod +x "$tmp/app/$name" 2>&1) || fail "$error"
  else
    error=$(ditto -x -k "$tmp/download" "$tmp/app" 2>&1) || fail "$error"
  fi
  mkdir -p "$base/$version"
  # Another /widget may have put it there meanwhile; either copy is the checked one.
  error=$(mv "$tmp/app/$name" "$base/$version/" 2>&1) || [ -e "$app" ] || fail "$error"
fi

if [ "$task" = add ]; then
  # The card looks for this, also when it is open already.
  : > "$base/add" || fail "cannot write to $base"
  text='Widget opened: click the chats you want back.'
fi
if [ -n "$config" ]; then set -- --config-dir "$config"; else set --; fi
if [ "$name" = session-widget ]; then
  log=$(mktemp) || fail 'cannot write a temporary file.'
  setsid "$app" "$@" < /dev/null > "$log" 2>&1 &
  for _ in 1 2 3 4 5; do sleep 0.2; kill -0 $! 2> /dev/null || break; done
  if ! kill -0 $! 2> /dev/null && ! wait $!; then
    error=$(grep -v '^note: ' "$log" | tail -n 1)
    error=${error:-it stopped right away.}
    case $error in *'shared libraries'*)
      error='WebKitGTK 4.1 is missing. Install it (Ubuntu, Debian: sudo apt install libwebkit2gtk-4.1-0, Fedora: webkit2gtk4.1, Arch: webkit2gtk-4.1) and try again.' ;;
    esac
  else
    error=
  fi
  rm -f "$log"
  [ -z "$error" ] || fail "$error"
else
  [ $# = 0 ] || set -- --args "$@"
  error=$(open "$app" "$@" 2>&1) || fail "$error"
fi
printf '{"ok":true,"text":"%s"}\n' "$text"

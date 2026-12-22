#!/bin/sh
# Run: sh launcher/launch.test.sh   (macOS and Linux; a stand-in takes the app's place, so none starts)
here=$(cd "$(dirname "$0")" && pwd)
root="$(mktemp -d)/widget test é"
mkdir -p "$root/bin" "$root/src"
trap 'rm -rf "$(dirname "$root")"' EXIT
failed=0

check() { # name actual expected
  if [ "$2" = "$3" ]; then echo "ok   $1"; else printf 'FAIL %s\n  expected: %s\n  actual:   %s\n' "$1" "$3" "$2"; failed=1; fi
}
run() { home=$1; shift; SESSION_WIDGET_HOME="$home" DISPLAY=${display-:0} WAYLAND_DISPLAY='' PATH="$root/bin:$PATH" sh "$here/launch.sh" "$@" | tail -n 1; }

stand_in() { # file, what it is called by: notes how it was started, fails when told to
  cat > "$1" <<SH
#!/bin/sh
printf '%s|' $2 >> "$root/opened.txt"; echo >> "$root/opened.txt"
[ ! -f "$root/open-fails" ] || { cat "$root/open-fails" >&2; exit 1; }
SH
  chmod +x "$1"
}
if [ "$(uname -s)" = Darwin ]; then
  name='Session Widget.app'
  stand_in "$root/bin/open" '"$@"'
  mkdir -p "$root/src/$name/Contents"
  ditto -c -k --keepParent "$root/src/$name" "$root/download"
  sha=$(shasum -a 256 "$root/download" | cut -d ' ' -f 1)
  arguments='--args|--config-dir|/my config|'
else
  name=session-widget
  stand_in "$root/download" '"$0" "$@"'
  sha=$(sha256sum "$root/download" | cut -d ' ' -f 1)
  arguments='--config-dir|/my config|'
fi
url="file://$(printf %s "$root/download" | sed 's/ /%20/g')"
app="$root/home/9.9.9/$name"

check 'status before install' "$(run "$root/home" "$url" "$sha" 9.9.9 '' status)" '{"installed":false}'
check 'status installs nothing' "$([ -e "$root/home" ] && echo yes)" ''
check 'first run' "$(run "$root/home" "$url" "$sha" 9.9.9 '/my config')" '{"ok":true,"text":"Widget installed and opened."}'
# On Linux the app starts beside the script, so on a busy computer it can be a little later.
for _ in 1 2 3 4 5 6 7 8 9 10; do [ -s "$root/opened.txt" ] || sleep 1; done
check 'app gets the config folder in one piece' "$(cat "$root/opened.txt")" "$app|$arguments"
check 'app is in place' "$([ -x "$app" ] && echo yes)" yes
check 'status after install' "$(run "$root/home" "$url" "$sha" 9.9.9 '' status)" '{"installed":true}'
check 'no download left over' "$(ls -A "$root/home")" 9.9.9
check 'widget-add says what to do' "$(run "$root/home" "$url" "$sha" 9.9.9 '' add)" '{"ok":true,"text":"Widget opened: click the chats you want back."}'
check 'widget-add leaves its sign for the card' "$([ -f "$root/home/add" ] && echo yes)" yes
check 'second run downloads nothing' "$(run "$root/home" file:///no/such "$sha" 9.9.9 '')" '{"ok":true,"text":"Widget opened."}'

fails() { # what the app says; a busy computer can take longer to stop than the script waits
  echo "$1" > "$root/open-fails"
  for _ in 1 2 3 4 5; do
    text=$(run "$root/home" "$url" "$sha" 9.9.9 '')
    case $text in '{"ok":false'*) break ;; esac
  done
  rm "$root/open-fails"
  echo "$text"
}
check 'an app that will not open is reported' "$(fails 'The "app" cannot be opened')" "{\"ok\":false,\"text\":\"Widget could not be opened: The 'app' cannot be opened\"}"
if [ "$name" = session-widget ]; then
  check 'an app that stops without a word is reported' "$(fails '')" '{"ok":false,"text":"Widget could not be opened: it stopped right away."}'
  case $(fails "$app: error while loading shared libraries: libwebkit2gtk-4.1.so.0: cannot open shared object file") in
    '{"ok":false,'*'sudo apt install libwebkit2gtk-4.1-0'*) r=told ;; *) r=silent ;;
  esac
  check 'a missing library comes with what to install' "$r" told
  display=
  check 'without a desktop it says so, and downloads nothing' "$(run "$root/none" "$url" "$sha" 9.9.9 ''; ls -A "$root/none" 2>/dev/null)" '{"ok":false,"text":"Widget could not be opened: there is no desktop here to show it on."}'
  unset display
fi
check 'wrong hash is refused' "$(run "$root/bad" "$url" 0000 9.9.9 '')" '{"ok":false,"text":"Widget could not be opened: the download does not match its fingerprint."}'
check 'wrong hash leaves nothing' "$(ls -A "$root/bad")" ''
case $(run "$root/bad" file:///no/such "$sha" 9.9.9 '') in
  '{"ok":false,"text":"Widget could not be opened: '*) r=reported ;; *) r=silent ;;
esac
check 'failed download is reported' "$r" reported
[ $failed = 0 ] && echo 'all passed'
exit $failed

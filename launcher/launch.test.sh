#!/bin/sh
# Run: sh launcher/launch.test.sh   (macOS; `open` is replaced so no app starts)
here=$(cd "$(dirname "$0")" && pwd)
root="$(mktemp -d)/widget test é"
mkdir -p "$root/bin" "$root/src/Session Widget.app/Contents"
trap 'rm -rf "$(dirname "$root")"' EXIT
failed=0

check() { # name actual expected
  if [ "$2" = "$3" ]; then echo "ok   $1"; else printf 'FAIL %s\n  expected: %s\n  actual:   %s\n' "$1" "$3" "$2"; failed=1; fi
}
run() { home=$1; shift; SESSION_WIDGET_HOME="$home" PATH="$root/bin:$PATH" sh "$here/launch.sh" "$@" | tail -n 1; }

cat > "$root/bin/open" <<SH
#!/bin/sh
printf '%s|' "\$@" >> "$root/opened.txt"; echo >> "$root/opened.txt"
[ ! -f "$root/open-fails" ] || { echo 'The "app" cannot be opened' >&2; exit 1; }
SH
chmod +x "$root/bin/open"
echo hello > "$root/src/Session Widget.app/Contents/Info.plist"
ditto -c -k --keepParent "$root/src/Session Widget.app" "$root/app.zip"
url="file://$(printf %s "$root/app.zip" | sed 's/ /%20/g')"
sha=$(shasum -a 256 "$root/app.zip" | cut -d ' ' -f 1)
app="$root/home/9.9.9/Session Widget.app"

check 'status before install' "$(run "$root/home" "$url" "$sha" 9.9.9 '' status)" '{"installed":false}'
check 'status installs nothing' "$([ -e "$root/home" ] && echo yes)" ''
check 'first run' "$(run "$root/home" "$url" "$sha" 9.9.9 '/my config')" '{"ok":true,"text":"Widget installed and opened."}'
check 'app gets the config folder in one piece' "$(cat "$root/opened.txt")" "$app|--args|--config-dir|/my config|"
check 'app is unpacked' "$(cat "$app/Contents/Info.plist")" hello
check 'status after install' "$(run "$root/home" "$url" "$sha" 9.9.9 '' status)" '{"installed":true}'
check 'no download left over' "$(ls -A "$root/home")" 9.9.9
check 'widget-add says what to do' "$(run "$root/home" "$url" "$sha" 9.9.9 '' add)" '{"ok":true,"text":"Widget opened: click the chats you want back."}'
check 'widget-add leaves its sign for the card' "$([ -f "$root/home/add" ] && echo yes)" yes
check 'second run downloads nothing' "$(run "$root/home" file:///no/such "$sha" 9.9.9 '')" '{"ok":true,"text":"Widget opened."}'
touch "$root/open-fails"
check 'an app that will not open is reported' "$(run "$root/home" "$url" "$sha" 9.9.9 '')" "{\"ok\":false,\"text\":\"Widget could not be opened: The 'app' cannot be opened\"}"
rm "$root/open-fails"
check 'wrong hash is refused' "$(run "$root/bad" "$url" 0000 9.9.9 '')" '{"ok":false,"text":"Widget could not be opened: the download does not match its fingerprint."}'
check 'wrong hash leaves nothing' "$(ls -A "$root/bad")" ''
case $(run "$root/bad" file:///no/such "$sha" 9.9.9 '') in
  '{"ok":false,"text":"Widget could not be opened: '*) r=reported ;; *) r=silent ;;
esac
check 'failed download is reported' "$r" reported
[ $failed = 0 ] && echo 'all passed'
exit $failed

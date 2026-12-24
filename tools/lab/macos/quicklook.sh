# Quick Look (crates/app/src/quicklook.rs), checked with real keys and the system's real panel:
# sourced by verify.sh, with the lab server running. MDM's log says which file the panel itself
# names as its current one ("Quick Look: shows", from currentPreviewItem) and when it closed.
# Pictures: <out>/quicklook-*.png, <out>/shortcuts*.png. The log also has each Space, what it was
# taken for and what the disk said (debug), and is kept (<out>/logs-quicklook) whatever the checks found.
QL_LOG="warn,mdm_app=info,mdm_app::quicklook=debug,mdm_app::unix::quick_look=debug"
PLAIN_HIDDEN=""; PLAIN_BACK=""; HIDDEN=""
SPACE=49; ESC=53; HOME_KEY=115; DOWN=125

ql_main() {
  local DATA="$WORK/ql-data" DL="$WORK/ql-Downloads" first second
  mdm_settings "$DATA" "$DL" follow '"show_complete":false'
  MDM_LOG="$QL_LOG" mdm_start "$OUT/mdm-stdout-ql.log" || { check FAIL "Quick Look: MDM started"; return; }
  # A space and letters of other alphabets in the names.
  mdm /d "$BASE/gen/4K/%C3%9Cbersicht%20%E6%97%A5%E6%9C%AC%201.txt" /p "$DL" /n
  first=$(ql_file '*1.txt') || { check FAIL "Quick Look: the first file downloaded"; mdm_exit; return; }
  mdm /d "$BASE/gen/4K/Notes%20%D8%B9%D8%B1%D8%A8%D9%8A%202.txt" /p "$DL" /n
  second=$(ql_file '*2.txt') || { check FAIL "Quick Look: the second file downloaded"; mdm_exit; return; }
  # Something to read in the pictures, in the lab server's bytes' place.
  printf 'The first file\n\nOpened with Space from the download list.\n' >"$first"
  printf 'The second file\n\nReached with an arrow key.\n' >"$second"
  sleep 2; park

  ql_key "$HOME_KEY"; ql_key "$SPACE"
  local shown other
  shown=$(ql_shows 1)
  case "$shown" in
    "$(nfc "$first")") other=$second ;;
    "$(nfc "$second")") other=$first ;;
    *) check FAIL "Quick Look: Space opened the panel for the selected file (it says: '$shown')"
       grep -rh 'Quick Look' "$DATA/logs" | tail -5; mt windows "$PID" >"$OUT/quicklook-windows.txt"
       screen "$OUT/quicklook-fail.png"; mdm_exit; return ;;
  esac
  check PASS "Quick Look: Space opened the system's panel, whose current file is $(basename "$shown")"
  sleep 1.5; screen "$OUT/quicklook-light.png"; mt windows "$PID" >"$OUT/quicklook-windows.txt"

  ql_key "$DOWN"
  ql_is "$(ql_shows 2)" "$(nfc "$other")" "Down, in the panel, took it to the next file"
  sleep 1; screen "$OUT/quicklook-next.png"
  ql_key "$SPACE"
  ql_is "$(ql_closed 1)" yes "Space closed it"
  ql_key "$SPACE"
  ql_is "$(ql_shows 3)" "$(nfc "$other")" "Space again opened the same row's file: the list has its keys back"
  ql_key "$ESC"
  ql_is "$(ql_closed 2)" yes "Esc closed it"
  ql_is "$([ -n "$(bounds "$MAIN")" ] && echo yes)" yes "the main window is still there after Esc"

  # Held down: opened once, not closed and opened by the key's repeats.
  mt activate "$PID" >/dev/null; sleep 0.3; mt hold "$SPACE" 12; sleep 1.5
  ql_is "$(ql_count 'Quick Look: shows') opened, $(ql_count 'Quick Look: closed') closed" "4 opened, 2 closed" "a held Space opened it once"
  # The panel still knows a Space after a held one.
  ql_key "$SPACE"
  ql_is "$(ql_closed 3)" yes "the next Space closed it"
  ql_key "$SPACE"
  ql_is "$(ql_shows 5)" "$(nfc "$other")" "and the one after opened it again"
  # Its file deleted while it shows.
  ql_is "$(ql_count 'Quick Look: closed')" 3 "it is still open before its file is deleted"
  rm -f "$other"
  ql_is "$(ql_closed 4)" yes "it closed after its file was deleted"
  ql_key "$SPACE"; sleep 2
  ql_is "$(ql_count 'Quick Look: shows')" 5 "Space on the deleted file opened nothing"

  # Dark, and the keys' list in Help.
  appearance dark
  ql_key "$HOME_KEY"; ql_key "$SPACE"
  [ "$(ql_count 'Quick Look: shows')" = 5 ] && { sleep 1; ql_key "$DOWN"; ql_key "$SPACE"; }
  ql_is "$(ql_shows 6)" "$(nfc "$shown")" "the other file opened, in dark"
  sleep 1.5; screen "$OUT/quicklook-dark.png"
  ql_is "$(ql_darker "$OUT/quicklook-dark.png" "$OUT/quicklook-light.png")" yes "the panel and MDM behind it are dark"
  ql_key "$ESC"; ql_closed 5 >/dev/null
  ql_keys shortcuts-dark
  appearance light
  ql_keys shortcuts
  if mdm_exit; then check PASS "Quick Look: /exit quit MDM in $EXIT_SECONDS s after it"; else check FAIL "Quick Look: /exit quit MDM: $EXIT_SECONDS"; fi
}

# The system's framework MDM is linked to. macOS 11, the oldest MDM runs on, has QuickLookUI only
# inside Quartz.framework (at the top since macOS 12): a program that needs it elsewhere doesn't
# start there. A weak link may be missing, and is allowed.
ql_link() {
  local libs quick bad
  { otool -L "$MDM_EXE"; otool -l "$MDM_EXE" | grep -A 4 'LC_BUILD_VERSION\|LC_VERSION_MIN'; } >"$OUT/otool.txt" 2>&1
  # "<load command> <path>" of every library.
  libs=$(otool -l "$MDM_EXE" | awk '$1 == "cmd" {c = $2} $1 == "name" && c ~ /DYLIB$/ {print c, $2}')
  quick=$(echo "$libs" | grep -i 'quick *look\|/Quartz\.framework/')
  echo "  otool -L, $(uname -m):"; grep -i 'quick *look\|/Quartz\.framework/' "$OUT/otool.txt"; grep -i 'minos\|version ' "$OUT/otool.txt" | grep -v compat
  bad=$(echo "$quick" | grep -v '^LC_LOAD_WEAK_DYLIB ' | grep -v ' /System/Library/Frameworks/Quartz\.framework/')
  if [ -z "$quick" ]; then
    check FAIL "Quick Look: the program is linked to the system's framework (otool.txt)"
  elif [ -n "$bad" ]; then
    check FAIL "Quick Look: macOS 11 has the framework where the program looks for it: $(echo "$bad" | tr '\n' ';')"
  else
    check PASS "Quick Look: macOS 11 has the framework where the program looks for it: $(echo "$quick" | tr '\n' ';')"
  fi
}

# The mouse, other windows, hiding, minimizing and quitting with the panel open, and other kinds
# of files, in a list of its own.
ql_windows() {
  local DATA="$WORK/ql-data-windows" DL="$WORK/ql-Files" a b first second n x y opts kind f code
  mdm_settings "$DATA" "$DL" follow '"show_complete":false'
  MDM_LOG="$QL_LOG" mdm_start "$OUT/mdm-stdout-ql-windows.log" || { check FAIL "Quick Look: MDM started for its windows"; return; }
  mdm /d "$BASE/gen/4K/apple.txt" /p "$DL" /n; a=$(ql_file apple.txt)
  mdm /d "$BASE/gen/4K/banana.txt" /p "$DL" /n; b=$(ql_file banana.txt)
  [ -n "$a" ] && [ -n "$b" ] || { check FAIL "Quick Look: two files downloaded"; mdm_exit; return; }
  printf 'An apple\n' >"$a"; printf 'A banana\n' >"$b"
  sleep 2; park

  # The other row clicked while the panel is open: MDM's window has the keys then, the panel
  # follows. Space there, held half a second, closes it; one more Space opens it again.
  ql_key "$HOME_KEY"; ql_key "$SPACE"
  first=$(ql_shows 1)
  second=$b; [ "$first" = "$(nfc "$b")" ] && second=$a
  sleep 1.5
  # The second row, at the window's right edge, which the panel leaves free.
  read -r x y n _ < <(bounds "$MAIN")
  x=$((x + n - 30)); y=$((y + 173))
  mt windows "$PID" >"$OUT/quicklook-windows-mouse.txt"
  ql_is "$(ql_panel_at "$x" "$y")" free "the panel leaves the second row's end free for the mouse"
  mt click "$x" "$y"; park
  ql_is "$(ql_shows 2)" "$(nfc "$second")" "a click on another row took the open panel there"
  sleep 1; screen "$OUT/quicklook-click.png"
  mt hold "$SPACE" 0
  ql_is "$(ql_closed 1)" yes "Space after the click closed it"
  sleep 1; mt key "$SPACE"
  n=$(ql_shows 3)
  ql_is "$n" "$(nfc "$second")" "one Space opened it again after that"
  if [ -z "$n" ]; then
    mt key "$SPACE"
    log "Quick Look: a second Space opened: '$(ql_shows 3)'"
  fi
  ql_agree "after the mouse"

  # Another window of MDM's.
  ql_open "before another window"
  if opts=$(opened mdm /show options); then
    sleep 2; screen "$OUT/quicklook-options.png"
    ql_is "$(ql_state)" closed "it closed when Options opened: it would hide it"
    ql_agree "with Options open"
    ql_is "$([ -n "$(bounds "$opts")" ] && echo yes)" yes "Options is on screen"
    escape
    for _ in $(seq 10); do [ -z "$(bounds "$opts")" ] && break; sleep 0.5; done
    ql_is "$(bounds "$opts")" "" "Esc closed Options"
  else
    check FAIL "Quick Look: Options opened while the panel was open"
  fi
  ql_open "after Options"

  # Hidden with Cmd+H, and back.
  ql_hide
  screen "$OUT/quicklook-hidden.png"
  ql_is "$HIDDEN" "hidden true, the main window gone" "Cmd+H hid MDM"
  ql_is "$(ql_state), $([ -n "$(ql_panel)" ] && echo on screen)" "closed, " "the panel went with it"
  mt unhide "$PID" >/dev/null; sleep 2; screen "$OUT/quicklook-unhidden.png"
  ql_is "$([ -n "$(bounds "$MAIN")" ] && echo yes)" yes "MDM came back"
  ql_agree "after Cmd+H"
  ql_open "after Cmd+H"
  ql_shut

  # A picture, a PDF and a video, each found by its name's first letter (P, D, M).
  screencapture -x -v -V 3 "$WORK/ql-made.mov" >/dev/null 2>&1
  cp "$OUT/main-done.png" "$WORK/ql-made.png"
  sips -s format pdf "$WORK/ql-made.png" --out "$WORK/ql-made.pdf" >/dev/null 2>&1
  for kind in picture.png:35 document.pdf:2 movie.mov:46; do
    code=${kind#*:}; kind=${kind%:*}
    [ -s "$WORK/ql-made.${kind#*.}" ] || { check FAIL "Quick Look: the runner made a ${kind#*.}"; continue; }
    mdm /d "$BASE/gen/4K/$kind" /p "$DL" /n
    f=$(ql_file "$kind") || { check FAIL "Quick Look: $kind downloaded"; continue; }
    cp "$WORK/ql-made.${kind#*.}" "$f"; sleep 1
    ql_key "$code"; sleep 1.5
    n=$(($(ql_count 'Quick Look: shows') + 1))
    ql_key "$SPACE"
    ql_is "$(ql_shows "$n")" "$(nfc "$f")" "it opened for $kind"
    sleep 2; screen "$OUT/quicklook-${kind%.*}.png"
    ql_shut
  done

  # Minimized, and back. The first row's file is a text, whose panel leaves the button free.
  ql_key "$HOME_KEY"
  ql_open "before minimizing"
  ql_minimize; screen "$OUT/quicklook-minimized.png"
  ql_is "$(bounds "$MAIN")" "" "the main window is minimized"
  ql_is "$(ql_state), $([ -n "$(ql_panel)" ] && echo on screen)" "closed, " "the panel went to the Dock with it"
  mdm; sleep 3
  ql_is "$([ -n "$(bounds "$MAIN")" ] && echo yes)" "$PLAIN_BACK" "MDM started again brings its window back as it does without the panel"
  if [ -n "$(bounds "$MAIN")" ]; then ql_open "after minimizing"; ql_shut; fi
  mdm_exit || check FAIL "Quick Look: /exit quit MDM after minimizing: $EXIT_SECONDS"
  MDM_LOG="$QL_LOG" mdm_start "$OUT/mdm-stdout-ql-exit.log" || { check FAIL "Quick Look: MDM started again"; return; }
  ql_key "$HOME_KEY"

  # Quit with the panel open: by /exit, then as Cmd+Q does.
  ql_open "before /exit"
  if mdm_exit; then check PASS "Quick Look: /exit quit MDM in $EXIT_SECONDS s with the panel open"; else check FAIL "Quick Look: /exit quit MDM with the panel open: $EXIT_SECONDS"; fi
  MDM_LOG="$QL_LOG" mdm_start "$OUT/mdm-stdout-ql-quit.log" || { check FAIL "Quick Look: MDM started again"; return; }
  ql_key "$HOME_KEY"; ql_open "before Cmd+Q"
  mt activate "$PID" >/dev/null; sleep 0.4; mt key 12 cmd
  for _ in $(seq 60); do kill -0 "$PID" 2>/dev/null || break; sleep 0.5; done
  if kill -0 "$PID" 2>/dev/null; then
    check FAIL "Quick Look: Cmd+Q quit MDM with the panel open"; mdm_exit
  else
    code=0; wait "$PID" 2>/dev/null || code=$?
    ql_is "$code" 0 "Cmd+Q quit MDM with the panel open, with exit code 0"
  fi
  ql_is "$(ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null | grep -i 'mister')" "" "macOS wrote no crash report of MDM"
}
# What Cmd+H and minimizing do to MDM without the panel, for ql_windows to compare with.
ql_plain() {
  local DATA="$WORK/ql-data-plain" DL="$WORK/ql-Files"
  mdm_settings "$DATA" "$DL" follow '"show_complete":false'
  mdm_start "$OUT/mdm-stdout-ql-plain.log" || { check FAIL "Quick Look: MDM started for its windows alone"; return; }
  sleep 5; ql_hide; PLAIN_HIDDEN=$HIDDEN
  screen "$OUT/plain-hidden.png"
  mt unhide "$PID" >/dev/null; sleep 2
  ql_minimize; mdm; sleep 3
  PLAIN_BACK=$([ -n "$(bounds "$MAIN")" ] && echo yes)
  log "without the panel: Cmd+H: $PLAIN_HIDDEN; back from minimized: ${PLAIN_BACK:-no}"
  mdm_exit || check FAIL "Quick Look: /exit quit MDM (its windows alone): $EXIT_SECONDS"
  mkdir -p "$OUT/logs-plain"; cp -R "$DATA/logs/." "$OUT/logs-plain/" 2>/dev/null
}
# Cmd+H; sets HIDDEN to what macOS says of MDM and how many of its windows are left on screen.
ql_hide() {
  mt activate "$PID" >/dev/null; sleep 0.4; mt key 4 cmd; sleep 2
  HIDDEN="hidden $(mt hidden "$PID"), the main window $([ -n "$(bounds "$MAIN")" ] && echo on screen || echo gone)"
}
# The yellow button of the main window's title bar.
ql_minimize() {
  local x y
  read -r x y _ < <(bounds "$MAIN")
  mt click $((x + 39)) $((y + 16)); park; sleep 3
}
# The panel open: as it is, or by one Space.
ql_open() { # <when>
  local n
  [ -n "$(ql_panel)" ] && return 0
  n=$(($(ql_count 'Quick Look: shows') + 1))
  ql_key "$SPACE"
  ql_is "$([ -n "$(ql_shows "$n")" ] && echo yes)" yes "one Space opened it $1"
  sleep 1
}
ql_shut() {
  local n
  [ -n "$(ql_panel)" ] || return 0
  n=$(($(ql_count 'Quick Look: closed') + 1))
  ql_key "$ESC"; ql_closed "$n" >/dev/null
}
# open or closed, by the last word in MDM's log.
ql_state() {
  case "$(cat "$DATA"/logs/* 2>/dev/null | grep 'Quick Look: shows\|Quick Look: closed' | tail -1)" in
    *'Quick Look: shows'*) echo open ;;
    *) echo closed ;;
  esac
}
# The panel's bounds "x y w h": MDM's one large window above the others.
ql_panel() { mt windows "$PID" | awk -F'\t' '$3 > 0 && $3 < 20 && $6 > 200 {print $4, $5, $6, $7; exit}'; }
ql_panel_at() { # <x> <y>: free, or covered by the panel
  ql_panel | awk -v x="$1" -v y="$2" '{seen = 1; print (x >= $1 && x < $1 + $3 && y >= $2 && y < $2 + $4) ? "covered" : "free"} END {if (!seen) print "no panel"}'
}
# What MDM believes is what is on screen: no panel left behind without its file.
ql_agree() { # <when>
  local seen=closed
  [ -n "$(ql_panel)" ] && seen=open
  ql_is "$seen" "$(ql_state)" "the panel on screen is as MDM has it ($(ql_state)) $1"
}

# The keys' list in a long language and in one from right to left.
ql_languages() {
  local DATA lang
  for lang in de ar; do
    DATA="$WORK/ql-data-$lang"
    mdm_settings "$DATA" "$WORK/ql-Downloads" follow "\"language\":\"$lang\""
    mdm_start "$OUT/mdm-stdout-ql-$lang.log" || { check FAIL "Quick Look: MDM started in $lang"; continue; }
    ql_keys "shortcuts-$lang"
    mdm_exit || check FAIL "Quick Look: /exit quit MDM in $lang: $EXIT_SECONDS"
  done
}

# Help, Keyboard shortcuts: its picture, <out>/<name>.png, and the window closed again.
ql_keys() {
  local keys
  if keys=$(opened mdm /show shortcuts); then
    sleep 2; park; shoot "$keys" "$OUT/$1.png"; escape
  else
    check FAIL "Quick Look: the keys' list opened ($1)"
  fi
}
# yes when picture <1> has less than half the light of picture <2>.
ql_darker() {
  local f
  for f in "$1" "$2"; do sips -s format bmp "$f" --out "$WORK/light-$(basename "$f").bmp" >/dev/null 2>&1 || { echo "no picture"; return; }; done
  python3 -c 'import sys
def light(f):
    b = open(f, "rb").read()
    # One colour of every 97th pixel (never its opacity).
    px = b[int.from_bytes(b[10:14], "little"):][::97 * (b[28] // 8)]
    return sum(px) / len(px)
a, b = map(light, sys.argv[1:])
print("yes" if a * 2 < b else f"no: {a:.0f} and {b:.0f} of 255")' "$WORK/light-$(basename "$1").bmp" "$WORK/light-$(basename "$2").bmp"
}

# A key for the window in front of MDM's (the panel, while it is open).
ql_key() { mt activate "$PID" >/dev/null; sleep 0.4; mt key "$1"; sleep 0.8; }
ql_count() { cat "$DATA"/logs/* 2>/dev/null | grep -c "$1"; }
# A finished download under $DL by its name's pattern, within 30 s.
ql_file() {
  local f
  for _ in $(seq 60); do
    f=$(find "$DL" -name "$1" 2>/dev/null | head -1)
    [ -n "$f" ] && { echo "$f"; return 0; }
    sleep 0.5
  done
  return 1
}
# One spelling of accented letters (macOS's paths may have them in two parts).
nfc() { python3 -c 'import sys, unicodedata; print(unicodedata.normalize("NFC", sys.argv[1]))' "$1"; }
# The file of the panel's <n>th "shows" line, within 10 s; empty when there is none.
ql_shows() {
  for _ in $(seq 20); do
    [ "$(ql_count 'Quick Look: shows')" -ge "$1" ] && break
    sleep 0.5
  done
  nfc "$(cat "$DATA"/logs/* 2>/dev/null | grep 'Quick Look: shows' | sed -n "$1p" | sed -e 's/.*Quick Look: shows "//' -e 's/"$//')"
}
ql_closed() { # yes once it closed <n> times, within 10 s
  for _ in $(seq 20); do
    [ "$(ql_count 'Quick Look: closed')" -ge "$1" ] && { echo yes; return; }
    sleep 0.5
  done
  echo no
}
ql_is() { # <what was seen> <what should be> <text>
  if [ "$1" = "$2" ]; then check PASS "Quick Look: $3"; else check FAIL "Quick Look: $3 (seen: '$1', not '$2')"; fi
}

ql_link
ql_main
ql_plain
ql_windows
ql_languages
mkdir -p "$OUT/logs-quicklook" "$OUT/logs-quicklook-windows"
cp -R "$WORK/ql-data/logs/." "$OUT/logs-quicklook/" 2>/dev/null
cp -R "$WORK/ql-data-windows/logs/." "$OUT/logs-quicklook-windows/" 2>/dev/null

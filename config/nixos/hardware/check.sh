# Checks each part of the MacBook Pro A1990 and writes a report. Changes nothing.
#   a1990-check            print the report
#   a1990-check --window   show it, then ask about what only a person can judge

report=$(mktemp)

result() {
  printf '%-7s %-18s %s\n' "$1" "$2" "$3" >>"$report"
}

# has <part> <details>: working if there are details, missing if not
has() {
  if [ -n "$2" ]; then result OK "$1" "$2"; else result MISSING "$1" "not found"; fi
}

input_named() {
  awk -F'"' -v want="$1" '/^N: Name=/ && tolower($2) ~ want { print $2; exit }' /proc/bus/input/devices
}

driver_of() {
  local card link
  for card in /sys/class/drm/card*/device/driver; do
    link=$(basename "$(readlink -f "$card")")
    if [ "$link" = "$1" ]; then echo "$link"; return; fi
  done
}

first_line() {
  head -n 1 2>/dev/null || true
}

model=$(cat /sys/class/dmi/id/product_name 2>/dev/null || echo unknown)
{
  echo "A1990 hardware report, $(date '+%Y-%m-%d %H:%M')"
  echo "Model $model, Linux $(uname -r), system $(basename "$(readlink -f /run/current-system)" | cut -c 34-)"
  echo
} >"$report"
if [ "$model" != MacBookPro15,1 ] && [ "$model" != MacBookPro15,3 ]; then
  result NOTE Model "this is not an A1990, so expect missing parts"
fi

has Keyboard "$(input_named 'apple internal keyboard')"
has Trackpad "$(input_named 'apple.*trackpad|bcm5974|touchpad')"
has "Touch Bar" "$(input_named 'touch ?bar|dynamic function row' || true)"
has "Screen (Intel)" "$(driver_of i915)"
if [ -n "$(driver_of amdgpu)" ]; then
  result OK "Radeon" "driver on, power state $(cat /sys/bus/pci/drivers/amdgpu/0*/power/runtime_status 2>/dev/null | first_line)"
elif grep -q 'modprobe.blacklist=amdgpu' /proc/cmdline; then
  result NOTE Radeon "turned off by the radeon-off boot entry"
else
  result MISSING Radeon "no driver"
fi
has Brightness "$(find /sys/class/backlight -mindepth 1 -printf '%f ' 2>/dev/null)"
has "Keyboard light" "$(find /sys/class/leds -mindepth 1 -name '*kbd*' -printf '%f ' 2>/dev/null)"
has Sound "$(aplay -l 2>/dev/null | awk -F'[][]' '/^card/ { print $2 "/" $4 }' | sort -u | paste -sd ' ')"
has Microphone "$(arecord -l 2>/dev/null | awk -F'[][]' '/^card/ { print $2 "/" $4 }' | sort -u | paste -sd ' ')"
has Camera "$(v4l2-ctl --list-devices 2>/dev/null | first_line)"

wifi=$(find /sys/class/net -mindepth 1 -maxdepth 1 -exec test -d '{}/wireless' \; -printf '%f' -quit)
if [ -n "$wifi" ]; then
  result OK Wi-Fi "$wifi, $(nmcli --terse --fields SSID device wifi list 2>/dev/null | grep -c . || true) networks in range"
elif [ ! -d /var/lib/apple-firmware/brcm ]; then
  result MISSING Wi-Fi "Apple firmware not found, run: sudo apple-firmware"
else
  result MISSING Wi-Fi "firmware is there, but no Wi-Fi device"
fi
has Bluetooth "$(find /sys/class/bluetooth -mindepth 1 -printf '%f ' 2>/dev/null)"

battery=$(find /sys/class/power_supply -mindepth 1 -name 'BAT*' -print -quit)
if [ -n "$battery" ]; then
  result OK Battery "$(cat "$battery/capacity")%, $(cat "$battery/status"), $(cat "$battery/cycle_count" 2>/dev/null || echo '?') cycles"
else
  result MISSING Battery "not found"
fi
has "Internal disk" "$(lsblk --nodeps --noheadings --output NAME,SIZE,MODEL | awk '/^nvme/ { $1 = $1; print }' | first_line)"
has Temperature "$(awk '{ if ($1 > max) max = $1 } END { if (max) printf "%.0f degrees at the hottest sensor", max / 1000 }' /sys/class/thermal/thermal_zone*/temp 2>/dev/null)"
has "Sleep" "$(sed -n 's/.*\[\(.*\)\].*/\1/p' /sys/power/mem_sleep 2>/dev/null)"
if [ "$(cat /sys/power/suspend_stats/fail 2>/dev/null || echo 0)" != 0 ]; then
  result PROBLEM Sleep "failed $(cat /sys/power/suspend_stats/fail) times, last at $(cat /sys/power/suspend_stats/last_failed_dev)"
elif [ "$(cat /sys/power/suspend_stats/success 2>/dev/null || echo 0)" != 0 ]; then
  result OK "Woke from sleep" "$(cat /sys/power/suspend_stats/success) times since startup"
fi
broken=$(systemctl --failed --plain --no-legend | awk '{ print $1 }' | paste -sd ' ')
if [ -n "$broken" ]; then result PROBLEM Services "$broken"; else result OK Services "nothing failed"; fi

if [ "${1-}" != --window ]; then
  cat "$report"
  rm "$report"
  exit 0
fi

ask() {
  if zenity --question --title "Hardware check" --width 420 --ok-label Yes --cancel-label No --text "$2"; then
    result OK "$1" "works, says you"
  else
    result PROBLEM "$1" "does not work, says you"
  fi
}

echo >>"$report"
speaker-test --channels 2 --test wav --nloops 1 >/dev/null 2>&1 || true
ask Speakers "You should have heard a voice from the left and right speakers. Did you?"
ask Trackpad "Do two-finger scrolling, tap to click and pinch feel right?"
ask "Touch Bar" "Does the Touch Bar show brightness and volume buttons, and do they work?"
if zenity --question --title "Hardware check" --width 420 --ok-label "Try it" --cancel-label Skip \
  --text "Close the lid, wait a minute and open it again. The Mac should wake up and ask for your password.

If the screen stays black for a minute, hold the power button to turn the Mac off, start again and pick the <b>radeon-off</b> entry."; then
  ask Sleep "Did it wake up properly?"
fi

saved=~/a1990-report-$(date +%Y%m%d-%H%M).txt
mv "$report" "$saved"
zenity --text-info --title "Hardware check: saved as $(basename "$saved")" --font Monospace \
  --width 860 --height 640 --filename "$saved"

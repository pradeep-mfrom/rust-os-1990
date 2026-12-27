# The installer window. It only asks questions; install.sh does the work.

readonly TITLE="Install on this Mac"
log=$(mktemp)

say() {
  zenity "--$1" --title "$TITLE" --width 480 --text "$2"
}

if ! apple_disk=$(sudo a1990-install list) || [ -z "$apple_disk" ]; then
  say info "<b>Make room for Linux first</b>

1. Start macOS and open <b>Disk Utility</b>.
2. Select the internal disk and click <b>Partition</b>, then <b>+</b>.
3. Choose <b>Add Partition</b>, not Add Volume.
4. Name it <b>LINUX</b>, choose the format <b>ExFAT</b>, and give it at least 40 GB. 100 GB or more is better, because the size cannot be changed later.
5. Click <b>Apply</b>, then start from this USB stick again.

This installer only uses a partition with that name, so macOS stays safe."
  exit 0
fi

mapfile -t rows < <(tr '\t' '\n' <<<"$apple_disk")
part=$(zenity --list --title "$TITLE" --width 620 --height 300 \
  --text "Where should Linux go? Everything in the partition you pick is erased." \
  --column Partition --column "Size (GB)" --column "What it is" "${rows[@]}") || exit 0
[ -n "$part" ] || exit 0

full_name="" login=""
while true; do
  answers=$(zenity --forms --title "$TITLE" --width 480 --separator $'\n' \
    --text "The password signs you in and unlocks the disk at startup.
It cannot be recovered. Use at least 8 characters.
At startup the keyboard is in US layout." \
    --add-entry "Your name" --add-entry "Login name (small letters)" \
    --add-password "Password" --add-password "Password again") || exit 0
  { read -r full_name; read -r login; IFS= read -r password; IFS= read -r again; } <<<"$answers"$'\n' || true
  if [[ ! "$login" =~ ^[a-z][a-z0-9_-]{0,30}$ ]]; then
    say error "The login name may only use small letters, digits, - and _, and must start with a letter."
  elif [ "${#password}" -lt 8 ]; then
    say error "The password needs at least 8 characters."
  elif [ "$password" != "$again" ]; then
    say error "The two passwords are different."
  else
    break
  fi
done

zenity --question --title "$TITLE" --width 480 --icon-name dialog-warning \
  --ok-label "Erase and install" --cancel-label "Cancel" --default-cancel \
  --text "Everything in <b>$part</b> will be erased and replaced with Linux.

macOS and every other partition stay as they are." || exit 0

set +e
printf '%s\n' "$password" | sudo a1990-install run "$part" "$login" "$full_name" 2>&1 |
  tee "$log" |
  sed --unbuffered -n 's/^step: /# /p' |
  zenity --progress --pulsate --auto-close --no-cancel --title "$TITLE" --width 480
result=${PIPESTATUS[1]}
set -e

if [ "$result" = 0 ]; then
  if zenity --question --title "$TITLE" --width 480 --ok-label "Restart now" --cancel-label "Later" \
    --text "<b>Linux is installed.</b>

To start it, hold <b>Option (⌥)</b> while the Mac starts and pick <b>EFI Boot</b>. macOS is still there under its own name."; then
    systemctl reboot
  fi
else
  zenity --text-info --title "The installation stopped" --width 720 --height 480 --filename "$log"
fi

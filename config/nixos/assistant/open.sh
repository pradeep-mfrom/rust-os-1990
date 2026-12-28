# Opens the assistant: gets the model the first time, starts the chat page and
# shows the window. The model leaves memory by itself soon after.

wish=""
[ "${1:-}" = --talk ] && wish="talk"

# One window is enough; a second start only wakes the first.
if busctl --user status org.a1990.Assistant > /dev/null 2>&1; then
  if [ -n "$wish" ]; then
    gapplication action org.a1990.Assistant talk
  else
    gapplication launch org.a1990.Assistant
  fi
  exit
fi

key="$XDG_RUNTIME_DIR/a1990-assistant.key"
trap 'systemctl --user stop a1990-assistant' EXIT

complete=yes
for file in $A1990_MODELS; do
  [ -e "$file" ] || complete=no
done
if [ "$complete" = no ]; then
  zenity --question --title Assistant --width 440 --ok-label Download \
    --text "The assistant needs its models ($A1990_MODELS_SIZE): one for language and small ones for search, speech and privacy. They are downloaded once and then work without internet." || exit 0
  if ! systemctl start a1990-model-download | zenity --progress --pulsate --auto-close --no-cancel \
    --title Assistant --width 440 --text "Downloading the models ($A1990_MODELS_SIZE). This can take a while."; then
    zenity --error --title Assistant --width 440 --text "The download did not finish. Check the internet connection and open Assistant again."
    exit 1
  fi
fi

rm -f "$key"
systemctl --user restart a1990-assistant || true
for _ in $(seq 50); do
  [ -s "$key" ] && break
  sleep 0.1
done
if [ ! -s "$key" ]; then
  zenity --error --title Assistant --width 440 --text "The assistant could not start."
  exit 1
fi
assistant-window http://127.0.0.1:7799/ "$key" ${wish:+"$wish"}

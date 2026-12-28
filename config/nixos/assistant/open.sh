# Opens the assistant: gets the model the first time, starts the chat page and
# shows the window. The model leaves memory by itself soon after.

key="$XDG_RUNTIME_DIR/a1990-assistant.key"
trap 'systemctl --user stop a1990-assistant' EXIT

if [ ! -f "$A1990_MODEL" ]; then
  zenity --question --title Assistant --width 440 --ok-label Download \
    --text "The assistant needs a language model ($A1990_MODEL_SIZE). It is downloaded once and then works without internet." || exit 0
  if ! systemctl start a1990-model-download | zenity --progress --pulsate --auto-close --no-cancel \
    --title Assistant --width 440 --text "Downloading the model ($A1990_MODEL_SIZE). This can take a while."; then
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
assistant-window http://127.0.0.1:7799/ "$key"

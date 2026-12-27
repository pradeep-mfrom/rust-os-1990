# Opens the assistant: gets the model the first time, starts it, shows the window,
# and stops the model again when the window closes, so it uses no memory.

trap 'systemctl stop a1990-model a1990-chat' EXIT

if [ ! -f "$A1990_MODEL" ]; then
  zenity --question --title Assistant --width 440 --ok-label Download \
    --text "The assistant needs a language model ($A1990_MODEL_SIZE). It is downloaded once and then works without internet." || exit 0
  if ! systemctl start a1990-model-download | zenity --progress --pulsate --auto-close --no-cancel \
    --title Assistant --width 440 --text "Downloading the model ($A1990_MODEL_SIZE). This can take a while."; then
    zenity --error --title Assistant --width 440 --text "The download did not finish. Check the internet connection and open Assistant again."
    exit 1
  fi
fi

if ! systemctl start a1990-chat; then
  zenity --error --title Assistant --width 440 --text "The assistant could not start."
  exit 1
fi
assistant-window http://127.0.0.1:7799/

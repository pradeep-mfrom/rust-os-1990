# Stands in for LibreOffice until it is installed: offers the download, installs
# it from Flathub and opens it, with the document you clicked if there was one.

app=org.libreoffice.LibreOffice
ask=(zenity --title LibreOffice --width 440)

# Two clicks, or a click before the menu noticed the new app.
if flatpak info "$app" >/dev/null 2>&1; then exec flatpak run "$app" "$@"; fi

"${ask[@]}" --question --ok-label Download \
  --text "LibreOffice opens and writes documents, spreadsheets and presentations, including Microsoft Office files. It is not on this computer yet.

Downloading it needs the internet and can take a while." || exit 0

if ! flatpak install --system --noninteractive flathub "$app" | "${ask[@]}" --progress --pulsate \
  --auto-close --no-cancel --text "Downloading and installing LibreOffice."; then
  "${ask[@]}" --error --text "LibreOffice could not be installed. Check the internet connection and try again."
  exit 1
fi
exec flatpak run "$app" "$@"

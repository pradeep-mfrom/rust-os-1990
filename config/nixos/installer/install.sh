# The part of the installer that changes the disk. The window in gui.sh calls it.
#
#   a1990-install list
#       Prints the partitions it may use: <partition> TAB <GB> TAB <what it is>
#   a1990-install run <partition> <login> <full name>    (password on stdin)
#       Replaces that one partition with Linux.
#
# Safety: a partition is only ever used if you named it LINUX in Disk Utility, or
# if this installer made it before. APFS (macOS) and Apple's EFI partition are
# refused by type, and every other partition entry is compared before and after.

readonly MIN_BYTES=$((40 * 1000 * 1000 * 1000))
readonly BOOT_BYTES=$((2 * 1024 * 1024 * 1024))
readonly TYPE_BASIC=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7 # exFAT and MS-DOS
readonly TYPE_HFS=48465300-0000-11AA-AA11-00306543ECAC   # Mac OS Extended
readonly TYPE_LINUX=0FC63DAF-8483-4772-8E79-3D69D8477DE4
readonly TYPE_EFI=C12A7328-F81F-11D2-BA4B-00A0C93EC93B

die() {
  echo "error: $*" >&2
  exit 1
}

step() {
  echo "step: $*"
}

# Sets disk and number for a partition such as /dev/nvme0n1p3.
locate() {
  local sys
  [ -b "$1" ] || die "$1 is not a partition"
  sys=$(readlink -f "/sys/class/block/$(basename "$1")")
  [ -f "$sys/partition" ] || die "$1 is not a partition"
  number=$(<"$sys/partition")
  disk=/dev/$(basename "$(dirname "$sys")")
}

# One partition entry of a disk, as JSON with its number added.
entries() {
  sfdisk --json "$1" | jq -c '.partitiontable.partitions[]
    | . + {number: (.node | capture("(?<n>[0-9]+)$").n | tonumber)}'
}

# Prints what a partition is if it may be used, and fails if it may not.
usable() {
  local entry type name label fs bytes
  locate "$1"
  [ "$(cat "/sys/class/block/$(basename "$disk")/removable")" = 0 ] || return 1
  [ "$(lsblk --nodeps --noheadings --output TRAN "$disk" | tr -d ' ')" != usb ] || return 1
  [ "$(sfdisk --json "$disk" 2>/dev/null | jq -r .partitiontable.label)" = gpt ] || return 1

  entry=$(entries "$disk" | jq -c "select(.number == $number)")
  type=$(jq -r '.type' <<<"$entry")
  name=$(jq -r '.name // ""' <<<"$entry")
  fs=$(blkid --probe --match-tag TYPE --output value "$1" || true)
  label=$(blkid --probe --match-tag LABEL --output value "$1" || true)
  bytes=$(blockdev --getsize64 "$1")

  [ "$fs" != apfs ] || return 1
  [ "$bytes" -ge "$MIN_BYTES" ] || return 1

  if [ "$type" = "$TYPE_LINUX" ] && [ "$name" = A1990-LINUX ]; then
    echo "Linux from an earlier install"
  elif [[ "$type" = "$TYPE_BASIC" || "$type" = "$TYPE_HFS" ]] &&
    [[ "${name^^}" = LINUX || "${label^^}" = LINUX ]]; then
    echo "The LINUX partition you made in macOS"
  else
    return 1
  fi
}

list() {
  local part what
  for part in $(lsblk --noheadings --raw --output PATH,TYPE | awk '$2 == "part" { print $1 }'); do
    if what=$(usable "$part"); then
      printf '%s\t%s\t%s\n' "$part" "$(($(blockdev --getsize64 "$part") / 1000000000))" "$what"
    fi
  done
}

# Everything on the disk except the partitions given as numbers.
others() {
  local keep=$1
  shift
  entries "$keep" | jq -c --args 'select([.number | tostring] | inside($ARGS.positional) | not)' "$@" | sort
}

run() {
  local part=$1 login=$2 full_name=$3 password
  IFS= read -r password || true

  [ "$(id -u)" = 0 ] || die "run this as root"
  [[ "$login" =~ ^[a-z][a-z0-9_-]{0,30}$ ]] ||
    die "the login name may only use small letters, digits, - and _"
  ! getent passwd "$login" >/dev/null || [ "$login" = live ] || die "the login name $login is taken by the system"
  [[ "$full_name" != *[:,]* ]] || die "the full name may not contain : or ,"
  [ "${#password}" -ge 8 ] || die "the password needs at least 8 characters"
  usable "$part" >/dev/null || die "$part is not a partition this installer may use"
  locate "$part"
  # What an attempt that failed halfway left behind.
  if [ "$(findmnt --noheadings --output SOURCE /mnt)" = /dev/mapper/a1990 ]; then umount --recursive /mnt; fi
  ! mountpoint --quiet /mnt || die "/mnt is in use"

  # A partition from an earlier install sits right behind its boot partition.
  local entry start size sector remove=("$number") boot
  entry=$(entries "$disk" | jq -c "select(.number == $number)")
  start=$(jq .start <<<"$entry")
  size=$(jq .size <<<"$entry")
  sector=$(blockdev --getss "$disk")
  boot=$(entries "$disk" | jq -c "select(.name == \"A1990-BOOT\" and .start + .size == $start)")
  if [ -n "$boot" ]; then
    remove+=("$(jq .number <<<"$boot")")
    size=$((size + $(jq .size <<<"$boot")))
    start=$(jq .start <<<"$boot")
  fi

  step "Checking the disk"
  local mounted
  for mounted in $(lsblk --noheadings --raw --output MOUNTPOINTS "$disk" | grep / || true); do
    umount "$(printf '%b' "$mounted")"
  done
  if [ -e /dev/mapper/a1990 ]; then cryptsetup close a1990; fi
  sfdisk --dump "$disk" >/tmp/partition-table-before
  local before after
  before=$(others "$disk" "${remove[@]}")

  step "Making room for Linux"
  local boot_sectors=$((BOOT_BYTES / sector))
  undo() {
    sfdisk --quiet "$disk" </tmp/partition-table-before
    die "$1, so the old partition table was put back"
  }
  sfdisk --quiet --delete "$disk" "${remove[@]}" || undo "the old partition could not be removed"
  sfdisk --quiet --append --wipe-partitions always "$disk" <<TABLE || undo "the new partitions could not be made"
start=$start, size=$boot_sectors, type=$TYPE_EFI, name="A1990-BOOT"
start=$((start + boot_sectors)), size=$((size - boot_sectors)), type=$TYPE_LINUX, name="A1990-LINUX"
TABLE
  partx --update "$disk" 2>/dev/null || true
  udevadm settle
  after=$(entries "$disk" | jq -c 'select(.name != "A1990-BOOT" and .name != "A1990-LINUX")' | sort)
  if [ "$before" != "$after" ]; then
    undo "another partition would have changed"
  fi

  local boot_part linux_part
  boot_part=$(entries "$disk" | jq -r 'select(.name == "A1990-BOOT").node')
  linux_part=$(entries "$disk" | jq -r 'select(.name == "A1990-LINUX").node')
  [ -b "$boot_part" ] && [ -b "$linux_part" ] || die "the new partitions did not appear"

  step "Encrypting the Linux partition"
  mkfs.vfat -F 32 -n A1990BOOT "$boot_part" >/dev/null
  printf %s "$password" | cryptsetup luksFormat --batch-mode --type luks2 --key-file - "$linux_part"
  printf %s "$password" | cryptsetup open --allow-discards --key-file - "$linux_part" a1990
  mkfs.ext4 -q -L a1990 /dev/mapper/a1990

  mkdir -p /mnt
  mount /dev/mapper/a1990 /mnt
  mkdir /mnt/boot
  mount -o umask=0077 "$boot_part" /mnt/boot

  step "Copying the system (this takes a few minutes)"
  nixos-install --root /mnt --system "$A1990_SYSTEM" \
    --no-root-password --no-channel-copy --option substituters ""

  step "Creating your account"
  nixos-enter --root /mnt -- useradd --create-home --user-group \
    --comment "$full_name" --groups "$A1990_USER_GROUPS" "$login"
  printf '%s:%s\n' "$login" "$password" | nixos-enter --root /mnt -- chpasswd

  # Wi-Fi works straight away if it worked here.
  if [ -d /var/lib/apple-firmware/brcm ]; then
    mkdir -p /mnt/var/lib/apple-firmware
    cp -r /var/lib/apple-firmware/brcm /mnt/var/lib/apple-firmware/
  fi
  if [ -d /etc/NetworkManager/system-connections ]; then
    install -d -m 0755 /mnt/etc/NetworkManager
    install -d -m 0700 /mnt/etc/NetworkManager/system-connections
    find /etc/NetworkManager/system-connections -name '*.nmconnection' \
      -exec cp --preserve=mode {} /mnt/etc/NetworkManager/system-connections/ \;
  fi

  step "Finishing"
  umount --recursive /mnt
  cryptsetup close a1990
  step "Done"
}

case "${1-}" in
  list) list ;;
  run)
    [ $# = 4 ] || die "usage: a1990-install run <partition> <login> <full name>"
    run "$2" "$3" "$4"
    ;;
  *) die "usage: a1990-install list | run <partition> <login> <full name>" ;;
esac

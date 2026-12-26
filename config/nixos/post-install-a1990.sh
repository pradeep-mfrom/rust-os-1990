#!/usr/bin/env bash
# Reference post-install bootstrap script for the real MacBook Pro A1990 (NixOS, --mode full).
# Review every step before running on target hardware. Never run blindly on a build host.
set -euo pipefail

echo "1-2) Install the desktop first: see config/nixos/INSTALL.md"
echo ""
echo "3) Build llama.cpp with Vulkan backend for the 4 GB Radeon Pro (Polaris):"
echo "   git clone https://github.com/ggml-org/llama.cpp && cd llama.cpp"
echo "   cmake -B build -DGGML_VULKAN=1 -DCMAKE_BUILD_TYPE=Release"
echo "   cmake --build build --config Release -j 6"
echo ""
echo "4) Verify pinned model manifest BEFORE downloading weights to /models:"
echo "   aid models verify lean models.toml"
echo ""
echo "5) Enable hardened systemd --user services & timers (paths in the units still"
echo "   point at /usr/bin; change them to /run/current-system/sw/bin on NixOS):"
echo "   mkdir -p ~/.config/systemd/user"
echo "   cp config/systemd/*.service config/systemd/*.timer ~/.config/systemd/user/"
echo "   systemctl --user daemon-reload"
echo "   systemctl --user enable --now rustguard.service aid-mail-sync.timer aid-backup.timer"
echo ""
echo "6) Verify zero egress for AI user & Radeon idle sleep:"
echo "   sudo nft list ruleset | grep a1990_aid"
echo "   aid status"

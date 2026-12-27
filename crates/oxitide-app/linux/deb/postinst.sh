#!/bin/sh
# Registers OxiTide's apt repository, so that its updates come with the system's
# (spec 2026-12-27-oxitide-linux-packages-design.md, LP-D3). Release packages
# only: tauri.identity-release.conf.json names this script, a preview has none.
# dpkg sets DPKG_ROOT when it installs into another root; the tests use it too.
set -e

dir="${DPKG_ROOT:-}/etc/apt/sources.list.d"
file="$dir/oxitide.sources"

# A file that is there is never touched: it may say "Enabled: no".
if [ "$1" = configure ] && [ -d "$dir" ] && [ ! -e "$file" ]; then
  cat > "$file.new" <<'EOF'
# OxiTide's updates, from its GitHub releases. Written by the oxi-tide package.
# To stop them, change "Enabled" to no; the package leaves this file alone then.
Enabled: yes
Types: deb
URIs: https://github.com/Zephulbr/OxiTide/releases/
Suites: latest/download/
Architectures: amd64
Signed-By: /usr/share/keyrings/oxitide-archive-keyring.gpg
EOF
  chmod 644 "$file.new"
  mv "$file.new" "$file"
fi

exit 0

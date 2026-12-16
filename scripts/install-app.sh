#!/bin/sh
# Builds Hearth.app (with its hearth-mcp helper inside) and installs it in /Applications.
set -e
cd "$(dirname "$0")/.."

[ "$(uname)" = "Darwin" ] || { echo "Hearth's app build is macOS only for now."; exit 1; }
command -v cargo >/dev/null || { echo "Rust isn't installed: see https://rustup.rs"; exit 1; }
command -v npm >/dev/null || { echo "Node.js isn't installed: see https://nodejs.org"; exit 1; }

[ -d node_modules ] || npm install
npm run tauri build -- --bundles app

app="src-tauri/target/release/bundle/macos/Hearth.app"
[ -x "$app/Contents/MacOS/hearth-mcp" ] || { echo "The build is missing hearth-mcp; not installing."; exit 1; }

# /Applications needs an administrator account; otherwise use your own ~/Applications.
# A copy already in ~/Applications stays there, so updates replace it.
if [ -w /Applications ] && [ ! -d "$HOME/Applications/Hearth.app" ]; then
  dest="/Applications"
else
  dest="$HOME/Applications"
  mkdir -p "$dest"
fi

# Quit a running copy so it can be replaced. Your data in ~/Hearth isn't touched.
osascript -e 'tell application id "com.hearth.app" to quit' >/dev/null 2>&1 || true
sleep 1
rm -rf "$dest/Hearth.app"
ditto "$app" "$dest/Hearth.app"
echo "Installed $dest/Hearth.app"

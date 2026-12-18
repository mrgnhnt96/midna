#!/bin/sh
P=${ULTRAHAND:-$HOME/.claude/plugins/cache/mrgnhnt96/ultrahand/0.19.0}
node make.mjs && node "$P/shared/canvas/build.mjs" --presets "$P/skills/desktop/references/presets.md" --config config.json --screen screen.html --title "Audio in the attach sheet" --out index.html

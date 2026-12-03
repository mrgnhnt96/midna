# Monitor: which projects it watches

Canvas: https://claude.ai/artifact/8P4G3eCSkw6zmULJksq5mj

Concepts A, B and C (a/, b/, c/, concepts.json) came first. The owner liked B's quiet
grant-menu line, asked to add projects there directly, wanted a search field and
"<name> <count>" pills for a long list, and "Root" rather than "Root tabs".
full/ is the combined design: a project picker (search, All/Only toggle, pills) in the
"Monitor other tabs ›" submenu's WATCHES section, and the same picker in a popover from the
live row's "[midna ▾] 4h 52m … Revoke" line. Defaults: a monitor in a project watches that
project; at the root it watches every project.

Rebuild: node <ultrahand>/shared/canvas/build.mjs --presets <ultrahand>/skills/desktop/references/presets.md \
  --config full/config.json --screen full/screen.html --title "Monitor: which projects it watches" --out full/index.html

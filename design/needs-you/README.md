# Needs you: redesign

Canvas: https://claude.ai/artifact/FhNy2vx85wp2qQ1hMaGins

Concepts A, B and C (a/, b/, c/, concepts.json) for redesigning the Needs-you screen,
which the owner found clunky and confusing. brief-common.md has the diagnosis and real content.

Rebuild: node <ultrahand>/shared/canvas/build.mjs --presets <ultrahand>/skills/desktop/references/presets.md \
  --config config.json --concepts concepts.json --title "Needs you: concepts" --out index.html

The owner picked C. full/ is the full design of C (inbox grouped Decide / Answer / Fix / Notes,
the selected row answers in place), published to the same canvas. Two independent reviews
(full/rounds/1, full/rounds/2); every finding fixed. Rebuild with --config full/config.json
--screen full/screen.html --out full/index.html.

import fs from 'node:fs';
const base = fs.readFileSync('base.html', 'utf8');
const C = {
  a: { fold: false, cross: false },
  b: { fold: true, cross: false },
  c: { fold: true, cross: true },
};
for (const [id, o] of Object.entries(C)) {
  fs.mkdirSync(id, { recursive: true });
  const css = fs.readFileSync(`${id}.css`, 'utf8');
  fs.writeFileSync(`${id}/screen.html`, base.replace('/*OPT_CSS*/', () => css).replace('/*OPT_JS*/', () => JSON.stringify(o)));
}

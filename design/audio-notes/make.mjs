// screen.html = the option's base styles + more.css + app.js. Then build index.html with the ultrahand canvas.
import { readFileSync as r, writeFileSync as w } from 'node:fs';
const css = r('options/base.html', 'utf8').match(/<style>([\s\S]*?)\/\*CSS\*\//)[1];
w('screen.html', `<template id="uh-screen">\n<style>${css}${r('more.css', 'utf8')}</style>
<section data-screen="sheet" data-uh="sheet" data-title="The sheet"><div class="app" data-app></div></section>
<section data-screen="tray" data-uh="tray" data-title="Under the terminal"><div class="app" data-tray></div></section>
</template>\n<script>\n${r('app.js', 'utf8')}</script>\n`);

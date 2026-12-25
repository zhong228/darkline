'use strict';
const esbuild = require('esbuild');
const fs = require('fs');
const path = require('path');

const root = __dirname;
const out = path.join(root, '..', 'assets', 'office');
fs.mkdirSync(out, { recursive: true });

function bundle(entry, name) {
  esbuild.buildSync({
    entryPoints: [path.join(root, entry)],
    bundle: true,
    outfile: path.join(out, name),
    format: 'iife',
    platform: 'browser',
    target: ['chrome120'],
    minify: true,
    loader: { '.css': 'css' },
    logLevel: 'info'
  });
}

bundle('doc-src.js', 'doc.bundle.js');
bundle('sheet-src.js', 'sheet.bundle.js');

// Static vendor assets for the spreadsheet editor (offline).
const vendor = path.join(out, 'vendor');
fs.mkdirSync(vendor, { recursive: true });
const dist = path.join(root, 'node_modules', 'x-data-spreadsheet', 'dist');
for (const f of ['xspreadsheet.js', 'xspreadsheet.css', '58eaeb4e52248a5c75936c6f4c33a370.svg']) {
  fs.copyFileSync(path.join(dist, f), path.join(vendor, f));
}
fs.copyFileSync(path.join(dist, 'locale', 'zh-cn.js'), path.join(vendor, 'zh-cn.js'));

console.log('office-web built to', out);

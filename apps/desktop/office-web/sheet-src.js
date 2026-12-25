import * as XLSX from 'xlsx';
const x_spreadsheet = window.x_spreadsheet;

if (x_spreadsheet && x_spreadsheet.locale) x_spreadsheet.locale('zh-cn');

function send(payload) {
  if (window.ipc && window.ipc.postMessage) {
    window.ipc.postMessage(JSON.stringify(payload));
  }
}

const host = document.getElementById('grid');
const sheet = x_spreadsheet(host, {
  mode: 'edit',
  showToolbar: true,
  showGrid: true,
  showBottomBar: true,
  showContextmenu: true,
  view: { height: () => host.clientHeight, width: () => host.clientWidth }
});
window.addEventListener('resize', () => { if (sheet && sheet.resize) sheet.resize(); });

function aoaToData(aoa) {
  const rows = {};
  let colLen = 26;
  (aoa || []).forEach((arr, r) => {
    const cells = {};
    (arr || []).forEach((v, c) => {
      if (v !== '' && v !== null && v !== undefined) cells[c] = { text: String(v) };
    });
    if (Object.keys(cells).length) rows[r] = { cells };
    colLen = Math.max(colLen, (arr || []).length);
  });
  return [{ name: 'Sheet1', rows, colLen }];
}

function dataToAoa(sheets) {
  const sh = (sheets && sheets[0]) || { rows: {} };
  const rows = sh.rows || {};
  let maxRow = 0, maxCol = 0;
  Object.keys(rows).forEach((r) => {
    const ri = Number(r);
    if (ri > maxRow) maxRow = ri;
    const cells = (rows[r] && rows[r].cells) || {};
    Object.keys(cells).forEach((c) => { const ci = Number(c); if (ci > maxCol) maxCol = ci; });
  });
  const aoa = [];
  for (let r = 0; r <= maxRow; r += 1) {
    const arr = [];
    for (let c = 0; c <= maxCol; c += 1) {
      const cell = rows[r] && rows[r].cells && rows[r].cells[c];
      arr.push(cell && cell.text !== undefined ? cell.text : '');
    }
    aoa.push(arr);
  }
  return aoa;
}

window.__officeLoad = (aoa) => {
  sheet.loadData(aoaToData(aoa));
  return true;
};
window.__officeSaveNow = () => {
  const aoa = dataToAoa(sheet.getData());
  const wb = XLSX.utils.book_new();
  XLSX.utils.book_append_sheet(wb, XLSX.utils.aoa_to_sheet(aoa.length ? aoa : [['']]), 'Sheet1');
  const base64 = XLSX.write(wb, { bookType: 'xlsx', type: 'base64' });
  send({ type: 'save', kind: 'sheet', base64 });
};

document.getElementById('save-btn').onclick = () => window.__officeSaveNow();
document.getElementById('open-btn').onclick = () => send({ type: 'open', kind: 'sheet' });
window.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault();
    window.__officeSaveNow();
  }
});

sheet.loadData(aoaToData([]));

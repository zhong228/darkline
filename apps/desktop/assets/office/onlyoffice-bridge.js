// Injected by the Rust host into host.html (which frames ONLYOFFICE's own page).
// Relays ONLYOFFICE's postMessage protocol to window.ipc.postMessage so document
// bytes stay entirely on this machine.
(function () {
  'use strict';
  function toBase64(buffer) {
    const bytes = new Uint8Array(buffer);
    let binary = '';
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
    }
    return btoa(binary);
  }
  function fromBase64(b64) {
    const binary = atob(b64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    return bytes.buffer;
  }
  function send(payload) {
    if (window.ipc && window.ipc.postMessage) {
      window.ipc.postMessage(JSON.stringify(payload));
    }
  }
  function frame() { return document.getElementById('editor-frame'); }
  function kindOf(ext) {
    const e = String(ext || '').toLowerCase();
    if (['xls','xlsx','xlsm','xlt','xltx','xltm','ods','fods','csv'].includes(e)) return 'cell';
    if (['ppt','pptx','pptm','pot','potx','potm','odp','fodp','pps','ppsx'].includes(e)) return 'slide';
    if (['pdf','oxps','xps'].includes(e)) return 'pdf';
    return 'word';
  }
  window.addEventListener('message', function (event) {
    const f = frame();
    if (f && event.source === f.contentWindow && event.data && event.data.type === 'onlyoffice-ready') {
      if (window.__officeTemplate) {
        const t = window.__officeTemplate;
        window.__officeLoad(t.b64, t.title, t.fileType);
      }
      return;
    }
    const d = event.data;
    if (!d || typeof d.type !== 'string' || !d.type.startsWith('onlyoffice-')) return;
    const out = { type: d.type };
    for (const key of Object.keys(d)) {
      if (key === 'buffer') {
        if (d.buffer instanceof ArrayBuffer) out.bufferB64 = toBase64(d.buffer);
      } else if (typeof d[key] === 'string' || typeof d[key] === 'number' || typeof d[key] === 'boolean') {
        out[key] = d[key];
      }
    }
    send(out);
  });

  window.__officeLoad = function (b64, title, fileType) {
    const f = frame();
    if (!f || !f.contentWindow) return false;
    const ext = fileType || (title && title.split('.').pop()) || 'docx';
    const config = {
      document: {
        title: title || ('文档.' + ext),
        fileType: ext,
        key: 'jianji-' + Date.now(),
        localOpenFromBinary: true
      },
      documentType: kindOf(ext),
      height: '100%',
      width: '100%'
    };
    const buf = fromBase64(b64);
    f.contentWindow.postMessage({ type: 'onlyoffice-config', docConfig: config, openBuffer: buf }, '*', [buf]);
    return true;
  };
  window.__officeSave = function (format, requestId) {
    const f = frame();
    if (!f || !f.contentWindow) return false;
    f.contentWindow.postMessage({ type: 'onlyoffice-save', requestId: requestId || ('save-' + Date.now()), format: format || null }, '*');
    return true;
  };
  send({ type: 'bridge-ready' });
})();

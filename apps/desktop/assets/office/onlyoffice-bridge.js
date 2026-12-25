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
  let wasModified = false;
  let saving = false;
  let autoSaveTimer = null;
  function frame() { return document.getElementById('editor-frame'); }
  function titleEl() { return document.getElementById('doc-title'); }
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
      // Fallback periodic local auto-save (the spreadsheet editor does not emit
      // onDocumentStateChange for every cell edit).
      setInterval(function () { if (!saving && window.__officeSave) window.__officeSave(); }, 15000);
      return;
    }
    const d = event.data;
    if (!d || typeof d.type !== 'string' || !d.type.startsWith('onlyoffice-')) return;
    if (d.type === 'onlyoffice-rename' && d.title && titleEl()) titleEl().textContent = d.title;
    if (d.type === 'onlyoffice-saved') { saving = false; }
    if (d.type === 'onlyoffice-state-change') {
      const modified = !!d.modified;
      // Auto-save to the local file shortly after edits (WPS-style), and also
      // mirror Ctrl+S's "saved" state into a real file stream.
      clearTimeout(autoSaveTimer);
      if (modified) {
        autoSaveTimer = setTimeout(function () { if (!saving) window.__officeSave(); }, 1200);
      } else if (wasModified && !saving) {
        window.__officeSave();
      }
      wasModified = modified;
    }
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
      editorConfig: {
        lang: 'zh-CN',
        user: { name: '简极Office', id: 'jianji-local' }
      },
      height: '100%',
      width: '100%'
    };
    if (titleEl()) titleEl().textContent = config.document.title;
    const buf = fromBase64(b64);
    f.contentWindow.postMessage({ type: 'onlyoffice-config', docConfig: config, openBuffer: buf }, '*', [buf]);
    return true;
  };
  window.__officeSave = function (format, requestId) {
    saving = true;
    const f = frame();
    if (!f || !f.contentWindow) return false;
    f.contentWindow.postMessage({ type: 'onlyoffice-save', requestId: requestId || ('save-' + Date.now()), format: format || null }, '*');
    return true;
  };

  function bind(id, fn) {
    const el = document.getElementById(id);
    if (el) el.addEventListener('click', fn);
  }
  bind('btn-open', function () { send({ type: 'onlyoffice-open' }); });
  bind('btn-new-doc', function () { send({ type: 'onlyoffice-new', kind: 'doc' }); });
  bind('btn-new-sheet', function () { send({ type: 'onlyoffice-new', kind: 'sheet' }); });
  bind('btn-save', function () { window.__officeSave(); });
  bind('btn-saveas', function () { send({ type: 'onlyoffice-saveas-request' }); });
  bind('btn-close', function () { send({ type: 'onlyoffice-close' }); });
  send({ type: 'bridge-ready' });
})();

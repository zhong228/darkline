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
  let contentLoaded = false;
  let hostReady = false;
  let autoSaveTimer = null;
  function signalReady() {
    if (hostReady) return;
    hostReady = true;
    send({ type: 'bridge-ready' });
  }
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
        window.__officeLoad(window.__officeTemplate);
      }
      // Fallback periodic local auto-save (the spreadsheet editor does not emit
      // onDocumentStateChange for every cell edit).
      setInterval(function () { if (contentLoaded && wasModified && !saving && window.__officeSave) window.__officeSave(); }, 15000);
      return;
    }
    const d = event.data;
    if (!d || typeof d.type !== 'string' || !d.type.startsWith('onlyoffice-')) return;
    if (d.type === 'onlyoffice-content-loaded') { contentLoaded = true; }
    if (d.type === 'onlyoffice-document-ready') {
      contentLoaded = true;
      signalReady();
    }
    if (d.type === 'onlyoffice-rename' && d.title && titleEl()) titleEl().textContent = d.title;
    if (d.type === 'onlyoffice-saved') { saving = false; }
    if (d.type === 'onlyoffice-state-change') {
      const modified = !!d.modified;
      // Auto-save to the local file shortly after edits (WPS-style), and also
      // mirror Ctrl+S's "saved" state into a real file stream.
      clearTimeout(autoSaveTimer);
      if (modified) {
        autoSaveTimer = setTimeout(function () { if (contentLoaded && !saving) window.__officeSave(); }, 1200);
      } else if (contentLoaded && wasModified && !saving) {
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

  window.__officeLoad = function (tpl) {
    const f = frame();
    if (!f || !f.contentWindow) return false;
    const title = tpl.title || '';
    const ext = tpl.fileType || (title && title.split('.').pop()) || 'docx';
    const config = {
      document: {
        title: title || ('文档.' + ext),
        fileType: ext,
        url: tpl.url,
        key: tpl.key || ('jianji-' + Date.now())
      },
      documentType: kindOf(ext),
      editorConfig: {
        lang: 'zh-CN',
        user: { name: '简极Office', id: 'jianji-local' },
        customization: {
          // The spreadsheet editor greets the user with a bubble over a ribbon
          // button every time a document is opened, and it covers a good part
          // of the toolbar. `featuresTips` is the editors' own switch for those
          // bubbles, so turning it off is a supported setting rather than a
          // patch on their pages.
          features: { featuresTips: false }
        }
      },
      height: '100%',
      width: '100%'
    };
    if (titleEl()) titleEl().textContent = config.document.title;
    f.contentWindow.postMessage({ type: 'onlyoffice-config', docConfig: config }, '*');
    return true;
  };
  window.__officeSave = function (format, requestId) {
    // Never overwrite the user's file before its bytes were actually loaded:
    // an editor that opened blank must not save that blank back over the original.
    if (!contentLoaded) return false;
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
  // Keep the pale placeholder over the WebView2 child until the editor has
  // painted its document, so neither a dark child surface nor a blank editor
  // flashes during tab switches. A timeout guarantees the UI never sticks.
  setTimeout(signalReady, 8000);
})();

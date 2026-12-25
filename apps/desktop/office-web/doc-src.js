import { createApp, h, ref } from 'vue'
import { UmoEditor } from '@umoteam/editor'
import '@umoteam/editor/style'

// Offline Plyr shim: Umo's media nodes try to load Plyr from cdnUrl.
if (!document.getElementById('plyr-style')) {
  const s = document.createElement('style'); s.id = 'plyr-style'; document.head.appendChild(s);
}
if (!document.getElementById('plyr-script')) {
  const s = document.createElement('script'); s.id = 'plyr-script'; document.head.appendChild(s);
}
(function () {
  function PlyrShim(el) {
    this.element = el; this.listeners = {}; this.ready = false;
    const self = this;
    function fireReady() {
      if (self.ready) return;
      self.ready = true;
      (self.listeners.ready || []).slice().forEach((cb) => { try { cb({ detail: { instance: self } }); } catch (_) {} });
    }
    if (el && el.readyState >= 1) setTimeout(fireReady, 0);
    else {
      if (el) { el.addEventListener('loadedmetadata', fireReady, { once: true }); el.addEventListener('canplay', fireReady, { once: true }); el.addEventListener('error', fireReady, { once: true }); }
      setTimeout(fireReady, 400);
    }
  }
  PlyrShim.prototype.on = function (ev, cb) { (this.listeners[ev] = this.listeners[ev] || []).push(cb); return this; };
  PlyrShim.prototype.off = function () { return this; };
  PlyrShim.prototype.destroy = function () { this.listeners = {}; return this; };
  window.Plyr = PlyrShim;
})();

function send(payload) {
  if (window.ipc && window.ipc.postMessage) {
    window.ipc.postMessage(JSON.stringify(payload));
  }
}

const editorRef = ref(null);
let lastHtml = '<p></p>';

const options = {
  locale: 'zh-CN',
  theme: 'light',
  height: '100%',
  cdnUrl: 'jianji-office://local',
  toolbar: { defaultMode: 'ribbon' },
  page: { layouts: ['page', 'web'], defaultOrientation: 'portrait' },
  document: {
    title: '',
    content: '<p></p>',
    autoSave: { enabled: false },
    enableBubbleMenu: true,
    enableBlockMenu: true,
    enableMarkdown: true,
    async onSave(content) {
      const html = (content && content.html) || '';
      if (html === lastHtml) return '已保存';
      lastHtml = html;
      send({ type: 'save', kind: 'doc', html });
      return '已保存';
    }
  },
  onFileDelete() { return true; },
  async onFileUpload(file) {
    if (!file) throw new Error('没有找到要上传的文件');
    const base64 = await new Promise((resolve, reject) => {
      const r = new FileReader();
      r.onload = () => resolve(String(r.result || '').replace(/^data:[^;,]+;base64,/, ''));
      r.onerror = () => reject(new Error('读取文件失败'));
      r.readAsDataURL(file);
    });
    return `data:${file.type || 'application/octet-stream'};base64,${base64}`;
  }
};

const UmoHost = {
  setup() {
    return () => h(UmoEditor, { ref: editorRef, options });
  }
};

window.__officeLoad = (html, title) => {
  const api = editorRef.value;
  if (!api) return false;
  lastHtml = html || '<p></p>';
  if (typeof title === 'string') api.setDocument({ title });
  api.setContent(lastHtml, { emitUpdate: false, focusPosition: false });
  return true;
};
window.__officeSaveNow = () => {
  const api = editorRef.value;
  if (api && api.saveContent) api.saveContent(false);
  else send({ type: 'save', kind: 'doc', html: lastHtml });
};

window.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
    e.preventDefault();
    window.__officeSaveNow();
  }
});

createApp(UmoHost).mount('#umo-app');

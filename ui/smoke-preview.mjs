// 冒烟：MD 预览滚动锚点同步 + 预览全屏 + 内置语言高亮插件化（文本识别模块化第一期）
// A 预览滚动：打开 md → 开预览 → 编辑器滚动 → 预览跟随（锚点映射）→ 反向滚动 → 编辑器跟随
// B 图片占位稳定：本地图片首次加载后，编辑触发重渲染不再打回占位盒（img src 保持 data:）
// C 预览全屏：菜单/store 切换 → 预览独占 class + 退出按钮 → Esc 退出恢复分屏
// D 高亮插件化：cpp/sql/python 样例 token class 区分度（monarch 已迁插件管线，LANG_CHUNKS 已删）
// 用法：node ui/smoke-preview.mjs
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import WebSocket from 'ws';

const ROOT = path.resolve('..');
const SB = path.join(ROOT, 'target', 'smoke-pv2');
const EXE = path.join(SB, 'crabpad.exe');
const PORT = 9400 + Math.floor(Math.random() * 400); // 随机端口防残留实例误驱
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, label, extra = '') => {
  if (cond) { pass++; console.log(`PASS  ${label}`); }
  else { fail++; console.log(`FAIL  ${label}  ${extra}`); }
};
function cleanupAndExit(code) {
  try {
    const c = spawn('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File',
      path.join(ROOT, 'ui', 'cleanup-smoke.ps1'), '-Marker', 'smoke-pv2'], { shell: false })
    c.on('close', () => process.exit(code))
    setTimeout(() => process.exit(code), 8000)
  } catch { process.exit(code) }
}
process.on('uncaughtException', (e) => { console.log('UNCAUGHT:', e.message); cleanupAndExit(3) })

// ---------- 沙箱 ----------
const runPs = (script) => new Promise((res) => {
  const p = spawn('powershell.exe', ['-NoProfile', '-C', script], { shell: false });
  let s = '';
  p.stdout.on('data', (c) => (s += c.toString('utf8')));
  p.on('close', () => res(s));
});
const killSandboxProcs = async () => {
  const esc = SB.replace(/\\/g, '\\\\');
  const out = await runPs(
    `Get-CimInstance Win32_Process -Filter "name='crabpad.exe' or name='msedgewebview2.exe'" ` +
    `| Where-Object { $_.CommandLine -match '${esc}' -or $_.ExecutablePath -match '${esc}' } ` +
    `| Select-Object -ExpandProperty ProcessId`);
  for (const pid of [...new Set(out.split(/\r?\n/).map((x) => Number(x.trim())).filter((x) => x > 0))]) {
    spawn('taskkill.exe', ['/F', '/PID', String(pid)], { stdio: 'ignore' });
  }
};
await killSandboxProcs();
await sleep(1500);
let sbClean = false;
for (let i = 0; i < 12; i++) {
  try { fs.rmSync(SB, { recursive: true, force: true }); sbClean = !fs.existsSync(SB); if (sbClean) break; }
  catch { await killSandboxProcs(); await sleep(1000); }
}
if (!sbClean) { console.log('FAIL  沙箱未清净，中止'); process.exit(4); }
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.mkdirSync(path.join(SB, 'ws'), { recursive: true });
fs.copyFileSync(path.join(ROOT, 'target', 'release', 'crabpad.exe'), EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');
// 目录存活守卫（曾有外部因素致目录运行中消失）
if (!fs.existsSync(path.join(SB, 'Data', 'portable.marker'))) { console.log('FAIL  marker 未建，中止'); process.exit(4); }

// ---------- 样例文件 ----------
const md = [
  '# 标题一', '', '段落一。'.repeat(30), '',
  '## 标题二', '', '![示意图](shot.png)', '',
  '段落二。'.repeat(30), '',
  '### 标题三', '', '段落三。'.repeat(40), '',
  '段落四。'.repeat(40), '',
].join('\n');
const mdPath = path.join(SB, 'ws', 'sample.md');
fs.writeFileSync(mdPath, md);
// 1x1 红 PNG（本地图占位稳定断言用）
const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
fs.writeFileSync(path.join(SB, 'ws', 'shot.png'), png);
const samples = {
  'sample.cpp': 'int main() {\n  // 主注释\n  const char* s = "字符串";\n  return 0;\n}\n',
  'sample.sql': 'SELECT * FROM users; -- 注释\n',
  'sample.py': 'def foo(x):\n    # 注释\n    return x + 1\n',
  'sample.ts': 'const n: number = 1; // 注释\n',
  'sample.yaml': 'key: value\nlist:\n  - a\n',
  'sample.ini': '[sec]\nkey=value\n',
  'sample.bat': 'REM 注释\necho hello\n',
  'sample.ps1': '# 注释\nWrite-Host hi\n',
  'sample.sh': '# 注释\necho hello\n',
  'sample.java': 'public class A { // 注释\n  int x = 1;\n}\n',
  'sample.rs': 'fn main() { // 注释\n    let x = 1;\n}\n',
  'sample.go': 'package main // 注释\nfunc main() {}\n',
  'sample.cs': 'class A { // 注释\n  int x = 1;\n}\n',
  'sample.php': '<?php\n// 注释\n$x = 1;\n',
  'sample.lua': '-- 注释\nlocal x = 1\n',
  'sample.xml': '<root><!-- 注释 --><a/></root>\n',
}
for (const [name, text] of Object.entries(samples)) fs.writeFileSync(path.join(SB, 'ws', name), text);

// ---------- 启动 / CDP ----------
spawn(EXE, [], {
  cwd: SB, shell: false, detached: true, stdio: 'ignore',
  env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` },
}).unref();
let ws = null;
{
  const t0 = Date.now();
  while (Date.now() - t0 < 40000) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === 'page' && t.url.includes('app.local'));
      if (page) { ws = new WebSocket(page.webSocketDebuggerUrl); await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; }); break; }
    } catch {}
    await sleep(500);
  }
  if (ws === null) { console.log('FAIL  CDP 40s 未就绪'); process.exit(3); }
}
if (!fs.existsSync(SB)) { console.log('FAIL  沙箱目录运行中消失'); process.exit(4); }
let seqId = 0;
const pending = new Map();
ws.addEventListener('message', (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
});
const send = (method, params = {}) => new Promise((res) => {
  const id = ++seqId; pending.set(id, res); ws.send(JSON.stringify({ id, method, params }));
});
const evaljs = async (expr) => {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.result?.exceptionDetails) throw new Error('eval fail: ' + JSON.stringify(r.result.exceptionDetails));
  return r.result?.result?.value;
};
const waitFor = async (expr, timeout = 10000) => {
  const t0 = Date.now();
  while (Date.now() - t0 < timeout) { if (await evaljs(expr)) return true; await sleep(150); }
  return false;
};
async function realClick(sel, selText = null) {
  const box = await evaljs(`(() => {
    const els = [...document.querySelectorAll('${sel}')]
    const want = ${JSON.stringify(selText)}
    const el = want !== null ? els.find(e => e.textContent.trim() === want) : els[0]
    if (!el) return null
    el.scrollIntoView({ block: 'nearest' })
    const r = el.getBoundingClientRect()
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 }
  })()`);
  if (!box) throw new Error(`not found: ${sel} ${selText ?? ''}`);
  await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y });
  await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', clickCount: 1 });
  await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x, y: box.y, button: 'left', clickCount: 1 });
  await sleep(150);
}
const store = `document.querySelector('#app').__vue_app__.config.globalProperties.$pinia._s`

// ---------- 等待 Vue 应用挂载（启动慢于 CDP 就绪时 store 调用会空引用） ----------
if (!(await waitFor(`document.querySelector('#app') !== null && document.querySelector('#app').__vue_app__ != null`, 30000))) throw new Error('vue app not mounted')

// ---------- A：预览滚动 ----------
await evaljs(`window.chrome.webview.postMessage({ t: 'fileOpen', path: ${JSON.stringify(mdPath.replace(/\\/g, '/'))} })`);
await waitFor(`(() => { const st=${store}.get('documents'); return st.tabs.length > 0 && st.tabs[0].path.endsWith('sample.md') })()`, 10000);
await evaljs(`${store}.get('ui').togglePreview()`);
if (!(await waitFor(`document.querySelector('.preview-body') !== null && document.querySelector('.preview-body').children.length >= 3`, 8000))) throw new Error('preview missing');
ok('A1 预览渲染（块级内容 ≥3）', true);
// 编辑器滚到 40%：预览应跟随（锚点映射，等 RAF+锁窗）
await evaljs(`(() => { const ed=${store}.get('documents').editor; ed.setScrollTop(ed.getScrollHeight()*0.4) })()`);
await sleep(500);
const p1 = await evaljs(`document.querySelector('.preview-body').scrollTop`);
ok(p1 > 0, 'A2 编辑器滚动 40% → 预览跟随', `scrollTop=${p1}`);
// 滚到 90%：跟随幅度增大
await evaljs(`(() => { const ed=${store}.get('documents').editor; ed.setScrollTop(ed.getScrollHeight()*0.9) })()`);
await sleep(500);
const p2 = await evaljs(`document.querySelector('.preview-body').scrollTop`);
ok(p2 > p1, 'A3 编辑器滚到 90% → 预览继续跟随', `${p1} → ${p2}`);
// 反向：滚预览到底 → 编辑器跟随
await evaljs(`(() => { const el=document.querySelector('.preview-body'); el.scrollTop = el.scrollHeight })()`);
await sleep(500);
const eTop = await evaljs(`(() => { const ed=${store}.get('documents').editor; return ed.getScrollTop() })()`);
const eMax = await evaljs(`(() => { const ed=${store}.get('documents').editor; return ed.getScrollHeight()-ed.getLayoutInfo().height })()`);
ok(eTop > eMax * 0.5, 'A4 预览滚到底 → 编辑器跟随（反向锚点反推）', `top=${Math.round(eTop)}/${Math.round(eMax)}`);

// ---------- B：图片占位稳定 ----------
await evaljs(`(() => { const st=${store}.get('ui'); st.previewVisible=false; st.previewVisible=true })()`);
if (!(await waitFor(`document.querySelectorAll('.preview-body img').length >= 1`, 8000))) throw new Error('img missing');
ok('B1 本地图片加载为真 img', true);
await evaljs(`(() => { const st=${store}.get('ui'); st.previewVisible=false; st.previewVisible=true })()`);
await sleep(600);
const imgState = await evaljs(`(() => ({
  img: document.querySelectorAll('.preview-body img[src^="data:"]').length,
  pending: document.querySelectorAll('.preview-body .img-pending').length,
}))()`);
ok(imgState.img >= 1 && imgState.pending === 0, 'B2 重开预览（重渲染）后图片直接复用 data URL，不打回占位盒', JSON.stringify(imgState));

// ---------- C：预览全屏 ----------
await evaljs(`${store}.get('ui').togglePreviewFullscreen()`);
await sleep(300);
ok(await evaljs(`document.querySelector('.editor-split.preview-fullscreen') !== null`), 'C1 全屏 class 生效（预览独占）');
ok(await evaljs(`document.querySelector('.preview-exit-fullscreen') !== null`), 'C2 悬浮退出按钮在场');
ok(await evaljs(`(() => { const ed=${store}.get('documents').editor; const r=ed.getContainerDomNode().getBoundingClientRect(); return r.width === 0 || r.height === 0 })()`), 'C3 编辑器视口隐藏（display:none）');
await evaljs(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
await sleep(300);
ok(await evaljs(`document.querySelector('.editor-split.preview-fullscreen') === null`), 'C4 Esc 退出全屏恢复分屏');
ok(await evaljs(`document.querySelector('.preview-exit-fullscreen') === null`), 'C5 退出按钮消失');

// ---------- D：高亮插件化（16 语言迁插件管线，LANG_CHUNKS 已删） ----------
{
  const diag = await evaljs(`(() => Promise.all([
    fetch('https://app.local/plugins/crabpad-lang-sql/lang/sql.monarch.json').then(r => 'fetch=' + r.status).catch(e => 'fetch ERR'),
    new Promise(res => {
      const w = window.monaco
      res(w && w.languages && w.languages.getLanguages ? 'langsAPI ok' : 'langsAPI missing')
    }),
  ]).then(a => JSON.stringify(a)))()`);
  console.log('D diag:', diag);
}


async function openAndCheckHighlight(file, minDistinct) {
  await evaljs(`(() => {
    window.__fetchLog = []
    const orig = window.fetch
    window.fetch = (u, ...a) => { window.__fetchLog.push(String(u)); return orig(u, ...a) }
  })()`)

  await evaljs(`window.chrome.webview.postMessage({ t: 'fileOpen', path: ${JSON.stringify((path.join(SB, 'ws', file)).replace(/\\/g, '/'))} })`);
  if (!(await waitFor(`(() => { const st=${store}.get('documents'); return st.tabs.some(t2 => t2.path.endsWith('${file}')) })()`, 10000))) throw new Error('open fail ' + file);
  await evaljs(`(() => { const st=${store}.get('documents'); st.activeIndex = st.tabs.findIndex(t2 => t2.path.endsWith('${file}')) })()`);
  await sleep(700); // tokenizer 首次装配（插件 monarch fetch）
  const stat = await evaljs(`(() => {
    const st = document.querySelector('#app').__vue_app__.config.globalProperties.$pinia._s.get('documents')
    const tab = st.tabs.find(t2 => t2.path.endsWith('${file}'))
    const spans = [...document.querySelectorAll('.editor-host:first-of-type .view-lines .view-line span')]
    const cls = new Set(spans.map(s => [...s.classList].find(c => c.startsWith('mtk'))).filter(Boolean))
    return { langId: tab ? tab.model.getLanguageId() : null, spans: spans.length, distinct: cls.size }
  })()`);
  if (stat.distinct < 2) {
    const fl = await evaljs(`JSON.stringify((window.__fetchLog ?? []).filter(u => u.includes('monarch')))`)
    console.log(`D-FETCH ${file}: ${fl}`)
  }
  ok(stat.spans > 4 && stat.distinct >= minDistinct, `D ${file} 高亮（lang=${stat.langId} span=${stat.spans} 区分=${stat.distinct}）`, JSON.stringify(stat));
  if (stat.distinct < 2) {
    const html = await evaljs(`document.querySelector('.view-lines .view-line')?.innerHTML?.slice(0, 220)`)
    console.log(`D-DEBUG ${file} lineHTML: ${html}`)
    console.log('D-DEBUG console:', JSON.stringify(consoleLogs.slice(-8)))
  }
  await evaljs(`(() => { const st=${store}.get('documents'); const i = st.tabs.findIndex(t2 => t2.path.endsWith('${file}')); st.closeTab(i) })()`);
  await sleep(200);
}
for (const [file, need] of [['sample.cpp', 3], ['sample.sql', 3], ['sample.py', 3], ['sample.ts', 3], ['sample.yaml', 2], ['sample.ini', 2], ['sample.bat', 2], ['sample.ps1', 2], ['sample.sh', 2], ['sample.java', 3], ['sample.rs', 3], ['sample.go', 3], ['sample.cs', 3], ['sample.php', 3], ['sample.lua', 2], ['sample.xml', 2]]) {
  await openAndCheckHighlight(file, need);
}

console.log(`\n==== ${pass} PASS / ${fail} FAIL ====`);
if (consoleLogs.length > 0) { console.log('---- console ----'); for (const l of consoleLogs.slice(0, 18)) console.log(l) }
process.exit(fail > 0 ? 1 : 0);

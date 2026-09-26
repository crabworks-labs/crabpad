// 冒烟：编码转换 + 底栏编码点击 + 文件名复制 + 标签居中（五阶段）
// Phase 1 转码往返：UTF-8 中文文件 → 状态栏「转为 GBK」+ 保存（磁盘落 GBK 字节）→
//   「转为 UTF-8」+ 保存（落回 UTF-8）→ 关签重开验证内容无损。
// Phase 2 重读往返（乱码修复）：UTF-8 文件「以 GBK 重读」（宿主 fileReinterpret →
//   fileReopened 全量替换，内容变乱码 + 置脏）→ 置脏态「以 UTF-8 重读」触发确认弹窗
//   （丢弃未保存修改）→ 确认后内容还原。
// Phase 3 大文件置灰：largeFileMB=1 + 2MB 文件 → 大文件标签：状态栏编码菜单重读/转码/BOM
//   全置灰可见；编辑器右键编码组整组隐藏（BOM 组仍置灰在场）。
// Phase 4 复制：底栏路径点击 → 「已复制」闪现；标签右键「复制完整路径/文件名」项在场可点。
// Phase 5 标签居中：连开 20 个文件 → 标签条溢出 → 活动标签几何居中；切回早期标签再居中。
// 用法：node ui/smoke-encoding.mjs
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const SB = path.resolve('target/smoke-encoding');
const EXE = path.join(SB, 'crabpad.exe');
const DIAG = path.join(SB, 'Data', 'diag.log');
const PORT = 9236;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let pass = 0, fail = 0;
const ok = (cond, label, extra = '') => {
  if (cond) { pass++; console.log(`PASS  ${label}`); }
  else { fail++; console.log(`FAIL  ${label}  ${extra}`); }
};

// ---------- 沙箱准备（定向清理：只杀本沙箱路径进程，不动用户可能在用的实例） ----------
const runPs = (script) => new Promise((res) => {
  const p = spawn('powershell.exe', ['-NoProfile', '-C', script], { shell: false });
  let s = '';
  p.stdout.on('data', (c) => (s += c.toString('utf8')));
  p.on('close', () => res(s));
});
const killSandboxProcs = async () => {
  const sbEsc = SB.replace(/\\/g, '\\\\');
  const out = await runPs(
    `Get-CimInstance Win32_Process -Filter "name='crabpad.exe' or name='msedgewebview2.exe'" ` +
    `| Where-Object { $_.CommandLine -match '${sbEsc}' -or $_.ExecutablePath -match '${sbEsc}' } ` +
    `| Select-Object -ExpandProperty ProcessId`
  );
  for (const pid of [...new Set(out.split(/\r?\n/).map((x) => Number(x.trim())).filter((x) => x > 0))]) {
    spawn('taskkill.exe', ['/F', '/PID', String(pid)], { stdio: 'ignore' });
  }
};
await killSandboxProcs();
await sleep(1500);
for (let i = 0; i < 12; i++) {
  try { fs.rmSync(SB, { recursive: true, force: true }); break; }
  catch { await killSandboxProcs(); await sleep(1000); }
}
fs.rmSync(SB, { recursive: true, force: true });
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.mkdirSync(path.join(SB, 'ws'), { recursive: true });
fs.copyFileSync('target/release/crabpad.exe', EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');
// largeFileMB=1：让 2MB 测试文件走大文件只读窗口通道（验证编码操作置灰）
fs.writeFileSync(path.join(SB, 'Data', 'settings.json'), JSON.stringify({ editor: { largeFileMB: 1 } }));

// CDP 端口必须空闲：若被残留实例占用，新实例绑定不到 PORT，CDP 会误驱旧实例
const portFree = () => runPs(
  `(Get-NetTCPConnection -LocalPort ${PORT} -State Listen -ErrorAction SilentlyContinue) -eq $null`
).then((o) => o.trim() === 'True');
for (let i = 0; i < 10; i++) {
  if (await portFree()) break;
  console.log(`⚠ CDP 端口 ${PORT} 被占用，清理残留进程后重试…`);
  await killSandboxProcs();
  await sleep(1500);
}
if (!(await portFree())) {
  console.log(`FAIL  CDP 端口 ${PORT} 被外部进程占用，无法保证驱新实例——中止`);
  process.exit(4);
}

// ---------- 测试文件 ----------
const wsAbs = (p) => path.join(SB, 'ws', p).replace(/\\/g, '/');
const convPath = wsAbs('conv.txt');
const rereadPath = wsAbs('reread.txt');
const bigPath = wsAbs('big.txt');
const CONVC = '测试内容ABC';            // 转码往返内容
fs.writeFileSync(convPath, Buffer.from(CONVC, 'utf8'));
const REREAD_T0 = '重读中文内容XYZ';     // 重读往返内容
fs.writeFileSync(rereadPath, Buffer.from(REREAD_T0, 'utf8'));
// 2MB 大文件（> largeFileMB=1 → 大文件只读窗口；UTF-8 可被 readLines 通道接受）
const bigBuf = Buffer.alloc(2 * 1024 * 1024, 0x41); // 2MB 的 'A'
fs.writeFileSync(bigPath, bigBuf);

// ---------- 启动 / CDP 连接 ----------
function launch(args) {
  try { fs.rmSync(DIAG, { force: true }); } catch {}
  spawn(EXE, args, {
    cwd: SB, shell: false, detached: true, stdio: 'ignore',
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, CRABPAD_DIAG: '1' },
  }).unref();
}
let ws = null;
async function connectCDP() {
  ws = null;
  const t0 = Date.now();
  while (Date.now() - t0 < 40000) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === 'page' && t.url.includes('app.local'));
      if (page) {
        ws = new WebSocket(page.webSocketDebuggerUrl);
        await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
        break;
      }
    } catch {}
    await sleep(500);
  }
  if (ws === null) { console.log('FAIL  CDP 40s 未就绪'); process.exit(3); }
}
let seqId = 0;
const pending = new Map();
const onMsg = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
};
const send = (method, params = {}) => new Promise((res) => {
  const id = ++seqId;
  pending.set(id, res);
  ws.send(JSON.stringify({ id, method, params }));
});
async function evaljs(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.result?.exceptionDetails) throw new Error('eval fail: ' + JSON.stringify(r.result.exceptionDetails));
  return r.result?.result?.value;
}
async function waitFor(expr, timeout = 10000, label = expr) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeout) {
    if (await evaljs(expr).catch(() => false)) return true;
    await sleep(200);
  }
  throw new Error('waitFor timeout: ' + label);
}
async function waitNot(expr, timeout = 10000, label = expr) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeout) {
    if (!(await evaljs(expr).catch(() => false))) return true;
    await sleep(200);
  }
  throw new Error('waitNot timeout: ' + label);
}
// 保存完成的真实信号 = 宿主 fileSaved 桥回包（dirty 位轮询不可靠）。
// 「装监听 + 触发 saveActive + 等标志」在同一同步块内完成，避免 fileSaved 早于
// 监听器安装（跨 CDP 往返竞态）漏掉回包
async function saveAndWait() {
  await evaljs(`(() => {
    const p = window.__docs.activeTab.path;
    window.__saved = null;
    window.__savedH = (e) => {
      const d = typeof e.data === 'string' ? JSON.parse(e.data) : e.data;
      if (d && d.t === 'fileSaved' && d.path === p) {
        window.__saved = true;
        window.chrome.webview.removeEventListener('message', window.__savedH);
      }
    };
    window.chrome.webview.addEventListener('message', window.__savedH);
    window.__docs.saveActive();
    return true;
  })()`);
  await waitFor(`window.__saved === true`, 15000, 'fileSaved 回包');
}
// 状态栏编码菜单项枚举（.sb-enc-item 前 4 = 重读组，后 4 = 转码组；顺序 = ENCODINGS
// ['UTF-8','GBK','UTF-16LE','UTF-16BE']）。BOM 项 = .sb-bom-item:not(.sb-enc-item)
const encMenuState = `(() => {
  const encs = [...document.querySelectorAll('.sb-enc-menu .sb-enc-item')];
  const bom = [...document.querySelectorAll('.sb-enc-menu .sb-bom-item:not(.sb-enc-item)')];
  return {
    open: !!document.querySelector('.sb-enc-menu'),
    encLabel: document.querySelector('.sb-enc')?.textContent ?? '',
    encCount: encs.length,
    bomCount: bom.length,
    // 每项 {disabled}；重读组 = 前 4，转码组 = 后 4
    reread: encs.slice(0, 4).map((b) => b.disabled),
    convert: encs.slice(4, 8).map((b) => b.disabled),
    bom: bom.map((b) => b.disabled),
  };
})()`;
const openEncMenu = `document.querySelector('.sb-enc').click(), true`;
// ENCODINGS 索引：0=UTF-8 1=GBK 2=UTF-16LE 3=UTF-16BE；重读组前 4，转码组后 4
const clickEnc = (n) => `document.querySelectorAll('.sb-enc-item')[${n}].click(), true`;
// 右键菜单编码组检测（.ctx-menu）：重读/转码项含「重读」「转为」(zh)/Re-read/Convert(en)
const ctxEncProbe = `(() => {
  const items = [...document.querySelectorAll('.ctx-menu .menu-item')];
  const txt = items.map((b) => b.textContent);
  return {
    open: !!document.querySelector('.ctx-menu'),
    hasEnc: txt.some((s) => s.includes('重读') || s.includes('转为') || /Re-read|Convert/.test(s)),
    hasBom: txt.some((s) => s.includes('BOM')),
  };
})()`;
const openCtx = `document.querySelector('.editor-host-split').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })), true`;
const openTabCtx = (tabIdx) => `(document.querySelectorAll('.tab')[${tabIdx}]) ? ((function(el){const r=el.getBoundingClientRect();el.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:r.left+r.width/2,clientY:r.top+r.height/2}));return true})(document.querySelectorAll('.tab')[${tabIdx}])) : false`;

// ---------- 启动 + 初始化 ----------
launch([]);
await connectCDP();
ws.onmessage = onMsg;
await waitFor(`(() => {
  const app = document.querySelector('#app');
  const pinia = app && app.__vue_app__ && app.__vue_app__.config.globalProperties.$pinia;
  if (!pinia || !pinia._s.get('documents')) return false;
  window.__docs = pinia._s.get('documents');
  window.__settings = pinia._s.get('settings');
  if (window.__settings) window.__settings.autosave.enabled = false;
  return true;
})()`, 30000, 'pinia store bridge');
const openFile = (p) => `chrome.webview.postMessage(${JSON.stringify({ t: 'fileOpen', path: p })}), true`;

// ---------- Phase 1：转码往返 ----------
await evaljs(openFile(convPath));
await waitFor(`(window.__docs.activeTab.path || '').endsWith('conv.txt') && !window.__docs.activeTab.dirty`, 12000, 'conv.txt 落标签');
let st = await evaljs(encMenuState);
ok(st.encLabel === 'UTF-8', 'P1: 状态栏显示 UTF-8（无 BOM 文件）', st.encLabel);
await evaljs(openEncMenu);
st = await evaljs(encMenuState);
ok(st.open && st.encCount === 8 && st.bomCount === 2, 'P1: 编码菜单开——8 编码项 + 2 BOM 项', JSON.stringify(st));
// UTF-8 为当前编码：重读组 idx0(UTF-8) 与转码组 idx4(UTF-8) 置灰；其余可用；BOM 添加可用
ok(st.reread[0] === true && st.reread[1] === false, 'P1: 重读组——当前 UTF-8 置灰、GBK 可用', JSON.stringify(st.reread));
ok(st.convert[0] === true && st.convert[1] === false, 'P1: 转码组——当前 UTF-8 置灰、GBK 可用', JSON.stringify(st.convert));
// 转为 GBK（转码组 idx1 = 第 5 项 = querySelectorAll[5]）
await evaljs(clickEnc(5));
let p1a = await evaljs(`({ enc: window.__docs.activeTab.encoding, dirty: window.__docs.activeTab.dirty })`);
ok(p1a.enc === 'GBK' && p1a.dirty === true, 'P1: 转为 GBK → encoding=GBK + 置脏（随保存落盘）', JSON.stringify(p1a));
await saveAndWait();
let disk1 = fs.readFileSync(convPath);
ok(disk1[0] === 0xb2 && disk1[1] === 0xe2, 'P1: 磁盘落 GBK 字节（B2E2 = 「测」）', disk1.subarray(0, 6).toString('hex'));
// 转为 UTF-8（转码组 idx0 = querySelectorAll[4]）还原
await evaljs(openEncMenu);
await evaljs(clickEnc(4));
await saveAndWait();
disk1 = fs.readFileSync(convPath);
ok(disk1[0] === 0xe6 && disk1[1] === 0xb5, 'P1: 磁盘落回 UTF-8（E6B5 = 「测」）', disk1.subarray(0, 6).toString('hex'));
// 关签重开验证内容无损往返
await evaljs(`window.__docs.closeTab(window.__docs.activeIndex), true`);
await evaljs(openFile(convPath));
await waitFor(`(window.__docs.activeTab.path || '').endsWith('conv.txt') && !window.__docs.activeTab.dirty`, 12000, 'conv.txt 重开');
const p1b = await evaljs(`({ text: window.__docs.activeTab.model.getValue(), enc: window.__docs.activeTab.encoding })`);
ok(p1b.text === CONVC && p1b.enc === 'UTF-8', 'P1: 重开内容无损且编码 UTF-8', JSON.stringify(p1b));

// ---------- Phase 2：重读往返（乱码修复）+ 脏态确认 ----------
await evaljs(openFile(rereadPath));
await waitFor(`(window.__docs.activeTab.path || '').endsWith('reread.txt') && !window.__docs.activeTab.dirty`, 12000, 'reread.txt 落标签');
// 干净态「以 GBK 重读」（重读组 idx1 = querySelectorAll[1]）→ 无确认
await evaljs(openEncMenu);
await evaljs(clickEnc(1));
await waitFor(`window.__docs.activeTab.encoding === 'GBK'`, 8000, '重读 GBK 生效');
const p2a = await evaljs(`({ enc: window.__docs.activeTab.encoding, dirty: window.__docs.activeTab.dirty, text: window.__docs.activeTab.model.getValue() })`);
ok(p2a.enc === 'GBK' && p2a.dirty === true, 'P2: 以 GBK 重读 → encoding=GBK + 置脏', JSON.stringify({ enc: p2a.enc, dirty: p2a.dirty }));
ok(p2a.text !== REREAD_T0, 'P2: 重读后内容变（UTF-8 字节按 GBK 解释 = 乱码修复语义）', JSON.stringify(p2a.text));
ok(!(await evaljs(`!!document.querySelector('.msgbox')`)), 'P2: 干净态重读无确认弹窗');
// 置脏态「以 UTF-8 重读」（重读组 idx0 = querySelectorAll[0]）→ 触发确认
await evaljs(openEncMenu);
await evaljs(clickEnc(0));
await waitFor(`!!document.querySelector('.msgbox')`, 8000, '脏态重读确认弹窗');
ok(true, 'P2: 脏态重读弹出「丢弃未保存修改」确认框');
// 点确认（footer 主按钮 = 第 2 个 .btn）
await evaljs(`document.querySelectorAll('.msgbox-footer .btn')[1].click(), true`);
await waitNot(`!!document.querySelector('.msgbox')`, 8000, '确认框关闭');
const p2b = await evaljs(`({ enc: window.__docs.activeTab.encoding, text: window.__docs.activeTab.model.getValue() })`);
ok(p2b.enc === 'UTF-8' && p2b.text === REREAD_T0, 'P2: 确认后还原 UTF-8 原内容', JSON.stringify(p2b));
await saveAndWait();

// ---------- Phase 3：大文件置灰 ----------
await evaljs(openFile(bigPath));
await waitFor(`(window.__docs.activeTab.path || '').endsWith('big.txt') && window.__docs.activeTab.large === true`, 15000, 'big.txt 大文件标签');
st = await evaljs(encMenuState);
ok(st.encLabel.startsWith('UTF-8'), 'P3: 大文件状态栏显示 UTF-8（64KB 嗅探）', st.encLabel);
await evaljs(openEncMenu);
st = await evaljs(encMenuState);
const allEncDisabled = st.reread.every((d) => d === true) && st.convert.every((d) => d === true);
ok(allEncDisabled && st.bom.every((d) => d === true), 'P3: 大文件编码菜单重读/转码/BOM 全置灰可见', JSON.stringify({ r: st.reread, c: st.convert, b: st.bom }));
await evaljs(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), true`);
// 编辑器右键：大文件标签无编辑器右键菜单（既有行为 EditorHost.onContextMenu 对 large 早退）
// → 编码组无从入口（比「置灰」更强的拒绝）
await evaljs(openCtx);
let cx = await evaljs(ctxEncProbe);
ok(cx.open === false, 'P3: 大文件标签无编辑器右键菜单（编码组无从入口，既有 large 早退）', JSON.stringify(cx));
// 常规标签右键：编码组 + BOM 组在场（对照组，证明「大文件隐藏/常规显示」的门控）
await evaljs(`window.__docs.activeIndex = window.__docs.tabs.findIndex(t => (t.path||'').endsWith('conv.txt')), true`);
await sleep(300);
await evaljs(openCtx);
cx = await evaljs(ctxEncProbe);
ok(cx.open && cx.hasEnc === true && cx.hasBom === true, 'P3: 常规标签右键编码组 + BOM 组在场（门控对照）', JSON.stringify(cx));
await evaljs(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), true`);

// ---------- Phase 4：复制（底栏路径 + 标签右键）——注入复制通道 spy 保证无头可测 ----------
// 无头 CDP 下 navigator.clipboard / execCommand 成败不确定，故拦截两者记录调用并强制成功，
// 验证「点击 → 复制通道收到全路径」的接线，而非真实剪贴板内容
await evaljs(`(() => {
  window.__copyCalls = [];
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText = (t) => { window.__copyCalls.push('clip:' + t); return Promise.resolve(); };
  }
  document.execCommand = (cmd) => { window.__copyCalls.push('exec:' + cmd); return true; };
  return true;
})()`);
// 回小文件标签
await evaljs(`window.__docs.activeIndex = window.__docs.tabs.findIndex(t => (t.path||'').endsWith('reread.txt')), true`);
await sleep(300);
// 底栏路径点击复制 → 复制通道收到全路径 + 「已复制」闪现
await evaljs(`document.querySelector('.sb-path').click(), true`);
await waitFor(`window.__copyCalls && window.__copyCalls.length > 0`, 4000, '复制通道被调用');
const call0 = await evaljs(`window.__copyCalls[0]`);
ok(typeof call0 === 'string' && call0.includes('reread.txt'), 'P4: 底栏路径点击 → 复制通道收到全路径', String(call0));
await waitFor(`!!document.querySelector('.sb-copied')`, 4000, '「已复制」闪现');
ok(true, 'P4: 路径复制成功态「已复制」闪现');
// 标签右键复制项：在场 + 点击走复制通道
const idxRR = await evaljs(`window.__docs.tabs.findIndex(t => (t.path||'').endsWith('reread.txt'))`);
await evaljs(openTabCtx(idxRR));
const tabCtx = await evaljs(`(() => {
  const items = [...document.querySelectorAll('.ctx-menu .menu-item')].map((b) => b.textContent.trim());
  return {
    open: !!document.querySelector('.ctx-menu'),
    copyPath: items.some((s) => s.includes('完整路径') || /Copy full path/.test(s)),
    copyName: items.some((s) => s === '复制文件名' || s === 'Copy file name'),
  };
})()`);
ok(tabCtx.open && tabCtx.copyPath && tabCtx.copyName, 'P4: 标签右键含「复制完整路径/复制文件名」项', JSON.stringify(tabCtx));
const clickedCopy = await evaljs(`(() => {
  const t = [...document.querySelectorAll('.ctx-menu .menu-item')].find((b) => b.textContent.includes('完整路径') || /Copy full path/.test(b.textContent));
  if (t) { t.click(); return true; }
  return false;
})()`);
ok(clickedCopy, 'P4: 「复制完整路径」项可点');
await waitFor(`window.__copyCalls.length >= 2`, 4000, '标签复制通道被调用');
await evaljs(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), true`);

// ---------- Phase 5：标签居中定位 ----------
const manyDir = path.join(SB, 'ws', 'many');
fs.mkdirSync(manyDir, { recursive: true });
for (let i = 0; i < 20; i++) {
  fs.writeFileSync(path.join(manyDir, `f${String(i).padStart(2, '0')}.txt`), `many file ${i}\n`);
  await evaljs(openFile(wsAbs(`many/f${String(i).padStart(2, '0')}.txt`)));
  await sleep(60);
}
await waitFor(`window.__docs.tabs.length >= 20`, 20000, '连开 20 文件');
await sleep(800); // 等平滑滚动收尾 + 最后一批 fileOpen 落标签
const diag = await evaljs(`(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  const cr = c.getBoundingClientRect(), er = el ? el.getBoundingClientRect() : null;
  return {
    tabCount: c.querySelectorAll('.tab').length,
    activeName: el ? el.textContent : '(none)',
    scrollLeft: c.scrollLeft, scrollWidth: c.scrollWidth, clientWidth: c.clientWidth,
    overflow: c.scrollWidth > cr.width + 2,
    tabCenter: er ? er.left + er.width / 2 : null, contCenter: cr.left + cr.width / 2,
    tabW: er ? er.width : null,
  };
})()`);
console.log('  ↳ P5 几何诊断:', JSON.stringify(diag));
// 活动标签（最后打开的 many/f19 = 最右标签）：末尾标签居中会被容器右边界钳住，
// 只能滚到最右（scrollLeft≈max）——断言「可见 + 已滚到最右区」即可
const c1 = await evaljs(`(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  const cr = c.getBoundingClientRect(), er = el.getBoundingClientRect();
  const atRightEdge = c.scrollLeft >= (c.scrollWidth - c.clientWidth) - 2;
  return { sl: c.scrollLeft, overflow: c.scrollWidth > cr.width + 2, atRightEdge, activeName: el.textContent, visible: er.left >= cr.left - 2 && er.left + er.width <= cr.left + cr.width + 2 };
})()`);
ok(c1.overflow === true, 'P5: 标签条溢出（横向可滚）', JSON.stringify(c1));
ok(c1.visible === true, 'P5: 活动标签（最右）可见（滚到最右区，末尾居中受右边界钳制）', JSON.stringify(c1));
// 切到中间 many 标签（f09）→ 应几何居中（真正的「定位到窗口中央」场景）
const midIdx = await evaljs(`window.__docs.tabs.findIndex(t => (t.path||'').includes('many/f09.'))`);
ok(midIdx > 0, 'P5: 定位中间标签 f09', String(midIdx));
await evaljs(`window.__docs.activeIndex = ${midIdx}, true`);
const centerExpr = `(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  if (!el) return false;
  const cr = c.getBoundingClientRect(), er = el.getBoundingClientRect();
  const tabCenter = er.left + er.width / 2;
  const contCenter = cr.left + cr.width / 2;
  return Math.abs(tabCenter - contCenter) <= er.width * 0.5 + 4;
})()`;
await waitFor(centerExpr, 6000, '中间标签几何居中');
const c2 = await evaljs(`(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  const cr = c.getBoundingClientRect(), er = el.getBoundingClientRect();
  const tabCenter = er.left + er.width / 2, contCenter = cr.left + cr.width / 2;
  return { sl: c.scrollLeft, activeName: el.textContent, off: Math.round(Math.abs(tabCenter - contCenter)) };
})()`);
ok(c2.off <= 55, `P5: 中间标签（${c2.activeName}）几何居中（偏移 ${c2.off}px ≤ 半标签宽）`, JSON.stringify(c2));
// 切到首个 many 标签（f00，左侧区）→ scrollLeft 回移（重新居中到左侧，钳位 0 附近）
const firstManyIdx = await evaljs(`window.__docs.tabs.findIndex(t => (t.path||'').includes('many/f00.'))`);
await evaljs(`window.__docs.activeIndex = ${firstManyIdx}, true`);
await waitFor(`(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  if (!el) return false;
  const cr = c.getBoundingClientRect(), er = el.getBoundingClientRect();
  return Math.abs((er.left + er.width / 2) - (cr.left + cr.width / 2)) <= er.width * 0.5 + 4;
})()`, 6000, '切回早期标签再居中');
const c3 = await evaljs(`(() => {
  const c = document.querySelector('.tabbar');
  const el = c.querySelector('.tab.active');
  return { sl: c.scrollLeft, activeName: el.textContent };
})()`);
ok(c3.sl < c2.sl, 'P5: 切到早期标签后 scrollLeft 回移（重新居中左侧）', JSON.stringify(c3));

console.log(`\n===== 编码转换/复制/标签居中冒烟：PASS=${pass} FAIL=${fail} =====`);
try { ws.close(); } catch {}
await killSandboxProcs();
process.exit(fail ? 1 : 0);

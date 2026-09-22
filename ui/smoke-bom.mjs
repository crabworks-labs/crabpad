// 冒烟：BOM 可见可控（状态栏编码项菜单 + 编辑器右键菜单）五阶段
// Phase 1 移除：带 BOM 文件 → 菜单「移除 BOM」→ dirty → 保存 → 磁盘头无 EF BB BF。
// Phase 2 添加 + 缺陷回归：无 BOM 文件原样保存字节不变（旧版此步被塞 BOM）→
//   「添加 BOM」→ 保存 → 磁盘头出现 EF BB BF。
// Phase 3 GBK：BOM 不可用（移除无 BOM 可去、添加 GBK 无 BOM 概念）→ 菜单双禁用。
// Phase 4 会话往返：sessionSave → 强杀 → 重启恢复 → bom 标志逐标签不漂移 → 再保存仍带 BOM。
// Phase 5 右键菜单：编辑器右键 → BOM 组（移除/添加，同一套 bomRules）→ 移除 →
//   再右键添加还原 → 保存落盘；GBK 标签双禁用但仍可见（置灰可见 = 可发现性）。
// 用法：node ui/smoke-bom.mjs
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const SB = path.resolve('target/smoke-bom');
const EXE = path.join(SB, 'crabpad.exe');
const DIAG = path.join(SB, 'Data', 'diag.log');
const PORT = 9235;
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
// WebView2 子进程退出滞后于主进程，重试等锁释放
for (let i = 0; i < 12; i++) {
  try { fs.rmSync(SB, { recursive: true, force: true }); break; }
  catch { await killSandboxProcs(); await sleep(1000); }
}
fs.rmSync(SB, { recursive: true, force: true });
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.mkdirSync(path.join(SB, 'ws'), { recursive: true });
fs.copyFileSync('target/release/crabpad.exe', EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');
// autosave 缺省定义在前端 settings store（enabled true），写 settings.json 不可靠——
// pinia 就绪后运行时禁用（App.vue deep watch 会重启定时器）
fs.writeFileSync(path.join(SB, 'Data', 'settings.json'), JSON.stringify({ editor: {} }));

// CDP 端口必须空闲：若被残留实例占用，新实例绑定不到 9235，CDP 会误驱旧实例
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
const bomPath = wsAbs('bom.md');
const plainPath = wsAbs('plain.md');
const gbkPath = wsAbs('gbk.txt');
const BOM_PLAIN = Buffer.from('# 带 BOM\n内容\n', 'utf8');
const PLAIN_BYTES = Buffer.from('# 无 BOM\n内容\n', 'utf8');
fs.writeFileSync(bomPath, Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), BOM_PLAIN]));
fs.writeFileSync(plainPath, PLAIN_BYTES);
fs.writeFileSync(gbkPath, Buffer.from([0xb2, 0xe2, 0xca, 0xd4])); // GBK「测试」

// ---------- 启动 / CDP 连接（Phase 4 重启复用） ----------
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
// 每次 connectCDP 换新 ws：onmessage 挂在全局函数上读当前 ws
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
// 保存完成的真实信号 = 宿主 fileSaved 桥回包。dirty 位轮询不可靠：从未脏过的
// 标签保存发出瞬间即通过（后台写盘未完），且迟到回包会清掉之后菜单置的脏位
// （P2/P4 竞态实证：磁盘无 BOM / 20 vs 17）
async function waitForSaved() {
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
    return true;
  })()`);
  await waitFor(`window.__saved === true`, 10000, 'fileSaved 回包');
}
const menuState = `(() => {
  const items = [...document.querySelectorAll('.sb-bom-item')];
  return {
    open: items.length === 2,
    enc: document.querySelector('.sb-enc')?.textContent ?? '',
    removeDisabled: items[0]?.disabled,
    addDisabled: items[1]?.disabled,
  };
})()`;
const openMenu = `document.querySelector('.sb-enc').click(), true`;
// 右键菜单：容器自身监听 @contextmenu（Monaco contextmenu:false），向容器派发
// 冒泡事件即触发 openContextMenu；BOM 项按 textContent 含 'BOM' 语言无关匹配
const openCtx = `document.querySelector('.editor-host-split').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })), true`;
const ctxBomItems = `[...document.querySelectorAll('.ctx-menu .menu-item')].filter(b => b.textContent.includes('BOM'))`;
const ctxState = `(() => {
  const items = ${ctxBomItems};
  return {
    open: !!document.querySelector('.ctx-menu'),
    bomItems: items.length,
    removeDisabled: items[0]?.disabled,
    addDisabled: items[1]?.disabled,
  };
})()`;

// ---------- Phase 1：移除 BOM ----------
launch([path.join('ws', 'bom.md')]);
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
await waitFor(`window.__docs.tabs.length === 1 && window.__docs.tabs[0].text.startsWith('# 带 BOM')`, 15000, 'bom.md 落标签');

let st = await evaljs(menuState);
ok(st.enc === 'UTF-8 BOM', 'P1: 状态栏显示 UTF-8 BOM', st.enc);
await evaljs(openMenu);
st = await evaljs(menuState);
ok(st.open && st.removeDisabled === false && st.addDisabled === true, 'P1: 菜单开——移除可用/添加禁用', JSON.stringify(st));
await evaljs(`document.querySelectorAll('.sb-bom-item')[0].click(), true`);
const afterRemove = await evaljs(`({ bom: window.__docs.activeTab.bom, dirty: window.__docs.activeTab.dirty, menu: !!document.querySelector('.sb-bom-menu') })`);
ok(afterRemove.bom === false && afterRemove.dirty === true, 'P1: bom 翻 false + 置脏（随下次保存落盘）', JSON.stringify(afterRemove));
ok(afterRemove.menu === false, 'P1: 应用后菜单收起');
await evaljs(`window.__docs.saveActive(), true`);
await waitForSaved();
const disk1 = fs.readFileSync(bomPath);
ok(!disk1.subarray(0, 3).equals(Buffer.from([0xef, 0xbb, 0xbf])) && disk1.equals(BOM_PLAIN), 'P1: 磁盘无 BOM 且内容原样', disk1.subarray(0, 8).toString('hex'));
st = await evaljs(menuState);
ok(st.enc === 'UTF-8', 'P1: 状态栏回落 UTF-8', st.enc);

// ---------- Phase 2：缺陷回归（原样保存不塞 BOM）+ 添加 BOM ----------
// 桥消息必须对象形态发送：postMessage(JSON.stringify(..)) 的字符串载荷会被
// WebView2 再编码为 JSON 字符串，宿主 parse_inbound 按白名单外静默忽略
await evaljs(`chrome.webview.postMessage(${JSON.stringify({ t: 'fileOpen', path: plainPath })}), true`);
await waitFor(`window.__docs.tabs.length === 2 && (window.__docs.activeTab.path || '').endsWith('plain.md')`, 10000, 'plain.md 落标签');
console.log('  ↳ activeTab.path =', await evaljs(`window.__docs.activeTab.path`));
st = await evaljs(menuState);
ok(st.enc === 'UTF-8', 'P2: 状态栏 UTF-8（无 BOM 文件）', st.enc);
await evaljs(`window.__docs.saveActive(), true`);
await waitForSaved();
const disk2 = fs.readFileSync(plainPath);
ok(disk2.equals(PLAIN_BYTES), 'P2 缺陷回归: 无 BOM UTF-8 原样保存字节不变（旧版被塞 BOM）', disk2.subarray(0, 8).toString('hex'));
await evaljs(openMenu);
st = await evaljs(menuState);
ok(st.open && st.removeDisabled === true && st.addDisabled === false, 'P2: 菜单——移除禁用/添加可用', JSON.stringify(st));
await evaljs(`document.querySelectorAll('.sb-bom-item')[1].click(), true`);
const afterAdd = await evaljs(`({ bom: window.__docs.activeTab.bom, dirty: window.__docs.activeTab.dirty })`);
ok(afterAdd.bom === true && afterAdd.dirty === true, 'P2: bom 翻 true + 置脏', JSON.stringify(afterAdd));
await evaljs(`window.__docs.saveActive(), true`);
await waitForSaved();
const disk3 = fs.readFileSync(plainPath);
ok(disk3.subarray(0, 3).equals(Buffer.from([0xef, 0xbb, 0xbf])) && disk3.subarray(3).equals(PLAIN_BYTES), 'P2: 磁盘头出现 EF BB BF 且内容原样', disk3.subarray(0, 8).toString('hex'));

// ---------- Phase 3：GBK 双禁用 ----------
await evaljs(`chrome.webview.postMessage(${JSON.stringify({ t: 'fileOpen', path: gbkPath })}), true`);
await waitFor(`window.__docs.tabs.length === 3 && (window.__docs.activeTab.path || '').endsWith('gbk.txt')`, 10000, 'gbk.txt 落标签');
st = await evaljs(menuState);
ok(st.enc === 'GBK', 'P3: 状态栏 GBK（编码检测）', st.enc);
await evaljs(openMenu);
st = await evaljs(menuState);
ok(st.open && st.removeDisabled === true && st.addDisabled === true, 'P3: GBK 菜单双禁用（无 BOM 概念）', JSON.stringify(st));
await evaljs(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), true`);
const closedByOutside = await evaljs(`!document.querySelector('.sb-bom-menu')`);
ok(closedByOutside, 'P3: 点外部收起菜单');

// ---------- Phase 4：会话往返（标志不漂移） ----------
await evaljs(`(() => {
  const p = window.__docs.toSessionPayload();
  chrome.webview.postMessage({ t: 'sessionSave', tabs: p.tabs, active: p.active });
  return true;
})()`);
await sleep(800);
ws.close();
await killSandboxProcs();
await sleep(2000);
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
})()`, 30000, '重启 pinia bridge');
await waitFor(`window.__docs.tabs.length === 3 && window.__docs.sessionRestored === true`, 15000, '会话恢复 3 标签');
const bomFlags = await evaljs(`window.__docs.tabs.map(t => t.path.split(/[\\\\/]/).pop() + ':' + t.bom + (t.dirty ? ':dirty' : ''))`);
ok(JSON.stringify(bomFlags) === JSON.stringify(['bom.md:false', 'plain.md:true', 'gbk.txt:false']), 'P4: bom 标志经会话往返逐标签一致', JSON.stringify(bomFlags));
await evaljs(`window.__docs.activeIndex = 1, true`);
st = await evaljs(menuState);
ok(st.enc === 'UTF-8 BOM', 'P4: 恢复后状态栏 UTF-8 BOM', st.enc);
await evaljs(`window.__docs.saveActive(), true`);
await waitForSaved();
const disk4 = fs.readFileSync(plainPath);
ok(disk4.equals(disk3), 'P4: 再保存无漂移（磁盘仍恰一次 BOM）', disk4.length + ' vs ' + disk3.length);

// ---------- Phase 5：编辑器右键菜单 BOM 组（与状态栏同一套 bomRules） ----------
// P4 收尾时 activeIndex 已是 1 = plain.md（bom=true）
await evaljs(openCtx);
let ct = await evaljs(ctxState);
ok(ct.open && ct.bomItems === 2 && ct.removeDisabled === false && ct.addDisabled === true,
  'P5: 右键菜单开——BOM 组在场，移除可用/添加禁用（带 BOM 文件）', JSON.stringify(ct));
await evaljs(`${ctxBomItems}[0].click(), true`);
const ctAfter = await evaljs(`({ bom: window.__docs.activeTab.bom, dirty: window.__docs.activeTab.dirty, menu: !!document.querySelector('.ctx-menu') })`);
ok(ctAfter.bom === false && ctAfter.dirty === true && ctAfter.menu === false,
  'P5: 右键「移除 BOM」→ bom 翻 false + 置脏 + 菜单收起', JSON.stringify(ctAfter));
st = await evaljs(menuState);
ok(st.enc === 'UTF-8', 'P5: 状态栏回落 UTF-8', st.enc);
await evaljs(openCtx);
ct = await evaljs(ctxState);
ok(ct.open && ct.removeDisabled === true && ct.addDisabled === false,
  'P5: 再右键——移除禁用/添加可用', JSON.stringify(ct));
await evaljs(`${ctxBomItems}[1].click(), true`);
const ctBack = await evaljs(`({ bom: window.__docs.activeTab.bom, dirty: window.__docs.activeTab.dirty })`);
ok(ctBack.bom === true && ctBack.dirty === true, 'P5: 右键「添加 BOM」→ bom 还原 true + 置脏', JSON.stringify(ctBack));
await evaljs(`window.__docs.saveActive(), true`);
await waitForSaved();
const disk5 = fs.readFileSync(plainPath);
ok(disk5.equals(disk3), 'P5: 保存落盘仍恰一次 BOM（与 P2 产物逐字节一致）', disk5.length + ' vs ' + disk3.length);
// GBK 标签：双禁用但仍可见（置灰可见 = 可发现性，与状态栏菜单同语义）
await evaljs(`window.__docs.activeIndex = 2, true`);
await evaljs(openCtx);
ct = await evaljs(ctxState);
ok(ct.open && ct.bomItems === 2 && ct.removeDisabled === true && ct.addDisabled === true,
  'P5: GBK 右键菜单双禁用但仍可见', JSON.stringify(ct));
await evaljs(`document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), true`);

console.log(`\n===== BOM 可见可控冒烟：PASS=${pass} FAIL=${fail} =====`);
try { ws.close(); } catch {}
await killSandboxProcs();
process.exit(fail ? 1 : 0);

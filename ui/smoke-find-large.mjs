// 冒烟：大文件组合条件查找高亮 + 换窗乱序回归
// 场景：1300 行 × ~1.8KB ≈ 2.3MB（便携沙箱 settings editor.largeFileMB=1 → 大文件窗口模式）；
// 组合条件「包含 QZAAA 并且 包含 QZBBB」命中行 10/100/200/300/400/700/1300（末行，无尾随换行）。
// Phase A（对照）：慢速 Enter 导航到 7/7 → 换窗后末行必须高亮 + 当前行标记。
// Phase B（乱序回归）：拦截 chrome.webview.postMessage 挂起全部 readLines 请求，
//   连续两次 Enter 触发两个换窗请求后**倒序释放**（新回包先到、旧回包后到）——
//   无串行化修复时旧窗口覆写新窗口，命中 7 所在行永远不高亮（用户报告现场）；
//   修复后 pending 期间请求被 coalesce，最终窗口必含命中 7。
// 用法：node ui/smoke-find-large.mjs
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const SB = path.resolve('target/smoke-find');
const EXE = path.join(SB, 'crabpad.exe');
const DIAG = path.join(SB, 'Data', 'diag.log');
const PORT = 9228;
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
fs.writeFileSync(path.join(SB, 'Data', 'settings.json'), JSON.stringify({ editor: { largeFileMB: 1 } }));

// CDP 端口必须空闲：若被残留实例占用，新实例绑定不到 9228，CDP 会误驱旧实例（B/C 窗口断言会全错）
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

// 测试文件：1300 行，命中行 = 10/100/200/300/400/700/1300（末行无尾随换行）
const HIT_LINES = new Set([10, 100, 200, 300, 400, 700, 1300]);
const pad = 'p'.repeat(1800);
const lines = [];
for (let i = 1; i <= 1300; i++) {
  lines.push(HIT_LINES.has(i) ? `QZAAA row ${i} QZBBB ${pad}` : `row ${i} ${pad}`);
}
const bigPath = path.join(SB, 'ws', 'big.log');
fs.writeFileSync(bigPath, lines.join('\n')); // 末行无尾随换行
console.log(`测试文件 ${(fs.statSync(bigPath).size / 1048576).toFixed(2)}MB, 1300 行`);

// ---------- 启动（CDP 9228 + diag） ----------
try { fs.rmSync(DIAG, { force: true }); } catch {}
spawn(EXE, [path.join('ws', 'big.log')], {
  cwd: SB, shell: false, detached: true, stdio: 'ignore',
  env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, CRABPAD_DIAG: '1' },
}).unref();

// ---------- CDP 连接 ----------
let ws = null;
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

let seqId = 0;
const pending = new Map();
ws.onmessage = (e) => {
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
async function shot(name) {
  const r = await send('Page.captureScreenshot', { format: 'png' });
  if (r.data) fs.writeFileSync(path.join(SB, name), Buffer.from(r.data, 'base64'));
}

// 等待 UI ready + 大文件首窗落位（model 500 行）
let ready = false;
const tR = Date.now();
while (Date.now() - tR < 30000 && !ready) {
  ready = await evaljs(`(() => {
    const ms = window.monaco?.editor?.getModels?.() ?? [];
    return ms.some((m) => m.getLineCount() === 500);
  })()`).catch(() => false);
  if (!ready) await sleep(500);
}
ok(ready, '大文件首窗落位（model 500 行 = 窗口模式生效）');

// diag 埋点捕获（find:* / doc:*）
await evaljs(`(() => {
  window.localStorage.setItem('crabpad-diag', '1');
  window.__logs = [];
  const orig = console.info;
  console.info = function (...a) { window.__logs.push(a.map(String).join(' ')); return orig.apply(this, a); };
  return true;
})()`);

// 装饰盘点：当前大文件 model 的词级高亮行集合 + 当前行标记 + 末行内容前缀（窗口身份判别）
// + 可视行号区间（读渲染态行号 gutter 的 DOM 真值；大文件模式 renderLineNumber 显示文件行号，
//   直接回答「跳过去高亮了但不在视觉窗口内」形态）
const DECO_EXPR = `(() => {
  const m = (window.monaco?.editor?.getModels?.() ?? []).find((x) => x.getLineCount() > 1);
  if (!m) return null;
  const all = m.getAllDecorations();
  const words = all.filter((d) => d.options.inlineClassName === 'find-word-hit').map((d) => d.range.startLineNumber);
  const cur = all.filter((d) => d.options.className === 'find-line-current').map((d) => d.range.startLineNumber);
  const nums = [...document.querySelectorAll('.monaco-editor .line-numbers')]
    .map((e) => Number(e.textContent)).filter((n) => Number.isFinite(n) && n > 0);
  return {
    modelLines: m.getLineCount(),
    wordLines: [...new Set(words)].sort((a, b) => a - b),
    cur,
    lastLine: m.getLineContent(m.getLineCount()).slice(0, 24),
    visMin: nums.length ? Math.min(...nums) : 0,
    visMax: nums.length ? Math.max(...nums) : 0,
  };
})()`;
/** 目标文件行是否落在可视视口（渲染出的行号区间）内 */
const fileLineInView = (d, fileLine) => d !== null && d.visMin > 0 && fileLine >= d.visMin && fileLine <= d.visMax;

// ---------- 打开查找面板（Ctrl+F 捕获期拦截） ----------
await evaljs(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', code: 'KeyF', ctrlKey: true, bubbles: true, cancelable: true })), true`);
await sleep(600);
ok(await evaljs(`!!document.querySelector('.find-panel')`), '查找面板打开');

// ---------- 输入组合条件：包含 QZAAA 并且 包含 QZBBB ----------
const setInput = async (idx, val) => evaljs(`(() => {
  const inputs = document.querySelectorAll('.find-cond input[type="text"]');
  const el = inputs[${idx}];
  if (!el) return false;
  el.value = ${JSON.stringify(val)};
  el.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await setInput(0, 'QZAAA');
await sleep(500);
await evaljs(`document.querySelector('.find-add').click(), true`);
await sleep(300);
await setInput(1, 'QZBBB');

// 等待查找完成（状态栏「共 7 行命中」）
let statusText = '';
const tS = Date.now();
while (Date.now() - tS < 20000) {
  statusText = await evaljs(`document.querySelector('.find-status')?.textContent ?? ''`);
  if (statusText.includes('7') && !statusText.includes('扫描中') && !statusText.includes('…')) break;
  await sleep(300);
}
await sleep(400);
statusText = await evaljs(`document.querySelector('.find-status')?.textContent ?? ''`);
console.log(`状态栏: ${statusText}`);
ok(/7/.test(statusText), '计数 = 共 7 行命中', statusText);

// 首窗高亮盘点：窗口 [1,500] 内命中 10/100/200/300/400 = 5 行
const deco1 = await evaljs(DECO_EXPR);
console.log(`首窗高亮: ${JSON.stringify(deco1)}`);
ok(deco1 !== null && deco1.wordLines.length === 5 && deco1.wordLines.includes(400),
  '首窗 5 行词级高亮（10/100/200/300/400）', JSON.stringify(deco1?.wordLines));
await shot('find-1-first-window.png');

const pressEnter = () => evaljs(`(() => {
  const el = document.querySelector('.find-cond input[type="text"]');
  el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  return true;
})()`);
const pressShiftEnter = () => evaljs(`(() => {
  const el = document.querySelector('.find-cond input[type="text"]');
  el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: true, bubbles: true, cancelable: true }));
  return true;
})()`);

// ---------- Phase A（对照）：慢速 Enter × 6 到 7/7（末行 1300，窗外交互） ----------
for (let i = 0; i < 6; i++) { await pressEnter(); await sleep(600); }
await sleep(1200);
const posA = await evaljs(`document.querySelector('.find-count')?.textContent ?? ''`);
ok(posA.trim().startsWith('7/7'), 'A: 导航到第 7/7 条', posA);
const decoA = await evaljs(DECO_EXPR);
console.log(`A 末窗: ${JSON.stringify(decoA)}`);
// 末窗 [801,1300]：命中 1300 → model 行 500
ok(decoA !== null && decoA.wordLines.includes(500) && decoA.lastLine.startsWith('QZAAA row 1300'),
  'A: 末行（文件 1300 = model 500）换窗后词级高亮', JSON.stringify(decoA));
ok(decoA !== null && decoA.cur.includes(500), 'A: 末行有当前命中行标记', JSON.stringify(decoA?.cur));
ok(fileLineInView(decoA, 1300), 'A: 命中行 1300 在可视视口内', `vis=[${decoA?.visMin}-${decoA?.visMax}]`);
await shot('find-2-last-hit.png');

// ---------- Phase B（乱序回归）：挂起 readLines，连续双跳后倒序释放 ----------
// 回到 5/7（命中 400）：7→6（700，窗外 → 换窗 [450,949]）→ 5（400，窗外 → 换窗 [150,649]）
await pressShiftEnter(); await sleep(900);
await pressShiftEnter(); await sleep(900);
const posB0 = await evaljs(`document.querySelector('.find-count')?.textContent ?? ''`);
ok(posB0.trim().startsWith('5/7'), 'B: 回退到 5/7 就绪', posB0);

// 挂起全部 readLines 出向消息（武装后），__releaseHeld() 倒序释放制造「新回包先到」
await evaljs(`(() => {
  window.__held = [];
  const orig = window.chrome.webview.postMessage.bind(window.chrome.webview);
  window.__origPost = orig;
  window.chrome.webview.postMessage = (msg) => {
    const s = typeof msg === 'string' ? msg : JSON.stringify(msg);
    if (s.includes('"readLines"')) { window.__held.push(msg); return; }
    orig(msg);
  };
  window.__releaseHeld = () => {
    const held = window.__held.splice(0);
    window.chrome.webview.postMessage = window.__origPost; // 先卸甲，释放走原通道
    for (const m of held.reverse()) window.__origPost(m);
    return held.length;
  };
  return true;
})()`);

await pressEnter(); // → 6/7（700，窗外 [150,649] → loadLargeWindow(700)，请求被挂起）
await sleep(120);
await pressEnter(); // → 7/7（1300，旧窗外 → loadLargeWindow(1300)，请求被挂起/入队）
await sleep(400);
const heldCount = await evaljs(`window.__held.length`);
console.log(`挂起的 readLines 请求数: ${heldCount}`);
const released = await evaljs(`window.__releaseHeld()`);
console.log(`倒序释放: ${released} 个请求（新先旧后）`);
await sleep(2000); // 等全部回包落地 + 补发链收尾

const posB = await evaljs(`document.querySelector('.find-count')?.textContent ?? ''`);
const decoB = await evaljs(DECO_EXPR);
console.log(`B 终态: pos=${posB} ${JSON.stringify(decoB)}`);
const hlB = await evaljs(`window.__logs.filter((l) => l.includes('[doc:linesRead]') || l.includes('[find:highlight]')).slice(-6)`);
console.log(`B 日志尾: ${JSON.stringify(hlB)}`);
ok(posB.trim().startsWith('7/7'), 'B: 导航计数到 7/7', posB);
ok(decoB !== null && decoB.lastLine.startsWith('QZAAA row 1300'),
  'B: 最终窗口 = [801,1300]（旧回包不得覆写新窗口）', decoB?.lastLine);
ok(decoB !== null && decoB.wordLines.includes(500),
  'B: 乱序后命中 7（文件 1300 = model 500）词级高亮在场', JSON.stringify(decoB?.wordLines));
ok(decoB !== null && decoB.cur.includes(500),
  'B: 命中 7 有当前命中行标记', JSON.stringify(decoB?.cur));
ok(fileLineInView(decoB, 1300), 'B: 乱序后命中行 1300 在可视视口内', `vis=[${decoB?.visMin}-${decoB?.visMax}]`);
await shot('find-3-inversion.png');

// ---------- Phase C（自愈回归）：查找后文件被外部追加，totalLines 过期 → 落窗不含目标 → 重跳 ----------
// 追加 4000 行（新命中在行 4900），文件 1300 → 5300 行；应用无文件监听，largeState.totalLines 保持 1300。
// 换条件（Aa 大小写）触发重查 → 8 命中；跳到新命中 4900 时旧 totalLines 钳出的窗口够不到目标，
// consumeLargeReveal 自愈分支按最新 totalLines 重跳（修复前：永久挂起，「跳过去不高亮」）。
{
  const extra = [];
  for (let i = 1301; i <= 5300; i++) {
    extra.push(i === 4900 ? `QZAAA row ${i} QZBBB ${pad}` : `row ${i} ${pad}`);
  }
  fs.appendFileSync(bigPath, '\n' + extra.join('\n'));
  console.log(`外部追加后 ${(fs.statSync(bigPath).size / 1048576).toFixed(2)}MB, 5300 行（新命中 @4900）`);
  await evaljs(`document.querySelector('.find-cond .find-inbtn').click(), true`); // Aa：触发新查询
  let statusC = '';
  const tC = Date.now();
  while (Date.now() - tC < 20000) {
    statusC = await evaljs(`document.querySelector('.find-status')?.textContent ?? ''`);
    if (statusC.includes('8') && !statusC.includes('…')) break;
    await sleep(300);
  }
  await sleep(400);
  statusC = await evaljs(`document.querySelector('.find-status')?.textContent ?? ''`);
  console.log(`C 状态栏: ${statusC}`);
  ok(statusC.includes('8'), 'C: 追加后重查 = 共 8 行命中', statusC);
  for (let i = 0; i < 7; i++) { await pressEnter(); await sleep(600); }
  await sleep(2500); // 落空窗 + 自愈重跳两次回包
  const posC = await evaljs(`document.querySelector('.find-count')?.textContent ?? ''`);
  // 视口判定对渲染时序敏感（单点读可能撞在换窗/重渲中间帧 gutter 未出），轮询读到稳定视口
  let decoC = await evaljs(DECO_EXPR);
  const tV = Date.now();
  while (!fileLineInView(decoC, 4900) && Date.now() - tV < 4000) {
    await sleep(200);
    decoC = await evaljs(DECO_EXPR);
  }
  console.log(`C 终态: pos=${posC} ${JSON.stringify(decoC)}`);
  const hlC = await evaljs(`window.__logs.filter((l) => l.includes('不含目标') || l.includes('[doc:linesRead]')).slice(-4)`);
  console.log(`C 自愈日志: ${JSON.stringify(hlC)}`);
  // 自愈后窗口 [4650,5149]：命中 4900 → model 行 251
  ok(posC.trim().startsWith('8/8'), 'C: 导航到第 8/8 条（追加的新命中）', posC);
  ok(decoC !== null && decoC.wordLines.includes(251), 'C: 自愈重跳后命中 4900（= model 251）词级高亮在场', JSON.stringify(decoC?.wordLines));
  ok(decoC !== null && decoC.cur.includes(251), 'C: 命中 4900 有当前命中行标记', JSON.stringify(decoC?.cur));
  ok(fileLineInView(decoC, 4900), 'C: 命中行 4900 在可视视口内', `vis=[${decoC?.visMin}-${decoC?.visMax}]`);
  await shot('find-4-selfheal.png');
}

// ---------- Phase D（导出命中行）：点击导出 → 新标签内容为全部命中行按文件序 ----------
{
  // 导出按钮 = 主行第 4 个图标钮（↑ ↓ 高亮笔 [导出] ×）
  await evaljs(`(() => {
    const btns = document.querySelectorAll('.find-cond.main .find-icon-btn');
    btns[3].click();
    return btns.length;
  })()`);
  // 等新标签就绪：出现一个 8 行且首行为命中行的新 model
  let exported = null;
  const tD = Date.now();
  while (Date.now() - tD < 15000) {
    exported = await evaljs(`(() => {
      const ms = (window.monaco?.editor?.getModels?.() ?? []);
      const m = ms.find((x) => x.getLineCount() === 8 && x.getLineContent(1).startsWith('QZAAA row 10 '));
      if (!m) return null;
      const lines = [];
      for (let i = 1; i <= 8; i++) lines.push(m.getLineContent(i).slice(0, 24));
      return { lines, tabCount: document.querySelectorAll('.tab').length };
    })()`);
    if (exported !== null) break;
    await sleep(300);
  }
  console.log(`D 导出内容: ${JSON.stringify(exported)}`);
  // 带尾随空格的标记防「row 10」误中「row 100」
  const expectRows = ['QZAAA row 10 ', 'QZAAA row 100 ', 'QZAAA row 200 ', 'QZAAA row 300 ',
    'QZAAA row 400 ', 'QZAAA row 700 ', 'QZAAA row 1300 ', 'QZAAA row 4900 '];
  ok(exported !== null && exported.lines.length === 8
    && exported.lines.every((l, i) => l.startsWith(expectRows[i])),
    'D: 导出新标签 = 8 条命中行按文件序（含自愈追加的 4900）', JSON.stringify(exported?.lines));
  const stillThere = await evaljs(`document.querySelector('.find-status')?.textContent ?? ''`);
  ok(stillThere.includes('8'), 'D: 导出后查找状态不受扰（仍 8 行命中）', stillThere);
  await shot('find-5-export.png');
}

// ---------- Phase E（扫描进度行）：观测一次真实大文件全扫期间的进度行
// （spinner + 字节比例进度条 + 百分比 + 停止钮）：
//  1. 扫描中（searching=true）.find-progress 在场 + 停止钮
//  2. 首个字节进度到达前为不定态滑条；到达后确定态百分比推进（首 < 末，证 scannedBytes/totalBytes 链路）
//  3. 扫描进行中点停止钮 → cancelPendingSearch → 进度行消失
// 根因教训：Phase D 导出后活动标签切到「导出命中行」普通标签，改条件触发的是普通标签重查
// （不发 searchFile、无扫描、无进度行）——Phase E 必须先点回 big.log 标签。
// 观测教训：快盘上 1.2GB 全扫可 <1s，不能先 sleep 1s 再轮询——改条件后从 t=0（30ms）起轮询。
// 文件放大到 ~0.9GB（32KB 行 → 逐行匹配吃 CPU，全扫 ~3-5s）使观测窗口稳定。
{
  // 先点回 big.log 标签（Phase D 的导出标签此刻是活动的）
  const tabBack = await evaljs(`(() => {
    const tabs = [...document.querySelectorAll('.tab')];
    const t = tabs.find((e) => (e.querySelector('.tab-name')?.textContent ?? '') === 'big.log');
    if (t) t.click();
    return { found: t !== undefined, status: document.querySelector('.find-status')?.textContent ?? '' };
  })()`);
  await sleep(1200); // 激活稳定 + 大文件窗口 model 就绪 + 该标签一次快扫（小文件，~50ms）收尾
  console.log(`E 点回 big.log 标签: ${JSON.stringify(tabBack)}`);

  // 放大 big.log 到 ~0.9GB（32KB 行 × 28000；分块 append 避免一次性建 0.9GB 大字符串）
  const bigPad = 'p'.repeat(32 * 1024);
  const chunkE = Array.from({ length: 2_000 }, (_, i) => `row ${i} ${bigPad}`).join('\n') + '\n';
  for (let k = 0; k < 14; k++) fs.appendFileSync(bigPath, chunkE); // ~0.9GB
  const bigE = fs.statSync(bigPath).size;
  console.log(`E 追加后 ${(bigE / 1073741824).toFixed(2)}GB`);

  // 改第二条件文本（v-model 走 input 事件触发防抖重查）
  const setCond = (val) => evaljs(`(() => {
    const el = document.querySelectorAll('.find-cond input[type="text"]')[1];
    if (!el) return false;
    el.value = ${JSON.stringify(val)};
    el.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  const readProg = () => evaljs(`(() => {
      const pctEl = document.querySelector('.find-progress-pct');
      const fill = document.querySelector('.find-progress-fill');
      return {
        row: !!document.querySelector('.find-progress'),
        stop: !!document.querySelector('.find-progress-stop'),
        indet: fill ? fill.classList.contains('indeterminate') : false,
        pct: pctEl ? Number(String(pctEl.textContent).replace(/[^0-9.]/g, '')) : null,
        status: document.querySelector('.find-status')?.textContent ?? '',
        count: document.querySelector('.find-count')?.textContent ?? '',
      };
    })()`);

  // E.1 观测扫描：触发一次 0 命中全扫，**自然跑完**（不点停止），采集完整字节百分比序列
  const tagA = 'QZBBB' + String(Date.now());
  const changedA = await setCond(tagA);
  console.log(`E 改第二条件=${changedA}（E.1 观测扫描，~0.9GB 全扫自然跑完）`);
  let sawRow = false, sawStop = false, sawIndet = false, pctSeen = [], diag = [];
  const tA = Date.now();
  while (Date.now() - tA < 25000) {
    const s = await readProg().catch(() => null);
    if (s === null) { await sleep(120); continue; }
    if (s.row) {
      sawRow = true;
      if (s.stop) sawStop = true;
      if (s.indet) sawIndet = true;
      if (s.pct !== null) pctSeen.push(s.pct);
      if (diag.length < 6) diag.push(`ROW c=${s.count}|st=${s.status}|pct=${s.pct}|indet=${s.indet}`);
    } else if (sawRow) {
      break; // 进度行消失 = 扫描自然完成
    } else if (diag.length < 6) {
      diag.push(`NOROW c=${s.count}|st=${s.status}`);
    }
    await sleep(40);
  }
  const lastPct = pctSeen.length ? pctSeen[pctSeen.length - 1] : 0;
  console.log(`E.1 轮询: sawRow=${sawRow} sawStop=${sawStop} sawIndet=${sawIndet} pctSeen=${JSON.stringify(pctSeen.slice(0, 24))} max=${Math.max(0, ...pctSeen)}`);
  console.log(`E.1 诊断: ${JSON.stringify(diag)}`);
  ok(sawRow, 'E.1: 扫描中进度行在场（spinner+进度条）');
  ok(sawStop, 'E.1: 停止钮在场');
  ok(sawIndet, 'E.1: 首个字节进度前为不定态滑条', '未观测到不定态采样');
  ok(pctSeen.length >= 2, 'E.1: 观测到字节百分比进度（≥2 个采样点）', JSON.stringify(pctSeen));
  ok(pctSeen.length >= 2 && pctSeen[0] < lastPct, 'E.1: 百分比随扫描推进（首 < 末）', `first=${pctSeen[0]} last=${lastPct}`);

  // E.2 停止钮：再触发一次扫描，扫描进行中点停止钮 → 进度行消失（宿主记 cancelled）
  const tagB = 'QZBBB' + String(Date.now()) + 'x';
  const changedB = await setCond(tagB);
  console.log(`E 改第二条件=${changedB}（E.2 停止钮验证）`);
  let stopClicked = false;
  const tB = Date.now();
  while (Date.now() - tB < 15000) {
    const s = await readProg().catch(() => null);
    if (s === null) { await sleep(100); continue; }
    if (s.row && s.stop) {
      await evaljs(`document.querySelector('.find-progress-stop')?.click(), true`);
      stopClicked = true;
      break;
    }
    await sleep(40);
  }
  await sleep(500);
  const afterStop = await evaljs(`({ prog: !!document.querySelector('.find-progress') })`);
  ok(stopClicked, 'E.2: 扫描进行中点击了停止钮', '进度行未再出现/停止钮缺席');
  ok(afterStop.prog === false, 'E.2: 停止后进度行消失', JSON.stringify(afterStop));
}

console.log(`\n===== 大文件查找高亮冒烟：PASS=${pass} FAIL=${fail} =====`);
try { ws.close(); } catch {}
await killSandboxProcs();
process.exit(fail ? 1 : 0);

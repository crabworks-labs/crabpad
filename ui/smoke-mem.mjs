// 内存剖面冒烟（自研引擎动机量化）：「什么都没干」的 500MB 花在哪。
// 阶段 S0 空闲（挂载后 15s，零标签）→ S1 开 1 个 md → S2 开 10 个文件 →
// S3 分屏双编辑器 + 预览。每阶段采集：crabpad + 沙箱 msedgewebview2 进程树的
// WorkingSet/Private 合计与明细 + 页面 performance.memory + diag mem-guard 痕迹。
// 用法：node ui/smoke-mem.mjs（只测不改；数字供基线表）
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import WebSocket from 'ws';

const ROOT = path.resolve('..');
const SB = path.join(ROOT, 'target', 'smoke-mem2');
const EXE = path.join(SB, 'crabpad.exe');
const DIAG = path.join(SB, 'Data', 'diag.log');
const PORT = 9500 + Math.floor(Math.random() * 300);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const runPs = (script) => new Promise((res) => {
  const p = spawn('powershell.exe', ['-NoProfile', '-C', script], { shell: false });
  let s = '';
  p.stdout.on('data', (c) => (s += c.toString('utf8')));
  p.stderr.on('data', () => {});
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

// 进程树内存：crabpad + 沙箱 msedgewebview2（CommandLine 含沙箱路径）
async function procMem() {
  const esc = SB.replace(/\\/g, '\\\\');
  const out = await runPs(
    `Get-CimInstance Win32_Process -Filter "name='crabpad.exe' or name='msedgewebview2.exe'" ` +
    `| Where-Object { $_.CommandLine -match '${esc}' -or $_.ExecutablePath -match '${esc}' } ` +
    `| ForEach-Object { $p = Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue; ` +
    `if ($p) { "{0}|{1}|{2}|{3}" -f $_.Name, $p.Id, [math]::Round($p.WorkingSet64/1MB), [math]::Round($p.PrivateMemorySize64/1MB) } }`);
  const rows = out.split(/\r?\n/).filter((l) => l.includes('|')).map((l) => {
    const [name, pid, ws, priv] = l.trim().split('|');
    return { name, pid: Number(pid), ws: Number(ws), priv: Number(priv) };
  });
  const crab = rows.filter((r) => r.name === 'crabpad.exe');
  const web = rows.filter((r) => r.name === 'msedgewebview2.exe');
  return { crab, web, totalWs: rows.reduce((a, r) => a + r.ws, 0), totalPriv: rows.reduce((a, r) => a + r.priv, 0), rows };
}

await killSandboxProcs();
await sleep(1500);
let clean = false;
for (let i = 0; i < 10; i++) {
  try { fs.rmSync(SB, { recursive: true, force: true }); clean = !fs.existsSync(SB); if (clean) break; else console.log('  rm 后仍存在，重删…'); }
  catch (e) { console.log(`  rmSync ${i + 1} 次: ${e.code ?? e.message}`); await killSandboxProcs(); await sleep(1000); }
}
if (!clean) { console.log('FAIL 沙箱未清净'); process.exit(4); }
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.mkdirSync(path.join(SB, 'ws'), { recursive: true });
fs.copyFileSync(path.join(ROOT, 'target', 'release', 'crabpad.exe'), EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');
// CRABPAD_MEM_LOW=1：settings.json 预置 editor.lowMemory=true（验证宿主开关链路：
// 启动追加 --disable-gpu，webview 命令行可见）
if (process.env.CRABPAD_MEM_LOW === '1') {
  fs.writeFileSync(path.join(SB, 'Data', 'settings.json'), JSON.stringify({ editor: { lowMemory: true } }));
}
const mdBody = ['# 标题', '', ...Array.from({ length: 200 }, (_, i) => `第${i}行内容，含一些中文文本与数字 12345。`)].join('\n');
fs.writeFileSync(path.join(SB, 'ws', 'sample.md'), mdBody);
const bigBody = Array.from({ length: 200000 }, (_, i) => `line ${i}: some data value ${i * 7}`).join('\n');
fs.writeFileSync(path.join(SB, 'ws', 'big.log'), bigBody);
for (let i = 0; i < 10; i++) fs.writeFileSync(path.join(SB, 'ws', `t${i}.txt`), `file ${i}\n` + '内容'.repeat(500));

// CRABPAD_MEM_NOGPU=1：附加 --disable-gpu 对照（评估低内存模式开关的收益）
const extraArgs = process.env.CRABPAD_MEM_NOGPU === '1' ? ' --disable-gpu' : ''
spawn(EXE, [], {
  cwd: SB, shell: false, detached: true, stdio: 'ignore',
  env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}${extraArgs}` },
}).unref();
let ws = null;
for (let i = 0; i < 40; i++) {
  try {
    const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
    const page = list.find((t) => t.type === 'page' && t.url.includes('app.local'));
    if (page) { ws = new WebSocket(page.webSocketDebuggerUrl); await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej }); break; }
  } catch {}
  await sleep(500);
}
if (!ws) { console.log('FAIL CDP 未就绪'); process.exit(3); }
let seqId = 0;
const pending = new Map();
ws.addEventListener('message', (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
});
const send = (method, params = {}) => new Promise((res) => { const id = ++seqId; pending.set(id, res); ws.send(JSON.stringify({ id, method, params })); });
const evaljs = async (expr) => {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.result?.exceptionDetails) throw new Error('eval: ' + JSON.stringify(r.result.exceptionDetails).slice(0, 200));
  return r.result?.result?.value;
};
const waitFor = async (expr, timeout = 15000) => {
  const t0 = Date.now();
  while (Date.now() - t0 < timeout) { if (await evaljs(expr)) return true; await sleep(200); }
  return false;
};
const bridgeSend = (obj) => evaljs(`window.chrome.webview.postMessage(${JSON.stringify(obj)})`);
const store = `document.querySelector('#app').__vue_app__.config.globalProperties.$pinia._s`;
const openFile = async (name) => {
  await bridgeSend({ t: 'fileOpen', path: path.join(SB, 'ws', name).replace(/\\/g, '/') });
  await waitFor(`(() => { const st=${store}.get('documents'); return st.tabs.some(t2 => t2.path.endsWith('${name}')) })()`, 10000);
};
const closeAll = async () => {
  await evaljs(`(() => { const st=${store}.get('documents'); while (st.tabs.length > 0) st.closeTab(st.tabs.length - 1); return st.tabs.length })()`);
};

async function snapshot(label) {
  await sleep(4000); // 让 GC/页面稳定
  const pm = await evaljs(`(() => { const m = performance.memory ?? {}; return { jsHeapMB: Math.round((m.usedJSHeapSize ?? 0) / 1048576), jsAllocMB: Math.round((m.totalJSHeapSize ?? 0) / 1048576) } })()`);
  const procs = await procMem();
  const webDetail = procs.web.map((r) => `${r.ws}`).join('+');
  console.log(`${label}  总WS=${procs.totalWs}MB (crabpad=${procs.crab.reduce((a, r) => a + r.ws, 0)}MB, web=${procs.web.reduce((a, r) => a + r.ws, 0)}MB [${procs.web.length}个: ${webDetail}])  总Priv=${procs.totalPriv}MB  JS堆=${pm.jsHeapMB}MB/${pm.jsAllocMB}MB`);
}

await waitFor(`document.querySelector('#app') !== null && document.querySelector('#app').__vue_app__ != null`, 30000);
await sleep(11000); // 空闲余温（首帧+资源装载+GC 平稳）
await snapshot('S0 空闲(0标签)      ');
await openFile('sample.md');
await snapshot('S1 开1个md          ');
for (let i = 0; i < 10; i++) await openFile(`t${i}.txt`);
await snapshot('S2 开11个文件       ');
await openFile('big.log');
await snapshot('S3 +20万行大文件    ');
await evaljs(`(() => { const st=${store}.get('documents'); const i=st.tabs.findIndex(t=>t.path.endsWith('big.log')); if(i>=0) st.closeTab(i); })()`);
await evaljs(`(() => { ${store}.get('ui').toggleSplitView() })()`);
await sleep(2500);
await snapshot('S4 分屏双编辑器     ');
await evaljs(`(() => { ${store}.get('ui').toggleSplitView() })()`);
await evaljs(`(() => { const st=${store}.get('documents'); const i=st.tabs.findIndex(t=>t.path.endsWith('sample.md')); if(i>=0) st.activeIndex=i; })()`);
await evaljs(`(() => { ${store}.get('ui').togglePreview() })()`);
await sleep(2500);
await snapshot('S5 +md预览          ');
await closeAll();
await sleep(3000);
await snapshot('S6 全部关闭回到空闲 ');
await bridgeSend({ t: 'memRelease' });
await sleep(2000);
await snapshot('S7 修剪工作集后      ');

// lowMemory 链路证据：沙箱 msedgewebview2 命令行含 --disable-gpu 的进程数
{
  const esc = SB.replaceAll('\\', '\\\\');
  const cnt = await runPs(
    `(Get-CimInstance Win32_Process -Filter "name='msedgewebview2.exe'" ` +
    `| Where-Object { $_.CommandLine -match '${esc}' -and $_.CommandLine -match 'disable-gpu' } ` +
    `| Measure-Object).Count`);
  console.log(`含 --disable-gpu 的 webview 进程数: ${cnt.trim()}（lowMemory 开启期望 ≥1）`);
}
try { const d = fs.readFileSync(DIAG, 'utf8'); const g = d.split('\n').filter((l) => l.includes('mem-guard') || l.includes('lowMemory')); if (g.length) console.log('diag:\n' + g.join('\n')); } catch {}
await killSandboxProcs();
process.exit(0);

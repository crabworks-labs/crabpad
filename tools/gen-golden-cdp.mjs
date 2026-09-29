// K0 黄金 corpus 生成器（实现方案 §3 K0）：
// CDP 驱动现役 CrabPad(Monaco) 重放操作脚本，回填 expect（文本/选区/undo 深度/token 流），
// 落盘 testdata/golden/<name>.golden.json 供 Rust 侧对拍（gui/src/bin/k0.rs）。
//
// 用法：node tools/gen-golden-cdp.mjs [testdir]
//   testdir 缺省 = testdata/golden（相对仓库根，即本脚本上两级）
// 前置：主仓 target/release/crabpad.exe 已构建（release 单文件内嵌 dist）。
//
// 语义约定：
// - undo_depth = 连续 undo 至文本不再变化的步数（行为语义；探测后 redo 还原）。
// - type 的 text 不允许含 \n（换行一律用 newline op，保持操作原子性对齐 Monaco）。
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
// 冒烟沙箱按全局约定放 D:\cache\code_agent\.tmp\te\（2026-09-29 新临时文件规则）
const SB = path.join('D:/cache/code_agent/.tmp/te', 'k0-sandbox');
const EXE = path.join(SB, 'crabpad.exe');
const PORT = 9242;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const GOLDEN_DIR = process.argv[2]
  ? path.resolve(process.argv[2])
  : path.join(ROOT, 'testdata', 'golden');

const scenarios = fs
  .readdirSync(GOLDEN_DIR)
  .filter((f) => f.endsWith('.ops.json'))
  .map((f) => ({ file: path.join(GOLDEN_DIR, f), script: JSON.parse(fs.readFileSync(path.join(GOLDEN_DIR, f), 'utf8')) }));
if (scenarios.length === 0) {
  console.log('FAIL  无 .ops.json 场景');
  process.exit(2);
}

// ---------- 沙箱（定向清理，不动用户实例） ----------
const runPs = (script) =>
  new Promise((res) => {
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
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.mkdirSync(path.join(SB, 'ws'), { recursive: true });
fs.copyFileSync(path.join(ROOT, '..', '..', 'target', 'release', 'crabpad.exe'), EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');

const portFree = () =>
  runPs(`(Get-NetTCPConnection -LocalPort ${PORT} -State Listen -ErrorAction SilentlyContinue) -eq $null`).then(
    (o) => o.trim() === 'True'
  );
for (let i = 0; i < 10; i++) {
  if (await portFree()) break;
  await killSandboxProcs();
  await sleep(1500);
}
if (!(await portFree())) {
  console.log(`FAIL  CDP 端口 ${PORT} 被外部进程占用`);
  process.exit(4);
}

spawn(EXE, [], {
  cwd: SB, shell: false, detached: true, stdio: 'ignore',
  env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, CRABPAD_DIAG: '1' },
}).unref();

let ws = null;
let seq = 0;
const pending = new Map();
{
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
ws.addEventListener('message', (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
});
const send = (method, params = {}) =>
  new Promise((res) => { const id = ++seq; pending.set(id, res); ws.send(JSON.stringify({ id, method, params })); });
const evalJs = async (expr) => {
  const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
  if (r.result?.exceptionDetails) throw new Error('page js: ' + JSON.stringify(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text));
  return r.result?.result?.value;
};

// 等 Monaco 就绪（editor.main 异步装载后才挂 window.monaco）
{
  const t0 = Date.now();
  for (;;) {
    const ready = await evalJs(`typeof monaco !== 'undefined' && !!monaco.editor`).catch(() => false);
    if (ready) break;
    if (Date.now() - t0 > 40000) { console.log('FAIL  40s 内 monaco 未就绪'); process.exit(6); }
    await sleep(500);
  }
}

// 桥：对象形态发送（字符串载荷会被 WebView2 再编码为 JSON 字符串，宿主白名单外忽略）；
// CDP 里必须在页面内调 chrome.webview.postMessage
const bridgeSend = (msg) => evalJs(`chrome.webview.postMessage(${JSON.stringify(msg)}), true`);

let pass = 0, fail = 0;
const ok = (cond, label) => { if (cond) { pass++; console.log(`PASS  ${label}`); } else { fail++; console.log(`FAIL  ${label}`); } };

const EXT_BY_LANG = { plaintext: '.txt', javascript: '.js', json: '.json', markdown: '.md', python: '.py' };

for (const { file, script } of scenarios) {
  const name = script.name;
  for (const op of script.ops) {
    if (op.op === 'type' && op.text.includes('\n')) { console.log(`FAIL  ${name}: type text 含 \\n，请用 newline op`); process.exit(5); }
  }

  // 建初始文件并经桥打开（对象形态）
  const ext = EXT_BY_LANG[script.lang] ?? '.txt';
  const p = path.join(SB, 'ws', `${name}-initial${ext}`).replace(/\\/g, '/');
  fs.writeFileSync(p, script.initial, 'utf8');
  const before = await evalJs(`monaco.editor.getModels().map((m) => m.id)`);
  bridgeSend({ t: 'fileOpen', path: p });
  let modelId = null;
  for (let i = 0; i < 40; i++) {
    modelId = await evalJs(`
      (() => {
        const before = new Set(${JSON.stringify(before)});
        const m = monaco.editor.getModels().find((m) => !before.has(m.id));
        return m ? m.id : null;
      })()`);
    if (modelId) break;
    await sleep(250);
  }
  if (!modelId) { console.log(`FAIL  ${name}: fileOpen 后无新 model`); fail++; continue; }
  await evalJs(`
    (() => {
      const m = monaco.editor.getModels().find((m) => m.id === ${JSON.stringify(modelId)});
      monaco.editor.getEditors()[0].setModel(m);
      monaco.editor.setModelLanguage(m, ${JSON.stringify(script.lang)});
      // 行尾钉死 LF：Monaco 在 Windows 默认 CRLF，golden 口径统一 LF（内核跨平台）
      m.setEOL(monaco.editor.EndOfLineSequence.LF);
    })()`);
  await sleep(300);

  // 重放操作
  for (const op of script.ops) {
    await evalJs(`
      (() => {
        const ed = monaco.editor.getEditors()[0];
        const op = ${JSON.stringify(op)};
        switch (op.op) {
          case 'type': ed.trigger('k0', 'type', { text: op.text }); break;
          case 'newline': ed.trigger('k0', 'type', { text: '\\n' }); break;
          case 'backspace': ed.trigger('k0', 'deleteLeft'); break;
          case 'undo': ed.trigger('k0', 'undo'); break;
          case 'redo': ed.trigger('k0', 'redo'); break;
          case 'moveTo': ed.setPosition({ lineNumber: op.line, column: op.col }); break;
          default: throw new Error('unknown op ' + op.op);
        }
      })()`);
  }
  await sleep(200);

  // 捕获 expect（先捕 text/selections/tokens，再探测 undo 深度，最后 redo 还原）
  const captured = await evalJs(`
    (() => {
      const ed = monaco.editor.getEditors()[0];
      const model = ed.getModel();
      const text = model.getValue();
      const selections = ed.getSelections().map((s) => [s.startLineNumber, s.startColumn, s.endLineNumber, s.endColumn]);
      const lang = model.getLanguageId();
      const tokenLines = monaco.editor.tokenize(text, lang);
      const tokens = tokenLines.map((line, li) => {
        const lineText = (text.split('\\n')[li] ?? '');
        return line.map((tk, i) => ({ s: tk.offset, e: i + 1 < line.length ? line[i + 1].offset : lineText.length, t: tk.type }));
      });
      return { text, selections, tokens };
    })()`);

  const undoDepth = await evalJs(`
    (async () => {
      const ed = monaco.editor.getEditors()[0];
      const model = ed.getModel();
      const finalText = model.getValue();
      let n = 0, prev = finalText;
      for (let i = 0; i < 80; i++) {
        ed.trigger('k0', 'undo');
        const cur = model.getValue();
        if (cur === prev) break;
        n++; prev = cur;
        await new Promise((r) => setTimeout(r, 30));
      }
      for (let i = 0; i < n + 10; i++) {
        ed.trigger('k0', 'redo');
        if (model.getValue() === finalText) break;
        await new Promise((r) => setTimeout(r, 30));
      }
      return { depth: n, restored: model.getValue() === finalText };
    })()`);

  const golden = {
    name,
    lang: script.lang,
    initial: script.initial,
    ops: script.ops,
    tolerance: script.tolerance ?? [],
    note: script.note ?? undefined,
    expect: {
      text: captured.text,
      selections: captured.selections,
      undo_depth: undoDepth.depth,
      tokens: captured.tokens,
    },
  };
  const outFile = file.replace(/\.ops\.json$/, '.golden.json');
  fs.writeFileSync(outFile, JSON.stringify(golden, null, 2));
  ok(undoDepth.restored, `${name}: undo 探测后还原（depth=${undoDepth.depth}）`);
  ok(fs.existsSync(outFile), `${name}: golden 落盘 ${path.basename(outFile)}`);
}

await killSandboxProcs();
console.log(`\nK0 生成器：${pass} pass / ${fail} fail`);
process.exit(fail > 0 ? 1 : 0);

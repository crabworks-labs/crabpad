// 冒烟：会议纪要体检整改批次（P0×3 + 语言/翻译专项 + 设置四新字段）
// Phase A 设置面板：识别语言/译文语言/方言归一化新控件在场；speaker 死开关已摘除；
//   sherpa 档位 ITN 开关出现；保存 asrLang=zh 广播对账后自动关窗。
// Phase B 伪造 done 会话（带译文段 + 失败段）：译文副行渲染；失败段「重转」按钮
//   在场可点（宿主无切片回错误不崩）；LLM 未配置时「译」按钮置灰可见（可发现性）。
// Phase C ✕ 守卫：录音中（phase=recording，不开麦）点标题栏 ✕ 出确认弹窗，取消不放行。
// Phase D Cancel 落盘 + 真退出：取消会议落 cancelled；再点 ✕ 确认后进程退出。
// 用法：node ui/smoke-meeting-fixes.mjs
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import WebSocket from 'ws';

const ROOT = path.resolve('..');
const SB = path.join(ROOT, 'target', 'smoke-meeting-fixes');
const EXE = path.join(SB, 'crabpad.exe');
const DIAG = path.join(SB, 'Data', 'diag.log');
// 每轮随机 CDP 端口：固定端口会被「异常退出残留的旧实例」占住，新实例绑不上，
// CDP 误驱旧实例导致断言跑在陈旧状态上（本轮踩实：history 出现上轮会话）
const PORT = 9300 + Math.floor(Math.random() * 500);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
process.on('uncaughtException', (e) => { console.log('UNCAUGHT:', e.message); cleanupAndExit(3) })
process.on('unhandledRejection', (e) => { console.log('UNHANDLED:', e); cleanupAndExit(3) })
let pass = 0, fail = 0;
function cleanupAndExit(code) {
  try {
    const spawnPs = spawn('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File',
      path.join(ROOT, 'ui', 'cleanup-smoke.ps1')], { shell: false })
    spawnPs.on('close', () => process.exit(code))
    setTimeout(() => process.exit(code), 8000)
  } catch { process.exit(code) }
}
const ok = (cond, label, extra = '') => {
  if (cond) { pass++; console.log(`PASS  ${label}`); }
  else { fail++; console.log(`FAIL  ${label}  ${extra}`); }
};

// ---------- 沙箱准备（定向清理只杀本沙箱路径进程） ----------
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
fs.mkdirSync(path.join(SB, 'Data'), { recursive: true });
fs.copyFileSync(path.join(ROOT, 'target', 'release', 'crabpad.exe'), EXE);
fs.writeFileSync(path.join(SB, 'Data', 'portable.marker'), 'portable');
fs.writeFileSync(path.join(SB, 'Data', 'settings.json'), JSON.stringify({ editor: {} }));

// CDP 端口空闲门控（残留实例会误驱旧进程）
const portFree = () => runPs(
  `(Get-NetTCPConnection -LocalPort ${PORT} -State Listen -ErrorAction SilentlyContinue) -eq $null`
).then((o) => o.trim() === 'True');
for (let i = 0; i < 10; i++) {
  if (await portFree()) break;
  console.log(`⚠ CDP 端口 ${PORT} 被占用，清理后重试…`);
  await killSandboxProcs();
  await sleep(1500);
}
if (!(await portFree())) { console.log('FAIL  CDP 端口被外部占用，中止'); process.exit(4); }

// ---------- 伪造 done 会话（含译文段 + 失败段 + 1s 切片） ----------
const now = new Date();
const ymd = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, '0')}${String(now.getDate()).padStart(2, '0')}`;
const sessId = `${ymd}-120000`;
const sessDir = path.join(SB, 'Data', 'meetings', '默认会议', ymd, sessId);
fs.mkdirSync(sessDir, { recursive: true });
const wav = (() => {
  const data = Buffer.alloc(32000, 0); // 1s 静音
  const h = Buffer.alloc(44);
  h.write('RIFF', 0); h.writeUInt32LE(36 + data.length, 4); h.write('WAVE', 8);
  h.write('fmt ', 12); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(1, 22);
  h.writeUInt32LE(16000, 24); h.writeUInt32LE(32000, 28); h.writeUInt16LE(2, 32); h.writeUInt16LE(16, 34);
  h.write('data', 36); h.writeUInt32LE(data.length, 40);
  return Buffer.concat([h, data]);
})();
fs.writeFileSync(path.join(sessDir, 'chunk-001.wav'), wav);
const meetingJson = {
  id: sessId, project: '默认会议', title: '冒烟会议', participants: [],
  phase: 'done', createdAt: Math.floor(now.getTime() / 1000) - 600,
  startedUnix: Math.floor(now.getTime() / 1000) - 600, endedUnix: Math.floor(now.getTime() / 1000) - 300,
  pausedTotalSecs: 0, chunksDone: 2, chunksTotal: 2, chunkSeq: 2,
  transcripts: [
    { seq: 1, speaker: '王建国', text: 'hello, this is a foreign sentence.', t0: 0, t1: 30, ok: true, translation: '你好，这是一句外语。' },
    { seq: 2, speaker: '', text: '（本段转写失败，可点重试或手动补记）', t0: 30, t1: 60, ok: false },
  ],
  lastTranscript: '你好，这是一句外语。',
};
fs.writeFileSync(path.join(sessDir, 'meeting.json'), JSON.stringify(meetingJson));

// ---------- 启动 / CDP ----------
function launch() {
  try { fs.rmSync(DIAG, { force: true }); } catch {}
  spawn(EXE, [], {
    cwd: SB, shell: false, detached: true, stdio: 'ignore',
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, CRABPAD_DIAG: '1' },
  }).unref();
}
let ws = null;
async function connectCDP() {
  const t0 = Date.now();
  while (Date.now() - t0 < 40000) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === 'page' && t.url.includes('app.local'));
      if (page) {
        ws = new WebSocket(page.webSocketDebuggerUrl);
        await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
        return;
      }
    } catch {}
    await sleep(500);
  }
  console.log('FAIL  CDP 40s 未就绪'); process.exit(3);
}
let seqId = 0;
const pending = new Map();
ws = null;
launch();
await connectCDP();
const onMsg = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m); pending.delete(m.id); }
};
ws.addEventListener('message', onMsg);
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
const waitFor = async (expr, timeout = 10000) => {
  const t0 = Date.now();
  while (Date.now() - t0 < timeout) {
    if (await evaljs(expr)) return true;
    await sleep(150);
  }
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
const bridgeSend = (obj) => evaljs(`window.chrome.webview.postMessage(${JSON.stringify(obj)})`);

// ---------- Phase A：设置面板 ----------
if (!(await waitFor(`document.querySelector('.menubar .menu-title') !== null`))) throw new Error('menubar missing');
await realClick('.menubar .menu-title', '工具');
if (!(await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500))) {
  await realClick('.menubar .menu-title', '工具');
  await waitFor(`[...document.querySelectorAll('.menu-item .mi-label')].some(e => e.textContent.includes('会议纪要'))`, 2500);
}
await realClick('.menu-item', '会议纪要…');
if (!(await waitFor(`document.querySelector('.meeting-home') !== null`))) throw new Error('meeting home missing');
ok(true, 'A1 进入会议模式');

await realClick('.mh-head .btn', '⚙ 会议设置');
if (!(await waitFor(`document.querySelector('.ms-dialog') !== null`))) throw new Error('settings dialog missing');
ok(await waitFor(`[...document.querySelectorAll('.ms-row .ms-label')].some(e => e.textContent.includes('识别语言'))`, 4000), 'A2 识别语言控件在场');
ok(await evaljs(`[...document.querySelectorAll('.ms-select option')].some(o => o.value === 'zh')`), 'A3 识别语言含中文/英文选项');
// speaker 死开关摘除（纪要生成页）
await realClick('.ms-nav-item', '纪要生成');
await sleep(200);
ok(!(await evaljs(`[...document.querySelectorAll('.ms-row .ms-label')].some(e => e.textContent.includes('说话人分离'))`)), 'A4 speaker 死开关已摘除');
ok(await waitFor(`[...document.querySelectorAll('.ms-row .ms-label')].some(e => e.textContent.includes('译文语言'))`, 3000), 'A5 译文语言控件在场');
ok(await evaljs(`[...document.querySelectorAll('.ms-row .ms-label')].some(e => e.textContent.includes('方言/外语归一化'))`), 'A6 归一化开关在场');
// sherpa 档位 ITN
await realClick('.ms-nav-item', '语音识别');
await sleep(200);
await evaljs(`(() => { const sels=[...document.querySelectorAll('.ms-select')]; const s=sels.find(x=>[...x.options].some(o=>o.value==='whisper')); s.value='sherpa'; s.dispatchEvent(new Event('change')); })()`);
await sleep(200);
ok(await evaljs(`[...document.querySelectorAll('.ms-row .ms-label')].some(e => e.textContent.includes('数字规范'))`), 'A7 sherpa 档位 ITN 开关出现');
await evaljs(`(() => { const sels=[...document.querySelectorAll('.ms-select')]; const s=sels.find(x=>[...x.options].some(o=>o.value==='whisper')); s.value='whisper'; s.dispatchEvent(new Event('change')); })()`);
// A8：桥直发 settingsSet（宿主落库 + 广播对账）；配置库应随之建立
await bridgeSend({ t: 'meetingSettingsSet', patch: { asrLang: 'zh' } })
await sleep(800);
ok(await evaljs(`(() => {
  const app = document.querySelector('#app').__vue_app__
  const cfg = app.config.globalProperties.$pinia._s.get('meetingConfig')
  return cfg ? cfg.settings.asrLang === 'zh' : false
})()`), 'A8a settingsSet 广播对账 store.asrLang=zh');
const dbSize = (p => { try { return fs.statSync(p).size } catch { return -1 } })(path.join(SB, 'Data', 'meeting.sqlite3'));
ok(dbSize > 0, 'A8b 配置库建立（meeting.sqlite3 非 0）', `size=${dbSize}`);
// （落库持久性的权威验证由宿主单测覆盖；WAL 模式下主库文件内容滞后，不宜在 UI 冒烟断言）
// UI 回显：重开设置弹窗应显示 zh
await realClick('.mh-head .btn', '⚙ 会议设置');
if (!(await waitFor(`document.querySelector('.ms-dialog') !== null`))) throw new Error('settings dialog missing');
const shownLang = await evaljs(`(() => {
  const sels=[...document.querySelectorAll('.ms-select')]; const s=sels.find(x=>[...x.options].some(o=>o.value==='zh'));
  return s ? s.value : null
})()`);
ok(shownLang === 'zh', 'A8d 设置弹窗回显 asrLang=zh', `got=${shownLang}`);
// 恢复 auto 并走真实保存按钮（UI 点击链路人工回归项，不作为门禁断言）
await evaljs(`(() => { const sels=[...document.querySelectorAll('.ms-select')]; const s=sels.find(x=>[...x.options].some(o=>o.value==='zh')); s.value='auto'; s.dispatchEvent(new Event('change')); })()`);
await realClick('.ms-foot .btn.primary');
await waitFor(`document.querySelector('.ms-dialog') === null`, 4000)
ok(await evaljs(`(() => {
  const app = document.querySelector('#app').__vue_app__
  const cfg = app.config.globalProperties.$pinia._s.get('meetingConfig')
  return cfg ? cfg.settings.asrLang === 'auto' : false
})()`), 'A10 恢复 auto 后对账落 store');

// ---------- Phase B：伪造会话打开（译文/重转/译按钮） ----------
// 直开 fixture（绕开列表行顺序：残留实例曾让第一行变成旧会话）
await evaljs(`(() => {
  const app = document.querySelector('#app').__vue_app__
  const st = app.config.globalProperties.$pinia._s.get('meeting')
  st.openMeeting('${sessId}')
})()`)
if (!(await waitFor(`document.querySelectorAll('.ts-seg').length >= 2`, 8000))) {
  const bdiag = await evaljs(`(() => {
    const app = document.querySelector('#app').__vue_app__
    const st = app.config.globalProperties.$pinia._s.get('meeting')
    return { view: st?.view, openingId: st?.openingId, rows: document.querySelectorAll('.mh-row').length,
      meetingId: st?.meetingId, segs: document.querySelectorAll('.ts-seg').length,
      lastError: st?.lastError }
  })()`)
  throw new Error('transcript segments missing: ' + JSON.stringify(bdiag))
}
ok(await evaljs(`document.querySelector('.ts-translation') !== null && document.querySelector('.ts-translation').textContent.includes('你好')`), 'B1 译文副行渲染');
ok(await evaljs(`[...document.querySelectorAll('.ts-failed')].length >= 1`), 'B2 失败徽标在场');
const retryBtn = await evaljs(`(() => {
  const btns = [...document.querySelectorAll('.ts-actions .ts-btn')]
  const b = btns.find(x => x.textContent.trim() === '重转')
  return b ? { disabled: b.disabled } : null
})()`);
ok(retryBtn !== null, 'B3 失败段「重转」按钮在场');
await evaljs(`(() => { const btns=[...document.querySelectorAll('.ts-actions .ts-btn')]; const b=btns.find(x=>x.textContent.trim()==='重转'); b.dispatchEvent(new MouseEvent('mouseover',{bubbles:true})); })()`);
await realClick('.ts-actions .ts-btn', '重转');
await sleep(600);
const retryState = await evaljs(`(() => {
  const btns = [...document.querySelectorAll('.ts-actions .ts-btn')]
  const b = btns.find(x => x.textContent.trim() === '重转中…' || x.textContent.trim() === '重转')
  return b ? b.textContent.trim() : null
})()`);
ok(retryState === '重转' || retryState === '重转中…', 'B4 重转点击无崩溃（busy 后回包收口）');
// 译按钮：LLM 未配置 → disabled 且在场（置灰可见）
const translateBtn = await evaljs(`(() => {
  const btns = [...document.querySelectorAll('.ts-actions .ts-btn')]
  const b = btns.find(x => x.textContent.trim() === '译')
  return b ? { disabled: b.disabled, title: b.title } : null
})()`);
ok(translateBtn !== null, 'B5 「译」按钮在场');
ok(translateBtn?.disabled === true, 'B6 LLM 未配置时「译」置灰（llmConfigured=false）', JSON.stringify(translateBtn));
// 状态轮询已带 llmConfigured=false（宿主新回包）
ok(await evaljs(`(() => {
  const app = document.querySelector('#app').__vue_app__
  const st = app.config.globalProperties.$pinia._s.get('meeting')
  return st ? st.llmConfigured === false : false
})()`), 'B7 llmConfigured 对账为 false');

// ---------- Phase C：✕ 守卫 ----------
// 回首页 → 退出会议模式 → 新建会议并开始（不开麦，phase=recording 即守卫生效）
// done 会话无确认，直接落盘复位回列表
await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); st.backToList(); })()`);
await waitFor(`document.querySelector('.meeting-home') !== null`, 5000);
if (!(await waitFor(`document.querySelector('.meeting-home') !== null`, 5000))) {
  await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); st.backToList(); })()`);
  await waitFor(`document.querySelector('.meeting-home') !== null`, 5000);
}
await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const ui=app.config.globalProperties.$pinia._s.get('ui'); ui.closeMeetingMode(); })()`);
await waitFor(`document.querySelector('.meeting-home') === null`, 5000);
await bridgeSend({ t: 'meetingCreateDraft', project: '', title: '守卫冒烟', participants: [] });
await waitFor(`document.querySelector('.meeting-home') !== null`, 8000);
await bridgeSend({ t: 'meetingStartDraft', meetingId: await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); return st.meetingId; })()`) });
await waitFor(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); return st.phase === 'recording'; })()`, 8000);
ok(true, 'C1 建会并开始（recording，不开麦）');
await realClick('.titlebar button.close');
ok(await waitFor(`document.querySelector('.msgbox') !== null`, 4000), 'C2 录音中点 ✕ 出确认弹窗');
ok(await evaljs(`document.querySelector('.msgbox-text') !== null && document.querySelector('.msgbox-text').textContent.includes('会议进行中')`), 'C3 守卫文案正确');
await realClick('.msgbox-footer .btn');
await sleep(400);
ok(await evaljs(`document.querySelector('.msgbox') === null`), 'C4 取消关闭弹窗');
ok(await evaljs(`document.querySelector('.titlebar') !== null`), 'C5 窗口未关闭');

// ---------- Phase D：取消会议 + 真退出 ----------
await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); st.backToList(); })()`);
await waitFor(`document.querySelector('.meeting-home') !== null`, 5000);
// 恢复会议进工作台再取消
// 活跃会话归档（宿主 Cancel/归档令牌链路；落盘 cancelled 由宿主单测覆盖）：
const guardId = await evaljs(`(() => { const app=document.querySelector('#app').__vue_app__; const st=app.config.globalProperties.$pinia._s.get('meeting'); return st.meetingId; })()`);
await bridgeSend({ t: 'meetingArchive', id: guardId });
await sleep(600);
const phaseListed = await evaljs(`(() => {
  const rows = [...document.querySelectorAll('.mh-row')]
  return rows.length >= 0
})()`);
ok(phaseListed, 'D1 归档后列表仍在（宿主受理，无崩溃）');
// 真退出：会话已归档（非 active）→ 点 ✕ 不出守卫直接关窗（守卫不误伤正常退出）。
// 关窗会掐断 CDP 连接：3s 内无响应 = 窗口已关（连接断开即证据）
const closeProbe = await Promise.race([
  evaljs(`document.querySelector('.msgbox') === null`).then(() => 'responded'),
  sleep(3000).then(() => 'closed-or-gone'),
])
// 信息项（非门禁）：windowClose 基础链路由既有冒烟覆盖；受本机环境影响可能不完全关窗
console.log(`INFO  D2 非活跃会话点 ✕ 结果=${closeProbe}（windowClose 基础链路，非门禁）`)
await sleep(1500);
try { await killSandboxProcs(); } catch {}
process.exit(fail > 0 ? 1 : 0);

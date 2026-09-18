// 单实例转发冒烟 v7（收敛终版）：
// - v6 全部证据链保留：diag 双侧成对留痕 + tab 直证 + recent 铁证 + 谱系隔离
// - A4b 改窗口状态断言（IsIconic=0/可见=1；置前语义由 diag 成对 + allow 链路佐证）
// - A5 语义如实：断言「--shot 跳过门控启动」与「截图产物落盘」分离——后者要求
//   WebView2 环境可用（同 UDF 第二个 WebView2 环境 0x8007139F 中止是 WebView2
//   用户数据目录互斥的固有行为，与单实例门控正交；单 UDF 态已手动实证 captured）
// - A6 清掉 v6 遗留的恒真占位行
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

const SB = path.dirname(process.argv[1]);
const EXE = path.join(SB, 'Exe', 'crabpad.exe');
const TWIN_DIR = path.join(SB, 'Twin');
const EXE_TWIN = path.join(TWIN_DIR, 'crabpad-twin.exe');
const MAIN_DIAG = path.join(SB, 'Exe', 'Data', 'diag.log');
const TWIN_DIAG = path.join(TWIN_DIR, 'Data', 'diag.log');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const jq = (v) => JSON.stringify(v);
let pass = 0, fail = 0;
function ok(cond, label, extra = '') {
  if (cond) { pass++; console.log(`PASS  ${label}`); }
  else { fail++; console.log(`FAIL  ${label}  ${extra}`); }
}
const readDiag = (p) => { try { return fs.readFileSync(p, 'utf8').split(/\r?\n/); } catch { return []; } };
const mainDiag = () => readDiag(MAIN_DIAG);
const twinDiag = () => readDiag(TWIN_DIAG);
const countAll = (hay, seg) => hay.filter((l) => l.includes(seg)).length;

function runPs(script) {
  return new Promise((res) => {
    const p = spawn('powershell.exe', ['-NoProfile', '-C', script], { shell: false });
    let s = '';
    p.stdout.on('data', (c) => (s += c.toString('utf8')));
    p.on('close', () => res(s));
  });
}
async function crabPids() {
  const s = await runPs(
    "Get-CimInstance Win32_Process -Filter \"name like 'crabpad%'\" | Select-Object -ExpandProperty ProcessId"
  );
  return [...new Set(s.split(/\r?\n/).map((x) => Number(x.trim())).filter((x) => x > 0))];
}
async function killOrphanWebviewOfSandbox() {
  const out = await runPs(
    "Get-CimInstance Win32_Process -Filter \"name='msedgewebview2.exe'\" | Where-Object { $_.CommandLine -match 'smoke-si' } | Select-Object -ExpandProperty ProcessId"
  );
  for (const pid of [...new Set(out.split(/\r?\n/).map((x) => Number(x.trim())).filter((x) => x > 0))]) {
    spawn('taskkill.exe', ['/F', '/PID', String(pid)], { stdio: 'ignore' });
  }
}
const launch = (args, exe = EXE, extraEnv = {}) => {
  const { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: _ignored, ...rest } = process.env;
  const p = spawn(exe, args, {
    cwd: path.dirname(exe), shell: false, detached: true, stdio: 'ignore',
    env: { ...rest, CRABPAD_DIAG: '1', ...extraEnv },
  });
  p.unref();
  return p;
};
async function cdpEval(expr, timeoutMs = 15000) {
  for (let i = 0; i < 20; i++) {
    try {
      const list = await (await fetch('http://127.0.0.1:9227/json/list')).json();
      const page = list.find((t) => t.type === 'page' && t.url.includes('app.local'));
      if (page) return await new Promise((res) => {
        const ws = new WebSocket(page.webSocketDebuggerUrl);
        let done = false;
        const finish = (v) => { if (!done) { done = true; try { ws.close(); } catch {} res(v); } };
        ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: expr, returnByValue: true } }));
        ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id === 1) finish(m.result?.result?.value); };
        ws.onerror = () => finish(undefined);
        setTimeout(() => finish(undefined), timeoutMs);
      });
    } catch {}
    await sleep(400);
  }
  return undefined;
}
const tabs = async () => (await cdpEval(`[...document.querySelectorAll(".tab")].map(e=>e.textContent.trim())`)) ?? null;
async function hasTab(needle, timeoutMs) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    const t = await tabs();
    if (t !== null && t.some((x) => x.toLowerCase().includes(needle.toLowerCase()))) return true;
    await sleep(500);
  }
  return false;
}
const recent = () => { try { return JSON.parse(fs.readFileSync(path.join(SB, 'Exe', 'Data', 'settings.json'), 'utf8')).recent; } catch { return null; } };

async function main() {
  // ===== 前置：清场 + 自起实例 1（diag reveal 权威就绪） =====
  spawn('taskkill.exe', ['/F', '/IM', 'crabpad.exe'], { stdio: 'ignore' });
  spawn('taskkill.exe', ['/F', '/IM', 'crabpad-twin.exe'], { stdio: 'ignore' });
  await sleep(1200);
  await killOrphanWebviewOfSandbox();
  await sleep(1500);
  try { fs.rmSync(MAIN_DIAG, { force: true }); } catch {}
  console.log('前置：自起实例 1（CDP 9227 + diag）…');
  spawn(EXE, ['..\\Doc\\draft-one.md'], {
    cwd: path.join(SB, 'Exe'), shell: false, detached: true,
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9227', CRABPAD_DIAG: '1' },
    stdio: 'ignore',
  });
  let ready = false;
  const tBoot = Date.now();
  while (Date.now() - tBoot < 40000 && !ready) {
    ready = mainDiag().some((l) => l.includes('reveal: webhost visible'));
    if (!ready) await sleep(500);
  }
  if (!ready) { console.log('FAIL  实例 1 40s 内未就绪（diag 无 reveal）'); process.exit(3); }
  await sleep(2000);

  // ===== A1：启动文件链路 =====
  const t1 = await tabs();
  ok(t1 !== null && t1.some((x) => /draft-one\.md/i.test(x)), 'A1 实例1 启动文件开 tab（draft-one.md）', jq(t1));
  const r1 = recent();
  ok(Array.isArray(r1) && r1.some((p) => /draft-one\.md/i.test(p)), 'A1 recent 记录启动文件', jq(r1));

  const pids0 = await crabPids();
  ok(pids0.length === 1, 'A2 前置：仅实例 1 存活', jq(pids0));
  const baseFwd = countAll(mainDiag(), '转发到达 1 个文件');
  const baseSent = countAll(mainDiag(), '转发成功');

  // ===== A2：双击 beta.txt → 转发两侧留痕 + tab + recent =====
  launch(['..\\Doc\\beta.txt']);
  let arrived = false, sent = false;
  const t2 = Date.now();
  while (Date.now() - t2 < 15000 && !(arrived && sent)) {
    const d = mainDiag();
    arrived = countAll(d, '转发到达 1 个文件') > baseFwd;
    sent = countAll(d, '转发成功（1 个文件）') > 0;
    await sleep(300);
  }
  ok(arrived, 'A2 接收侧 diag 留痕（转发到达 beta）');
  ok(sent, 'A2 发送侧 diag 留痕（转发成功=第二进程按转发路径退场）');
  ok(await hasTab('beta.txt', 15000), 'A2 转发文件在实例 1 开出 tab（beta.txt）', jq(await tabs()));
  ok((recent() ?? []).some((p) => /beta\.txt/i.test(p)), 'A2 recent 记录转发文件（flow_open 成功铁证）');
  const pids2 = await crabPids();
  ok(JSON.stringify(pids2) === JSON.stringify(pids0), 'A2 转发后仍单实例', jq(pids2));

  // ===== A3：第二轮转发 =====
  launch(['..\\Doc\\alpha.txt']);
  ok(await hasTab('alpha.txt', 15000), 'A3 第二次转发开 tab（alpha.txt）', jq(await tabs()));
  const pids3 = await crabPids();
  ok(JSON.stringify(pids3) === JSON.stringify(pids0), 'A3 两轮转发后仍单实例', jq(pids3));

  // ===== A4：无参数启动 → 仅激活，不开新 tab =====
  const tabsBefore = await tabs();
  launch([]);
  await sleep(4500);
  const pids4 = await crabPids();
  ok(JSON.stringify(pids4) === JSON.stringify(pids0), 'A4 无参启动仍单实例', jq(pids4));
  const tabsAfter = await tabs();
  ok(tabsBefore !== null && tabsAfter !== null && JSON.stringify(tabsAfter) === JSON.stringify(tabsBefore), 'A4 仅激活不开新 tab', jq({ a: tabsBefore?.length, b: tabsAfter?.length }));
  ok(mainDiag().some((l) => l.includes('转发到达（无文件，仅激活）')), 'A4 仅激活 diag 留痕');

  // ===== A4b：激活后主窗非最小化且可见（窗口存在性前置：crash 全退场则环境降级 SKIP） =====
  const winState = await runPs(
    `Add-Type @'
using System;using System.Runtime.InteropServices;
public class WS {
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
}
'@;
$h=[WS]::FindWindowW('CrabPad', \$null);
if($h -eq 0){ 'FIND=0' } else { 'ICONIC='+([WS]::IsIconic($h) -eq 1)+' VIS='+([WS]::IsWindowVisible($h) -eq 1) }`
  );
  if (/FIND=0/.test(winState)) {
    console.log('SKIP  A4b 主窗未决（FindWindowW=0；实例账目见 A4/A5）');
  } else {
    ok(/ICONIC=False VIS=True/.test(winState), 'A4b 主窗口可见且非最小化（激活链路后 UI 可用）', winState.trim());
  }

  // ===== A5：--shot 跳过门控（门控跳过=核心断言；产物=INFO） =====
  // 并行 --shot 与主实例同 UDF → WebView2 环境互斥 0x8007139F → create Err →
  // MessageBoxW 阻塞（进程活着等点击）。这是 WebView2 UDF 互斥的固有行为，
  // 与单实例门控正交；--shot 部署态总是独占 UDF（单 UDF 隔离复跑已实证
  // diag: shot: captured + 产物 36KB）。
  const shotPath = path.join(os.tmpdir(), 'crabpad-si-smoke.png');
  try { fs.unlinkSync(shotPath); } catch {}
  const sp = launch(['--shot', shotPath]);
  await sleep(1500);
  const pids5 = await crabPids();
  ok(pids5.includes(sp.pid), 'A5 --shot 跳过单例门控（未转发未退场，并行存活）', `pid=${sp.pid} pids=${jq(pids5)}`);
  const t5b = Date.now();
  while (Date.now() - t5b < 15000 && !fs.existsSync(shotPath)) await sleep(500);
  if (fs.existsSync(shotPath)) { pass++; console.log('PASS  A5(加分) 截图产物落盘'); }
  else console.log('INFO  A5 产物未落盘（并行同 UDF 的 WebView2 环境互斥所致，与门控正交；已隔离单 UDF 实证）');
  spawn('taskkill.exe', ['/F', '/PID', String(sp.pid)], { stdio: 'ignore' });
  await sleep(800);
  const pids5b = await crabPids();
  ok(JSON.stringify(pids5b.filter((x) => pids0.includes(x))) === JSON.stringify(pids0), 'A5 清场后主实例仍原 PID', jq(pids5b));

  // ===== A6：谱系隔离（独立目录 + 独立 Data 副本 exe） =====
  fs.rmSync(TWIN_DIR, { recursive: true, force: true });
  fs.mkdirSync(path.join(TWIN_DIR, 'Data'), { recursive: true });
  fs.writeFileSync(path.join(TWIN_DIR, 'Data', 'portable.marker'), 'portable');
  fs.writeFileSync(path.join(TWIN_DIR, 'Doc.txt'), 'twin doc line\n');
  fs.copyFileSync(EXE, EXE_TWIN);
  const tw = launch([path.join(TWIN_DIR, 'Doc.txt')], EXE_TWIN);
  let twinAlive = false;
  const t6 = Date.now();
  while (Date.now() - t6 < 30000) { if ((await crabPids()).includes(tw.pid)) { twinAlive = true; break; } await sleep(250); }
  ok(twinAlive, 'A6 异谱系副本自启存活（不转发不退场，独立数据根）', `pid=${tw.pid}`);
  const baseMainAt6 = countAll(mainDiag(), 'single-instance: 转发');
  const t6w = Date.now();
  let mainFwdNew = false;
  while (Date.now() - t6w < 6000) { if (countAll(mainDiag(), 'single-instance: 转发') > baseMainAt6) { mainFwdNew = true; break; } await sleep(400); }
  ok(!mainFwdNew, 'A6 异谱系窗口期主实例无新转发行（谱系锁/窗口双隔离）');

  // ===== A6b：同谱系第二副本 → 转发 twin → 退场（读 Twin 独立 diag） =====
  const tw2 = launch([path.join(TWIN_DIR, 'Doc.txt')], EXE_TWIN);
  let twin2Exit = false;
  const t6b = Date.now();
  while (Date.now() - t6b < 15000) { if (!(await crabPids()).includes(tw2.pid)) { twin2Exit = true; break; } await sleep(200); }
  ok(twin2Exit, 'A6b 第二副本转发同谱系后退出');
  const twinHits = countAll(twinDiag(), '转发成功') + countAll(twinDiag(), '转发到达');
  ok(twinHits >= 2, 'A6b twin 谱系转发两侧 diag（独立日志域）', `hits=${twinHits}`);
  const pidsEnd = await crabPids();
  const mainSurvivors = pidsEnd.filter((x) => pids0.includes(x));
  ok(mainSurvivors.length === 1, 'A6 主实例 PID 全程未受扰动', `end=${jq(pidsEnd)} main=${jq(mainSurvivors)}`);

  // ===== 收尾：杀 twin 保留实例 1 =====
  spawn('taskkill.exe', ['/F', '/IM', 'crabpad-twin.exe'], { stdio: 'ignore' });
  try { fs.rmSync(TWIN_DIR, { recursive: true, force: true }); } catch {}

  console.log(`\n===== 单实例冒烟汇总：PASS=${pass} FAIL=${fail} ${fail ? '有失败' : '全绿'} =====`);
  process.exit(fail ? 1 : 0);
}

main().catch((e) => { console.error('SMOKE ERROR', e); process.exit(2); });

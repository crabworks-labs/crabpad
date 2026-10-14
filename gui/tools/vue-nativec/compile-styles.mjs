// 阶段 A.1 CLI：把 styles.css + SFC <style> 编译成规则表，并出**覆盖率报告**。
//
// 关键收益：现行 sheet.rs 漏类名 = 静默无样式。本 CLI 的 `coverage.unmapped`
// 把「模板里用到、样式表里没有」的 class 显式列出来——漏项从静默变可枚举。
//
// 用法：node gui/tools/vue-nativec/compile-styles.mjs [repoRoot] [outJson]
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseCss, summarize } from './css.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(process.argv[2] || path.join(here, '..', '..', '..'));
const outJson = path.resolve(process.argv[3] || path.join(here, '..', '..', 'target', 'native-styles.json'));
const uiSrc = path.join(repoRoot, 'ui', 'src');

function walk(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

function styleBlocks(src) {
  const out = [];
  const re = /<style[^>]*>([\s\S]*?)<\/style>/g;
  let m;
  while ((m = re.exec(src))) out.push(m[1]);
  return out;
}

/** 静态 class 使用点：class="..."、:class="'a b'"、:class="{ 'a': x }" */
function usedClasses(src) {
  const set = new Set();
  const add = (s) => {
    for (const tok of s.split(/[\s]+/)) {
      if (!tok) continue;
      if (/[[\]{}()$?+*/\\]/.test(tok)) continue; // 动态拼接/表达式，静态不可判
      if (/^[A-Za-z_][\w-]*$/.test(tok)) set.add(tok);
    }
  };
  for (const m of src.matchAll(/\sclass="([^"]*)"/g)) add(m[1]);
  for (const m of src.matchAll(/\sclass='([^']*)'/g)) add(m[1]);
  for (const m of src.matchAll(/:class="([^"]*)"/g)) {
    const expr = m[1];
    for (const q of expr.matchAll(/'([^']*)'|"([^"]*)"/g)) {
      const v = q[1] ?? q[2] ?? '';
      // 对象键（'a': b）与字符串字面量都按 class 取，过短的键（如 'x'）交给静态判定
      add(v);
    }
  }
  return set;
}

if (!fs.existsSync(uiSrc)) {
  console.error(`找不到前端源码目录: ${uiSrc}`);
  process.exit(2);
}

const files = walk(uiSrc);
const cssFile = path.join(uiSrc, 'styles.css');
const sources = [];
if (fs.existsSync(cssFile)) sources.push({ file: 'ui/src/styles.css', css: fs.readFileSync(cssFile, 'utf8') });
for (const f of files.filter((f) => f.endsWith('.vue'))) {
  for (const [i, css] of styleBlocks(fs.readFileSync(f, 'utf8')).entries()) {
    sources.push({ file: `${path.relative(repoRoot, f).replace(/\\/g, '/')}#style${i}`, css });
  }
}

const rules = [];
const atRules = [];
for (const s of sources) {
  const r = parseCss(s.css);
  for (const rule of r.rules) rules.push({ ...rule, src: s.file });
  for (const a of r.atRules) atRules.push({ ...a, src: s.file });
}

const stats = summarize({ rules, atRules });
const declared = new Set(stats.classes.map(([c]) => c));
const used = new Set();
for (const f of files.filter((f) => /\.(vue|ts)$/.test(f))) {
  for (const c of usedClasses(fs.readFileSync(f, 'utf8'))) used.add(c);
}
const unmapped = [...used].filter((c) => !declared.has(c)).sort();
const unusedDeclared = [...declared].filter((c) => !used.has(c)).sort();

const report = {
  generatedAt: new Date().toISOString(),
  sources: sources.map((s) => s.file),
  rules,
  atRules,
  stats: { rules: stats.rules, atRules: stats.atRules, mediaScoped: stats.mediaScoped, classes: stats.classes.length, props: stats.props.length },
  coverage: {
    usedClasses: used.size,
    declaredClasses: declared.size,
    unmapped,
    unusedDeclared,
  },
};
fs.mkdirSync(path.dirname(outJson), { recursive: true });
fs.writeFileSync(outJson, JSON.stringify(report, null, 1), 'utf8');

console.log(`vue-nativec A.1 · 规则表`);
console.log(`  源文件      ${sources.length}（styles.css + SFC <style>）`);
console.log(`  规则        ${stats.rules}（其中条件规则 ${stats.mediaScoped}）`);
console.log(`  at 规则     ${stats.atRules}  ${[...new Set(atRules.map((a) => a.name))].join(' ')}`);
console.log(`  声明 class  ${declared.size}   模板用 class ${used.size}`);
console.log(`  属性分布    ${stats.props.slice(0, 12).map(([p, n]) => `${p}×${n}`).join(' ')}`);
console.log(`  ⚠ 未映射    ${unmapped.length}  ${unmapped.slice(0, 40).join(' ')}${unmapped.length > 40 ? ' …' : ''}`);
console.log(`  · 仅声明未用 ${unusedDeclared.length}  ${unusedDeclared.slice(0, 20).join(' ')}${unusedDeclared.length > 20 ? ' …' : ''}`);
console.log(`  产物        ${outJson}`);

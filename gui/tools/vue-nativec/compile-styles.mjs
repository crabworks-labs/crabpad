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

// ---- 编译产物 ②：Rust 侧消费的规则表（TSV，零依赖、确定性）----
// 行 = [specificity, chain, prop, value, prop, value, ...].join('\t')
// chain 每段 `comb,tag,id,class1 class2`，段间 `|`；comb: ''|d(后代)|c(>)|a(+)|s(~)
// 选 TSV 而非 JSON 的理由：gui-poc 无 serde，新增依赖需先确认；编译产物本就该是
// 「直接可用的表」而不是配置文件。
const TBL = path.join(here, '..', '..', 'src', 'vline', 'native-styles.tbl');
const combCode = { '': '', ' ': 'd', '>': 'c', '+': 'a', '~': 's' };
const clean = (s) => String(s).replace(/[\t\r\n]+/g, ' ').trim();
function specOf(chain) {
  let ids = 0;
  let clss = 0;
  let tags = 0;
  for (const c of chain) {
    if (c.id) ids += 1;
    clss += c.classes.length;
    if (c.tag) tags += 1;
  }
  return ids * 1_000_000 + clss * 1_000 + tags;
}
// 段字段：comb,tag,id,classes,pseudos,pseudoElements,attrs
// 必须带 attrs：主题是**属性选择器**（`:root[data-theme='dark']`）——
// 不编码属性，三座主题块会全部塌成同一个 `,,,,:root,`，深浅绿互相覆盖（A.1 缺陷）。
// attrs 内的 `,` 转义为 %2C，避免与字段分隔符冲突。
const attrCode = (a) => clean(a).replace(/,/g, '%2C');
function chainCode(chain) {
  return chain
    .map(
      (c) =>
        `${combCode[c.combinator] ?? 'd'},${c.tag || ''},${c.id || ''},${c.classes.join(' ')},` +
        `${(c.pseudos || []).join(' ')},${(c.pseudoElements || []).join(' ')},` +
        `${(c.attrs || []).map(attrCode).join(' ')}`,
    )
    .join('|');
}
const lines = [
  '# native-styles.tbl — 由 gui/tools/vue-nativec/compile-styles.mjs 生成，请勿手改',
  `# 源: ${report.sources.join(', ')}`,
  '# 行: specificity \\t chain \\t prop \\t value \\t ...',
  '# chain 段: comb,tag,id,classes,pseudos,pseudoElements,attrs（comb: ""|d|c|a|s）；段间 |',
  '# 值可能是 var(--x) / calc() / clamp()：消费方须先按主题解 :root 变量再求值',
];
let tblRules = 0;
for (const r of rules) {
  // 媒体条件规则跳过：原生框架无媒体查询语义（记录在 JSON 报告里）
  if (r.media) continue;
  const decls = [];
  for (const d of r.decls) {
    decls.push(clean(d.prop), clean(d.value));
  }
  if (!decls.length) continue;
  lines.push([specOf(r.chain), chainCode(r.chain), ...decls].join('\t'));
  tblRules += 1;
}
fs.writeFileSync(TBL, lines.join('\n') + '\n', 'utf8');

console.log(`vue-nativec A.1 · 规则表`);
console.log(`  源文件      ${sources.length}（styles.css + SFC <style>）`);
console.log(`  规则        ${stats.rules}（其中条件规则 ${stats.mediaScoped}）`);
console.log(`  at 规则     ${stats.atRules}  ${[...new Set(atRules.map((a) => a.name))].join(' ')}`);
console.log(`  声明 class  ${declared.size}   模板用 class ${used.size}`);
console.log(`  属性分布    ${stats.props.slice(0, 12).map(([p, n]) => `${p}×${n}`).join(' ')}`);
console.log(`  ⚠ 未映射    ${unmapped.length}  ${unmapped.slice(0, 40).join(' ')}${unmapped.length > 40 ? ' …' : ''}`);
console.log(`  · 仅声明未用 ${unusedDeclared.length}  ${unusedDeclared.slice(0, 20).join(' ')}${unusedDeclared.length > 20 ? ' …' : ''}`);
console.log(`  规则表      ${tblRules} 条（跳过媒体条件规则）→ ${TBL}`);
console.log(`  产物        ${outJson}`);

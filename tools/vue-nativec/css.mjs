// Vue → 原生 IR 编译器 · 阶段 A.1：CSS 解析
//
// 存在理由：现行 `sheet.rs` 是**按 class 名手写查表的类型化注册表，不是 CSS 解析器**。
// 任何未注册的 class 会静默无样式——R1-F / R3-B / R4 三轮布局缺口全部同一个根因。
// 本模块把 styles.css / SFC `<style>` 真正解析成「选择器 + 声明」规则表，
// 让漏项从「运行期静默错」变成「编译期可枚举」。
//
// 覆盖子集：注释、`,` 选择器列表、tag/#id/.class/[attr]/:pseudo/::element、
// 后代与 `>`/`+`/`~` 组合、自定义属性 `--x`、`!important`、
// `@media`/`@supports`（递归展开并记录条件）、其余 at 规则记录并跳过。

/** 去注释与字符串干扰（字符串原样保留，避免值里的 `/*` 误判） */
export function stripComments(src) {
  let out = '';
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === '/' && src[i + 1] === '*') {
      const end = src.indexOf('*/', i + 2);
      i = end < 0 ? src.length : end + 1;
      out += ' ';
    } else if (c === '"' || c === "'") {
      let j = i + 1;
      while (j < src.length && src[j] !== c) {
        if (src[j] === '\\') j++;
        j++;
      }
      out += src.slice(i, j + 1);
      i = j;
    } else {
      out += c;
    }
  }
  return out;
}

/** 按分隔符在「括号/引号深度 0」处切分（`rgb(1,2,3)`、`:not(.a,.b)` 不被切） */
export function splitTop(str, sep) {
  const parts = [];
  let depth = 0;
  let quote = '';
  let cur = '';
  for (let i = 0; i < str.length; i++) {
    const c = str[i];
    if (quote) {
      cur += c;
      if (c === '\\') {
        cur += str[++i] ?? '';
      } else if (c === quote) {
        quote = '';
      }
      continue;
    }
    if (c === '"' || c === "'") {
      quote = c;
      cur += c;
      continue;
    }
    if (c === '(' || c === '[') depth++;
    if (c === ')' || c === ']') depth--;
    if (c === sep && depth === 0) {
      parts.push(cur);
      cur = '';
      continue;
    }
    cur += c;
  }
  parts.push(cur);
  return parts;
}

/** 找与 open 处 `{` 配对的 `}` */
function matchBrace(s, open) {
  let depth = 0;
  for (let i = open; i < s.length; i++) {
    if (s[i] === '{') depth++;
    else if (s[i] === '}') {
      depth--;
      if (depth === 0) return i;
    }
  }
  return s.length;
}

/** 声明块 → [{prop, value, important}]（保序、保重复——层叠由使用方按序应用） */
export function parseDecls(body) {
  const out = [];
  for (const chunk of splitTop(body, ';')) {
    const t = chunk.trim();
    if (!t) continue;
    const k = t.indexOf(':');
    if (k <= 0) continue;
    const prop = t.slice(0, k).trim().toLowerCase();
    let value = t.slice(k + 1).trim();
    let important = false;
    const m = /!\s*important\s*$/i.exec(value);
    if (m) {
      important = true;
      value = value.slice(0, m.index).trim();
    }
    if (prop) out.push({ prop, value, important });
  }
  return out;
}

/**
 * 单个选择器（不含 `,`）→ 组合链：
 * `[{combinator:' ', tag:'div', id:'x', classes:['a'], attrs:['data-k'], pseudos:[':hover'], pseudoElements:['::before']}]`
 * 首段的 `combinator` 恒为 `''`（表示「从右往左的锚点起点」由使用方决定）。
 */
export function parseSelector(sel) {
  const s = sel.trim().replace(/\s+/g, ' ');
  // 先按组合符切段（保留组合符）
  const segs = [];
  let buf = '';
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (c === ' ' || c === '>' || c === '+' || c === '~') {
      if (buf) {
        segs.push({ combinator: '', raw: buf });
        buf = '';
      }
      let comb = c;
      i++;
      while (i < s.length && s[i] === ' ') i++;
      if (comb === ' ') comb = ' ';
      segs.push({ combinator: comb, raw: '' });
      continue;
    }
    buf += c;
    i++;
  }
  if (buf) segs.push({ combinator: '', raw: buf });
  // 合并：组合符段与其后的选择器段配对
  const chain = [];
  let pending = '';
  for (const seg of segs) {
    if (seg.raw === '' && (seg.combinator === ' ' || seg.combinator === '>' || seg.combinator === '+' || seg.combinator === '~')) {
      pending = seg.combinator;
      continue;
    }
    chain.push(parseCompound(seg.raw, chain.length === 0 ? '' : pending || ' '));
    pending = '';
  }
  return chain.filter(Boolean);
}

function parseCompound(raw, combinator) {
  const out = { combinator, tag: '', id: '', classes: [], attrs: [], pseudos: [], pseudoElements: [] };
  let i = 0;
  const isIdent = (c) => /[A-Za-z0-9_\-\u00a0-\uffff]/.test(c);
  while (i < raw.length) {
    const c = raw[i];
    if (c === '*') {
      i++;
    } else if (c === '.') {
      let j = i + 1;
      while (j < raw.length && isIdent(raw[j])) j++;
      out.classes.push(raw.slice(i + 1, j));
      i = j;
    } else if (c === '#') {
      let j = i + 1;
      while (j < raw.length && isIdent(raw[j])) j++;
      out.id = raw.slice(i + 1, j);
      i = j;
    } else if (c === '[') {
      let j = raw.indexOf(']', i);
      if (j < 0) j = raw.length - 1;
      out.attrs.push(raw.slice(i + 1, j).trim());
      i = j + 1;
    } else if (c === ':') {
      const isElement = raw[i + 1] === ':';
      let j = i + (isElement ? 2 : 1);
      while (j < raw.length && isIdent(raw[j])) j++;
      if (raw[j] === '(') {
        let depth = 0;
        let k = j;
        for (; k < raw.length; k++) {
          if (raw[k] === '(') depth++;
          else if (raw[k] === ')') {
            depth--;
            if (depth === 0) break;
          }
        }
        j = k + 1;
      }
      // 函数式伪类保留实参（`:not(.disabled)`），否则「排除禁用」永远无法判定；
      // 实参内空白剥掉——TSV 以空格分隔伪类 token，且 CSS 选择器空白无语义。
      const name = raw.slice(i, j).replace(/\s+/g, '');
      (isElement ? out.pseudoElements : out.pseudos).push(name);
      i = j;
    } else if (isIdent(c)) {
      let j = i;
      while (j < raw.length && isIdent(raw[j])) j++;
      out.tag = raw.slice(i, j).toLowerCase();
      i = j;
    } else {
      i++; // 未知字符（如转义）跳过，不猜
    }
  }
  return out.tag || out.id || out.classes.length || out.attrs.length || out.pseudos.length || out.pseudoElements.length
    ? out
    : null;
}

/** 顶层解析：→ {rules:[{selector, chain, media, decls}], atRules:[{name, prelude, media}]} */
export function parseCss(src) {
  const s = stripComments(src);
  const rules = [];
  const atRules = [];
  const walk = (text, media) => {
    let i = 0;
    while (i < text.length) {
      while (i < text.length && /[\s;]/.test(text[i])) i++;
      if (i >= text.length) break;
      let j = i;
      while (j < text.length && text[j] !== '{' && text[j] !== ';') j++;
      if (j >= text.length) break;
      const prelude = text.slice(i, j).trim();
      if (text[j] === ';') {
        if (prelude.startsWith('@')) atRules.push({ name: prelude.split(/[\s(]/)[0].toLowerCase(), prelude, media });
        i = j + 1;
        continue;
      }
      const close = matchBrace(text, j);
      const body = text.slice(j + 1, close);
      if (prelude.startsWith('@')) {
        const name = prelude.split(/[\s(]/)[0].toLowerCase();
        atRules.push({ name, prelude, media });
        // 条件组：递归展开（@media/@supports/@layer），其余（keyframes/font-face/…）跳过
        if (name === '@media' || name === '@supports' || name === '@layer') {
          walk(body, media ? `${media} && ${prelude}` : prelude);
        }
      } else {
        for (const one of splitTop(prelude, ',')) {
          const sel = one.trim();
          if (!sel) continue;
          const chain = parseSelector(sel);
          if (!chain.length) continue;
          rules.push({ selector: sel, chain, media, decls: parseDecls(body) });
        }
      }
      i = close + 1;
    }
  };
  walk(s, '');
  return { rules, atRules };
}

/** 规则表统计 + 选择器里出现的 class 清单（阶段 A 覆盖率报告用） */
export function summarize({ rules, atRules }) {
  const classes = new Map();
  const props = new Map();
  for (const r of rules) {
    for (const cmp of r.chain) {
      for (const c of cmp.classes) classes.set(c, (classes.get(c) || 0) + 1);
    }
    for (const d of r.decls) props.set(d.prop, (props.get(d.prop) || 0) + 1);
  }
  return {
    rules: rules.length,
    atRules: atRules.length,
    mediaScoped: rules.filter((r) => r.media).length,
    classes: [...classes.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])),
    props: [...props.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])),
  };
}

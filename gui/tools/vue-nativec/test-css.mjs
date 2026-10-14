// 阶段 A.1 单测：CSS 解析器（node --test）
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { stripComments, splitTop, parseDecls, parseSelector, parseCss, summarize } from './css.mjs';

test('stripComments 去注释但保留字符串里的 /*', () => {
  assert.equal(stripComments('a/*x*/b').replace(/\s/g, ''), 'ab');
  assert.equal(stripComments('content: "/* not comment */"'), 'content: "/* not comment */"');
  assert.equal(stripComments('.a{color:red}/* trailing').trim(), '.a{color:red}');
});

test('splitTop 不在括号/引号内切分', () => {
  assert.deepEqual(splitTop('a,b', ','), ['a', 'b']);
  assert.deepEqual(splitTop('rgb(1,2,3)', ','), ['rgb(1,2,3)']);
  assert.deepEqual(splitTop(':not(.a,.b)', ','), [':not(.a,.b)']);
  assert.deepEqual(splitTop('"a,b",c', ','), ['"a,b"', 'c']);
});

test('parseDecls 属性/值、!important、自定义属性、值含冒号', () => {
  const d = parseDecls('width: 240px; color: red !important; --x: 1; background: url(a:b)');
  assert.deepEqual(d, [
    { prop: 'width', value: '240px', important: false },
    { prop: 'color', value: 'red', important: true },
    { prop: '--x', value: '1', important: false },
    { prop: 'background', value: 'url(a:b)', important: false },
  ]);
});

test('parseSelector 组合链：后代/子/复合/伪类/伪元素/id/属性', () => {
  const chain = parseSelector('.pane > .tab.active:hover::before');
  assert.equal(chain.length, 2);
  assert.deepEqual(chain[0].classes, ['pane']);
  assert.equal(chain[0].combinator, '');
  assert.deepEqual(chain[1].classes, ['tab', 'active']);
  assert.equal(chain[1].combinator, '>');
  assert.deepEqual(chain[1].pseudos, [':hover']);
  assert.deepEqual(chain[1].pseudoElements, ['::before']);

  const d = parseSelector('div#root .a .b');
  assert.equal(d[0].tag, 'div');
  assert.equal(d[0].id, 'root');
  assert.equal(d[1].combinator, ' ');
  assert.equal(d[2].classes[0], 'b');

  const attr = parseSelector('input[type="number"]');
  assert.deepEqual(attr[0].attrs, ['type="number"']);
});

test('parseCss 顶层规则 + @media 递归记条件 + keyframes 跳过', () => {
  const css = `
    /* c */
    .a { width: 10px; height: 20px }
    .b, .c { color: red }
    @media (max-width: 600px) { .a { width: 5px } }
    @keyframes spin { from { transform: rotate(0) } to { transform: rotate(1turn) } }
  `;
  const { rules, atRules } = parseCss(css);
  const flat = rules.map((r) => `${r.selector}@${r.media || '-'}`);
  assert.ok(flat.includes('.a@-'));
  assert.ok(flat.includes('.b@-'));
  assert.ok(flat.includes('.c@-'));
  assert.ok(flat.includes('.a@@media (max-width: 600px)'), `media 规则应带入条件: ${flat}`);
  assert.equal(rules.find((r) => r.selector === '.a' && !r.media).decls.length, 2);
  // keyframes 内部声明不得混进规则表
  assert.equal(rules.filter((r) => r.selector.includes('from')).length, 0);
  assert.ok(atRules.some((a) => a.name === '@keyframes'));
  assert.ok(atRules.some((a) => a.name === '@media'));
});

test('summarize 统计 class 与属性频次', () => {
  const { rules, atRules } = parseCss('.a.b{width:1px} .a{color:red} .a{color:blue}');
  const s = summarize({ rules, atRules });
  assert.equal(s.rules, 3);
  const map = new Map(s.classes);
  assert.equal(map.get('a'), 3);
  assert.equal(map.get('b'), 1);
  const props = new Map(s.props);
  assert.equal(props.get('color'), 2);
  assert.equal(props.get('width'), 1);
});

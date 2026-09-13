import assert from 'node:assert/strict'
import { test } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'

// Match Vite's extensionless TypeScript imports without adding a test dependency.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})

const { escapeHtml, renderInline, renderMinutesMarkdown } = await import('../src/meeting/markdown.ts')

test('escapeHtml neutralizes html/script injection before any transformation', () => {
  assert.equal(escapeHtml('<script>alert(1)</script>'), '&lt;script&gt;alert(1)&lt;/script&gt;')
  assert.equal(escapeHtml('<img src=x onerror=alert(1)>'), '&lt;img src=x onerror=alert(1)&gt;')
  assert.equal(escapeHtml('a & "b" \'c\''), 'a &amp; &quot;b&quot; &#39;c&#39;')
})

test('renderInline handles bold, italic and inline code on escaped text', () => {
  assert.equal(renderInline('**结论** 与 *备注*'), '<strong>结论</strong> 与 <em>备注</em>')
  assert.equal(renderInline('模型 `whisper-1` 默认'), '模型 <code>whisper-1</code> 默认')
  // 已转义字面量不复活
  assert.equal(renderInline('&lt;b&gt;**x**&lt;/b&gt;'), '&lt;b&gt;<strong>x</strong>&lt;/b&gt;')
})

test('renderMinutesMarkdown renders headings, lists, quote, hr', () => {
  const html = renderMinutesMarkdown(
    '# 会议纪要\n\n## 一、要点\n\n- 第一条\n- 第二条\n\n1. 决议甲\n2. 决议乙\n\n---\n\n> [00:12] 张三: 意见\n',
  )
  assert.ok(html.includes('<h1>会议纪要</h1>'))
  assert.ok(html.includes('<h2>一、要点</h2>'))
  assert.ok(html.includes('<ul><li>第一条</li><li>第二条</li></ul>'))
  assert.ok(html.includes('<ol><li>决议甲</li><li>决议乙</li></ol>'))
  assert.ok(html.includes('<hr>'))
  assert.ok(html.includes('<blockquote><p>[00:12] 张三: 意见</p></blockquote>'))
})

test('renderMinutesMarkdown renders tables with separator header row', () => {
  const html = renderMinutesMarkdown('| 议题 | 结论 |\n| --- | --- |\n| 预算 | 通过 |\n| 排期 | 待定 |')
  assert.ok(html.includes('<table>'))
  assert.ok(html.includes('<thead><tr><th>议题</th><th>结论</th></tr></thead>'))
  assert.ok(html.includes('<tbody><tr><td>预算</td><td>通过</td></tr><tr><td>排期</td><td>待定</td></tr></tbody>'))
  // 分隔行本身不得出现
  assert.ok(!html.includes('---'))
})

test('renderMinutesMarkdown never emits raw html from llm output', () => {
  const html = renderMinutesMarkdown('# 标题 <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>')
  assert.ok(!html.includes('<script>'))
  assert.ok(!html.includes('<img'))
  assert.ok(html.includes('&lt;script&gt;'))
  // 注入payload位于标题内仍按标题文本渲染
  assert.ok(html.includes('<h1>标题 &lt;script&gt;alert(1)&lt;/script&gt;</h1>'))
})

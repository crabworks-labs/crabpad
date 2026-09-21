# BOM 可见可控 + 保存塞 BOM 缺陷修复 — 实施计划

**规格**：`docs/superpowers/specs/2026-09-21-bom-toggle-design.md`（已提交 333c457）
**目标**：状态栏编码项 IDEA 式 BOM 菜单（移除/添加）；bom 标志全链路贯通（检测→回包→DocTab→保存显式位→写盘）；顺手修复「打开无 BOM 的 UTF-8 文件不改一字保存即被塞 BOM」缺陷。
**架构**：宿主纯函数层（host.rs write_file/read_file_with_cap）→ 桥协议镜像（bridge.rs ↔ protocol/editor.ts，沿用既有 fileSave/fileSaveAs/fileOpened/fileLarge 消息，零新命令）→ 前端 DocTab.bom + bomRules 纯函数 + StatusBar 菜单。BOM 变更 = 内存标志 + 置脏，随正常保存落盘（IDEA 语义，不进 undo、不即写盘）。
**技术栈**：Rust（encoding_rs 既有）/ Vue3 + TS + Pinia / node:test。
**全局约束**：
- 桥协议严格镜像；零新 crate；`cargo check` 零警告；docs/ 在 .gitignore → `git add -f`
- **src/host.rs 有用户在途改动（search progress）→ Task 0 先分闸独立提交，之后 BOM 改动才可碰该文件**
- 每任务收尾 `cargo test --bin crabpad --offline` 全绿再 commit；前端任务加 `cd ui && npm test`
- 前端改动合并后 `cd ui && npm run build` 再 `cargo build --offline --release`（冒烟需要 dist 内嵌）
- 前端测试跑法：`cd ui && node --test tests/`（registerHooks 已在仓库测试内示范）

---

## Task 0：在途工作分闸（用户 search progress 改动独立成提交）

1. `rg -n "SearchEvent|SEARCH_PROGRESS" src/host.rs | head -30` 确认在途改动范围（~448-560 + 测试 ~1212-1262）。
2. `cargo test --bin crabpad --offline` 全绿。
3. `git add src/host.rs && git commit -m "feat: 跨文件查找进度事件——scanned/hits/bytes 上报 + 8192 行节流"`（措辞按实际 diff 微调，先看 `git diff src/host.rs` 内容）。

**验证**：测试全绿；`git status` 干净（除 docs/）。

## Task 1：host.rs BOM 纯层（先红后绿）

**文件**：`src/host.rs`

### 1a. 先写测试（红：新签名编译失败即红）

在 host.rs 测试区（现 ~860 行「编码往返」测试附近）追加：

```rust
/// write_file 显式 BOM 位矩阵：显式位取代「显式编码 ⇒ 必带 BOM」旧隐含规则；
/// None 编码 = UTF-8（新文件语义），显式位优先于「None = 无 BOM」缺省
#[test]
fn write_file_explicit_bom_flag_matrix() {
    let dir = std::env::temp_dir().join(format!("crabpad_bom_matrix_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let write_head = |name: &str, encoding: Option<&str>, bom: Option<bool>| -> Vec<u8> {
        let p = dir.join(name);
        write_file(&p.to_string_lossy(), "hi", encoding, bom).unwrap();
        std::fs::read(&p).unwrap()
    };
    assert!(write_head("u8t", Some("UTF-8"), Some(true)).starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(!write_head("u8f", Some("UTF-8"), Some(false)).starts_with(&[0xEF, 0xBB, 0xBF]));
    // 显式编码缺 bom 位 = 旧语义兜底（带 BOM），与现状一致
    assert!(write_head("u8n", Some("UTF-8"), None).starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(write_head("nu8t", None, Some(true)).starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(!write_head("nu8f", None, Some(false)).starts_with(&[0xEF, 0xBB, 0xBF]));
    assert!(!write_head("nu8n", None, None).starts_with(&[0xEF, 0xBB, 0xBF]));
    // GBK 无 BOM 概念：Some(true) 自然跳过
    assert!(!write_head("gbk", Some("GBK"), Some(true)).starts_with(&[0xEF, 0xBB, 0xBF]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// BOM 标志往返：显式位写盘 → read_file_with_cap 读回 bom 与文本一致（BOM 不入文本）
#[test]
fn bom_flag_round_trip() {
    let dir = std::env::temp_dir().join(format!("crabpad_bom_rt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.to_string_lossy().into_owned();
    let with = format!(r"{root}\with.md");
    let without = format!(r"{root}\without.md");
    write_file(&with, "内容", Some("UTF-8"), Some(true)).unwrap();
    let fc = read_file_with_cap(&with, MAX_FILE_BYTES_DEFAULT).unwrap();
    assert!(fc.bom);
    assert_eq!(fc.text, "内容");
    assert_eq!(fc.encoding, "UTF-8");
    write_file(&without, "内容", Some("UTF-8"), Some(false)).unwrap();
    let fc = read_file_with_cap(&without, MAX_FILE_BYTES_DEFAULT).unwrap();
    assert!(!fc.bom);
    let _ = std::fs::remove_dir_all(&dir);
}
```

注意：`MAX_FILE_BYTES_DEFAULT` 若实际名字不同（`rg -n "MAX_FILE" src/host.rs`），用真实常量名。

### 1b. 实现

1. `FileContent`（:17-21）加 `pub bom: bool`。
2. `read_file_with_cap`（:24-39）：`let (enc, _bom) = Encoding::detect(&bytes);` → `let (enc, bom) = ...`，`FileContent { text, encoding: enc.name().into(), bom, format }`（按现字段构造式改）。
3. `write_file`（:43-60）改四参：

```rust
/// 写文件（保码）。bom 显式位取代旧「显式编码 ⇒ 必带 BOM」隐含规则——
/// 修复打开无 BOM 的 UTF-8 文件保存被塞 BOM；None 时走旧语义兜底
/// （显式编码=带 BOM / None 编码=UTF-8 无 BOM）。返回写入字节数。
pub(crate) fn write_file(path: &str, text: &str, encoding: Option<&str>, bom: Option<bool>) -> Result<usize, String> {
    let (enc, with_bom) = match encoding {
        Some(name) => (
            Encoding::from_name(name).ok_or_else(|| format!("不支持的编码: {name}"))?,
            bom.unwrap_or(true),
        ),
        None => (Encoding::Utf8, bom.unwrap_or(false)),
    };
    let mut bytes = enc.encode(text);
    if with_bom {
        if let Some(b) = enc.bom_bytes() {
            bytes.splice(0..0, b.iter().copied());
        }
    }
    let n = bytes.len();
    std::fs::write(Path::new(path), bytes).map_err(|e| format!("无法写入: {e}"))?;
    Ok(n)
}
```

（保留原实现的错误文案与返回值语义，只改 BOM 拼装方式；`rg -n "write_file\(" src/` 找出全部调用点，main.rs 的 flow_save/flow_save_as_to 及测试调用补 `, None`——本任务不改语义，仅保持编译绿。）

### 1c. 验证 + 提交

- `cargo test --bin crabpad --offline`（新增 2 测试绿 + 既有写盘测试绿）
- `git add src/host.rs src/main.rs && git commit -m "fix: write_file 显式 BOM 位——回归实证打开无 BOM 的 UTF-8 保存被塞 BOM"`

## Task 2：bom 贯通桥 + 会话（bridge.rs / main.rs / session.rs）

### 2a. bridge.rs

1. `Inbound::FileSave` 加 `bom: Option<bool>`；`Inbound::FileSaveAs` 加 `bom: Option<bool>`；`HostAction::FileSave/FileSaveAs` 同步加。
2. parse（:598-625）：`bom: o.get("bom").and_then(serde_json::Value::as_bool),`（两处）。
3. to_action（:1281-1292）透传 bom。
4. `outbound_file_opened(path, text, encoding, format, bom: bool)`（:1493-1495）加参，JSON 加 `"bom": bom`；`outbound_file_large(path, size_bytes, encoding, format, bom: bool)`（:1616-1625）同。
5. `rg -n "outbound_file_opened\(|outbound_file_large\(" src/` 更新全部调用点（flow_open 两臂）。

### 2b. host.rs LargeInfo

`LargeInfo`（:221-225）加 `pub bom: bool`；`sniff_large`（:227-260）`let (enc, bom) = Encoding::detect(&buf);` → 带出。

### 2c. main.rs

1. `flow_save(path, text, encoding, force)` → 加 `bom: Option<bool>`，`write_file(path, text, encoding, bom)`；`flow_save_as_to` 同。
2. dispatch FileSave/FileSaveAs 臂（:875-893）解构并透传。
3. flow_open read_file_with_cap 臂（:1716-1727）→ `outbound_file_opened(..., fc.bom)`；大文件臂 → `outbound_file_large(..., info.bom)`。
4. 测试更新：`flow_save_missing_guard`（:1634-1656）等 `flow_save(` 调用补 `, None`；新增：

```rust
#[test]
fn flow_save_bom_passthrough() {
    // 与 flow_save_missing_guard 同款临时 APPDATA 守卫照抄该测试的 env 加锁模式
    let dir = /* 照抄同文件既有临时目录写法 */;
    let p1 = dir.join("b1.md");
    let p2 = dir.join("b2.md");
    flow_save(&p1.to_string_lossy(), "x", Some("UTF-8"), false, Some(false));
    assert!(!std::fs::read(&p1).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
    flow_save_as_to(&p2.to_string_lossy(), "x", Some("UTF-8"), Some(true));
    assert!(std::fs::read(&p2).unwrap().starts_with(&[0xEF, 0xBB, 0xBF]));
}
```

（若 flow_save 失败走弹窗路径则此测试需无副作用路径——先读现函数确认返回行为再定断言；失败 = 文件不存在时不弹窗，成功即静默。）

### 2d. session.rs

`normalize_tab`（:29-40）白名单 json! 重建加一行：`"bom": tab.get("bom").and_then(Value::as_bool).unwrap_or(false),`。测试（照抄本文件既有 APPDATA 隔离模式）：

```rust
#[test]
fn session_tab_bom_round_trip() {
    // 既有 with_temp_appdata 模式；保存含 bom:true 的 tab → load 读回 bom==true；
    // 保存缺 bom 键的旧载荷 → 读回 bom==false
}
```

### 2e. bridge.rs 测试

- fileSave 解析：`{"t":"fileSave","path":"C:/a","text":"x","bom":true}` → `bom: Some(true)`；缺键 → `None`；fileSaveAs 同。
- outbound 测试（:2732/:2871）调用点补实参 + 新断言 `v["bom"]`。

**验证 + 提交**：`cargo test --bin crabpad --offline` 全绿 →
`git add -A src/ && git commit -m "feat: BOM 标志贯通桥与会话（fileOpened/fileLarge 回包 + fileSave 显式位）"`

## Task 3：前端管线 + 单测

### 3a. ui/src/bridge/protocol/editor.ts

1. `FileSaveMessage`（:108）加 `bom?: boolean`；`FileSaveAsMessage`（:110）加 `bom?: boolean`。
2. `FileOpenedMessage`（:235）加 `bom: boolean`；fileOpened 解析（:424-427）形状守卫加 `&& (o.bom === undefined || typeof o.bom === 'boolean')`，返回 `bom: o.bom === true`（旧宿主容缺省归 false）。
3. fileLarge 解析（:421-432）同上。
4. `SessionTabPayload`（:82-88）加 `bom: boolean`；`parseSessionPayload`（:636-656）tab 映射加 `bom: tab.bom === true`。

### 3b. ui/src/bridge/client.ts（保持条件键构造风格）

```ts
export function sendFileSave(path: string, text: string, encoding?: string, force?: boolean, bom?: boolean): void {
  const msg: { t: 'fileSave'; path: string; text: string; encoding?: string; force?: true; bom?: boolean } =
    { t: 'fileSave', path, text }
  if (encoding !== undefined) msg.encoding = encoding
  if (force === true) msg.force = true
  if (bom !== undefined) msg.bom = bom
  send(msg)
}

export function sendFileSaveAs(text: string, encoding?: string, bom?: boolean): void {
  const msg: { t: 'fileSaveAs'; text: string; encoding?: string; bom?: boolean } = { t: 'fileSaveAs', text }
  if (encoding !== undefined) msg.encoding = encoding
  if (bom !== undefined) msg.bom = bom
  send(msg)
}
```

### 3c. 新文件 ui/src/stores/bomRules.ts（纯函数，node 可测）

```ts
/** BOM 菜单可用性纯规则（StatusBar 与 documents store 共用） */
export interface BomRuleTab {
  encoding: string
  bom: boolean
  large?: boolean
  sliceOf?: unknown
}

/** 移除 BOM：带 BOM 标志且非大文件/切片标签（两者磁盘 BOM 现状保留，改标志误导） */
export function canRemoveBom(tab: BomRuleTab): boolean {
  return tab.bom === true && tab.large !== true && !tab.sliceOf
}

/** 添加 BOM：无 BOM、编码有 BOM 概念（GBK 无）、非大文件/切片标签 */
export function canAddBom(tab: BomRuleTab): boolean {
  return tab.bom === false && tab.encoding !== 'GBK' && tab.large !== true && !tab.sliceOf
}
```

### 3d. ui/src/stores/documents.ts

1. `DocTab`（:74-105）加 `bom: boolean`；`newTab`（:152-155）对象字面量加 `bom: false`。
2. `appendTab(path, text, encoding, format, dirty, plainLang = false)` → 加第 7 参 `bom = false`，tab 对象带 `bom`。
3. 调用点（`rg -n "appendTab\(" ui/src`）：
   - :250 fileOpened → `appendTab(msg.path, msg.text, msg.encoding, msg.format, false, false, msg.bom)`
   - :265 fileLarge → `appendTab(msg.path, <现载入文案>, msg.encoding, msg.format, false, true, msg.bom)`
   - :524 切片 → 保持缺省 false
   - :539 会话恢复 → 末参传 `st.bom`（解析层已归一 boolean）
   - FindPanel.vue:514 导出 → 保持缺省
4. 新 action（放 saveActive 附近）：

```ts
/** BOM 标志切换（状态栏菜单）：仅改内存标志 + 置脏，随下次保存落盘（IDEA 语义） */
function setBom(target: boolean): void {
  const tab = state.activeTab
  if (!tab) return
  if (target ? !canAddBom(tab) : !canRemoveBom(tab)) return
  tab.bom = target
  tab.dirty = true
}
```

（按本 store 实际组织——options/setup API——落位并导出；`canAddBom/canRemoveBom` 从 `./bomRules` 导入。）

5. 保存路径：`saveActive`（:721-742）→ `sendFileSave(tab.path, tab.model.getValue(), tab.encoding, undefined, tab.bom)`；`saveAsActive`（:747-752）→ `sendFileSaveAs(tab.model.getValue(), tab.encoding, tab.bom)`；`handleFileSaveMissing`（:776-782）→ `sendFileSave(path, tab.model.getValue(), tab.encoding, true, tab.bom)`。
6. `toSessionPayload`（:552-570）tab 映射加 `bom: t.bom`。

### 3e. ui/src/App.vue

`autosaveTick`（:157）→ `sendFileSave(t.path as string, t.text, t.encoding !== '' ? t.encoding : undefined, undefined, t.bom)`

### 3f. ui/tests/bom.test.mjs（照 session-focus.test.mjs 的 registerHooks 模式）

```js
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { registerHooks } from 'node:module'
import { existsSync } from 'node:fs'

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})

const { canAddBom, canRemoveBom } = await import('../src/stores/bomRules.ts')
const { parseHostMessage } = await import('../src/bridge/protocol.ts')

test('移除 BOM：仅带 BOM 的常规标签可用', () => {
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true }), true)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: false }), false)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, large: true }), false)
  assert.equal(canRemoveBom({ encoding: 'UTF-8', bom: true, sliceOf: {} }), false)
})

test('添加 BOM：无 BOM 且编码有 BOM 概念（GBK 不可）、非大文件/切片', () => {
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false }), true)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: true }), false)
  assert.equal(canAddBom({ encoding: 'GBK', bom: false }), false)
  assert.equal(canAddBom({ encoding: 'UTF-16LE', bom: false }), true)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, large: true }), false)
  assert.equal(canAddBom({ encoding: 'UTF-8', bom: false, sliceOf: {} }), false)
})

test('fileOpened/fileLarge/sessionRestore 解析：bom 容缺省（旧宿主归 false）', () => {
  const opened = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本', bom: true })
  assert.equal(opened?.bom, true)
  const openedOld = parseHostMessage({ t: 'fileOpened', path: 'C:/a', text: 'x', encoding: 'UTF-8', format: '纯文本' })
  assert.equal(openedOld?.bom, false)
  const large = parseHostMessage({ t: 'fileLarge', path: 'C:/a', sizeBytes: 9, encoding: 'UTF-8', format: '纯文本', bom: true })
  assert.equal(large?.bom, true)
  const sess = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false, bom: true }], active: 0 } })
  assert.equal(sess?.session?.tabs[0]?.bom, true)
  const sessOld = parseHostMessage({ t: 'sessionRestore', session: { tabs: [{ path: 'C:/b', text: 'y', encoding: 'UTF-8', format: '纯文本', dirty: false }], active: 0 } })
  assert.equal(sessOld?.session?.tabs[0]?.bom, false)
})
```

（fileLarge/sessionRestore 载荷字段名以 protocol/editor.ts 现守卫为准，如 sizeBytes vs size_bytes——照现形状微调断言。）

**验证 + 提交**：`cd ui && node --test tests/` 全绿 →
`git add ui/src ui/tests && git commit -m "feat: 前端 DocTab.bom + BOM 切换 action（协议容缺省）"`

## Task 4：StatusBar 菜单 + i18n + 样式

### 4a. ui/src/components/StatusBar.vue

模板：编码 span（:37）改为包裹结构：

```vue
<div class="sb-enc-wrap">
  <span class="sb-enc" :class="{ open: bomMenuOpen }" @click="bomMenuOpen = !bomMenuOpen">{{ encLabel }}</span>
  <div v-if="bomMenuOpen" class="sb-bom-menu">
    <div class="sb-bom-head">{{ tf('bom.currentLabel', encLabel) }}</div>
    <button class="sb-bom-item" type="button" :disabled="!canRemove" @click="applyBom(false)">{{ t('bom.remove') }}</button>
    <button class="sb-bom-item" type="button" :disabled="!canAdd" @click="applyBom(true)">{{ t('bom.add') }}</button>
  </div>
</div>
```

script 补（沿用文件既有 import 风格，`ref/watch/onUnmounted` 缺则补）：

```ts
import { canAddBom, canRemoveBom } from '../stores/bomRules'

/** BOM 菜单（状态栏编码项点击；Escape/点外部/切标签收起） */
const bomMenuOpen = ref(false)
const encLabel = computed(() => {
  const tab = docs.activeTab
  if (!tab) return ''
  return tab.bom ? `${tab.encoding} BOM` : tab.encoding
})
const canRemove = computed(() => (docs.activeTab ? canRemoveBom(docs.activeTab) : false))
const canAdd = computed(() => (docs.activeTab ? canAddBom(docs.activeTab) : false))
function applyBom(target: boolean): void {
  docs.setBom(target)
  bomMenuOpen.value = false
}
function onDocPointerDown(ev: PointerEvent): void {
  if (!(ev.target instanceof Element) || !ev.target.closest('.sb-enc-wrap')) bomMenuOpen.value = false
}
function onBomKeydown(ev: KeyboardEvent): void {
  if (ev.key === 'Escape') bomMenuOpen.value = false
}
watch(bomMenuOpen, (open) => {
  if (open) {
    document.addEventListener('pointerdown', onDocPointerDown, true)
    document.addEventListener('keydown', onBomKeydown)
  } else {
    document.removeEventListener('pointerdown', onDocPointerDown, true)
    document.removeEventListener('keydown', onBomKeydown)
  }
})
watch(() => docs.activeTab, () => { bomMenuOpen.value = false })
onUnmounted(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true)
  document.removeEventListener('keydown', onBomKeydown)
})
```

（`tf` 若 i18n 无此导出，则 head 直接用 `t('bom.currentLabel').replace('{0}', encLabel)` 或退化为两段拼 `${t('bom.current')} ${encLabel}`——按 i18n.ts 现实 API 定。）

### 4b. ui/src/i18n.ts

zh（sb.* 组附近，~:294-300）+ en 镜像（~:961）：

```
zh: 'bom.currentLabel': '当前编码：{0}', 'bom.remove': '移除 BOM', 'bom.add': '添加 BOM'
en: 'bom.currentLabel': 'Encoding: {0}', 'bom.remove': 'Remove BOM', 'bom.add': 'Add BOM'
```

### 4c. ui/src/styles.css（.sb-plugin.clickable ~:427 之后插入；变量名按现文件实际 token 微调）

```css
/* 状态栏编码项 + BOM 菜单（IDEA 式） */
.statusbar .sb-enc-wrap { position: relative; display: flex; height: 100%; }
.statusbar .sb-enc { display: inline-flex; align-items: center; padding: 0 8px; cursor: pointer; color: var(--text2); }
.statusbar .sb-enc:hover, .statusbar .sb-enc.open { color: var(--accent); }
.sb-bom-menu {
  position: absolute; right: 0; bottom: calc(100% + 6px); min-width: 170px;
  padding: 4px; z-index: 60; background: var(--surface);
  border: 1px solid var(--border); border-radius: 8px; box-shadow: var(--shadow-menu);
}
.sb-bom-head { padding: 4px 8px 6px; font-size: 11px; color: var(--text2); border-bottom: 1px solid var(--border); margin-bottom: 4px; white-space: nowrap; }
.sb-bom-item {
  display: block; width: 100%; padding: 6px 8px; text-align: left;
  border: none; background: none; color: var(--text); font: inherit;
  border-radius: 6px; cursor: pointer; white-space: nowrap;
}
.sb-bom-item:hover:not(:disabled) { background: var(--hover); }
.sb-bom-item:disabled { color: var(--text2); opacity: 0.45; cursor: default; }
```

**验证 + 提交**：`cd ui && npm run build` 成功 →
`git add ui/src && git commit -m "feat: 状态栏编码项点击 BOM 菜单（移除/添加）"`

## Task 5：release 构建 + 冒烟四阶段

1. `cargo build --offline --release`（内嵌新 dist）。
2. 新文件 `ui/smoke-bom.mjs`——沙箱骨架照抄 `ui/smoke-find-large.mjs`（killSandboxProcs/端口守护/CDP 连接），改动点：
   - `SB = target/smoke-bom`，`PORT = 9235`，settings.json 写 `{ editor: {} }`；**pinia 就绪后立即运行时禁用 autosave**：`pinia._s.get('settings').autosave.enabled = false`（App.vue deep watch 会重启定时器）——autosave 缺省定义在前端 store，写 settings.json 不可靠。
   - 测试文件：`ws/bom.md` = `EF BB BF + "# 带 BOM\n内容\n"`；`ws/plain.md` = `"# 无 BOM\n内容\n"`；`ws/gbk.txt` = 字节 `B2 E2 CA D4`（GBK「测试」）。
   - pinia 桥：`document.querySelector('#app').__vue_app__.config.globalProperties.$pinia` → `._s.get('documents')` 存 `window.__docs`（id 以 `rg -n "defineStore\(" ui/src/stores/documents.ts` 实际值为准）。
   - **Phase 1（移除）**：带参启动 `bom.md` → 状态栏 `.sb-enc` 文本 `'UTF-8 BOM'` → 点击弹菜单 → 项 0 可用/项 1 禁用 → 点项 0 → `__docs.activeTab.bom===false && dirty===true` 且菜单已收 → `__docs.saveActive()` → waitFor `dirty===false`（fileSaved 收口）→ 磁盘头无 `EF BB BF` 且文本 `startsWith('# 带 BOM')` → 状态栏回落 `'UTF-8'`。
   - **Phase 2（添加 + 缺陷回归）**：追加打开 `plain.md`（`__docs.appendTab` 不可从外部安全驱动——改用 CDP 把第二文件经 `chrome.webview.postMessage(JSON.stringify({t:'fileOpen',path}))` 打开，或直接重启进程带参；**用 fileOpen 消息**，waitFor tabs.length===2）→ active 切到 plain.md → 状态栏 `'UTF-8'` → **先 `saveActive()` 原样保存 → 磁盘字节与写入时逐字节相等（缺陷回归：旧版此步被塞 BOM）** → 弹菜单 → 项 0 禁用/项 1 可用 → 点项 1 → `bom===true && dirty` → saveActive → 磁盘头有 `EF BB BF`。
   - **Phase 3（GBK 双禁用）**：fileOpen 打开 gbk.txt → 状态栏 `'GBK'` → 菜单两项均 disabled。
   - **Phase 4（会话往返）**：evaljs `const d=window.__docs; const p=d.toSessionPayload(); chrome.webview.postMessage(JSON.stringify({t:'sessionSave',tabs:p.tabs,active:p.active}))` → sleep 500ms → taskkill /F → 重启无参 → 会话恢复 → `__docs.tabs.map(t=>t.bom)` 顺序与 Phase 2 后一致（gbk false/plain true/bom false，按 append 序）→ 对 plain.md `saveActive()` → 磁盘仍有 BOM（标志经会话不漂移）。
   - 收尾 killSandboxProcs；断言计数 pass/fail 汇总退出码。
3. `node ui/smoke-bom.mjs` 全绿。

**验证 + 提交**：`git add ui/smoke-bom.mjs && git commit -m "test: BOM 冒烟四阶段（移除/添加/GBK 禁用/会话往返）"`

## Task 6：AGENTS.md 分期记录 + 全量终验

1. AGENTS.md「P3 后迭代」区追加条目（BOM 可见可控 + 缺陷修复 + 冒烟/单测实证摘要，含「bom 位缺省走旧语义兜底」「大文件/切片标签禁用」「GBK 无 BOM 概念」要点）。
2. 终验：`cargo test --bin crabpad --offline` + `cd ui && node --test tests/` + `node ui/smoke-bom.mjs` 三绿。
3. `git add AGENTS.md && git commit -m "docs: AGENTS.md BOM 可见可控分期记录"`

## 收尾（代码外）

- 更新记忆 `crabpad-bom-toggle-feature.md`（实施完成 + 关键决策），同步 OpenViking 长期记忆。

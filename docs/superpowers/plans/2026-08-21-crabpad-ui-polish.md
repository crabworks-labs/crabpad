# CrabPad UI 收尾实施计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 将 CrabPad 当前高保真的 Win32 自绘界面收敛为坐标统一、窄窗口可用、DPI 稳定、标签可管理、状态不重叠的发布级 UI。

**Architecture:** 保留当前 `Win32 + GDI/GDI+ + Scintilla` 架构，不引入 GUI 框架或新的渲染层。把 `main.rs` 中重复的 UI 坐标计算集中到纯计算的 `UiLayout` 数据结构；绘制、控件布局、鼠标命中和 hover 状态全部消费同一份布局。随后按窗口行为、标签栏、状态栏和交互反馈分阶段收尾，并以 Rust 单元测试加 Windows 手工回归验证。

**Tech Stack:** Rust 2024、`windows-sys` 0.60、Win32 window messages、GDI/GDI+、Scintilla 5.5、Cargo test。

## Global Constraints

- 目标平台保持 Windows；不得引入 WebView、egui、Tauri 或异步运行时。
- 保留原生 Win32 窗口和 Scintilla 编辑器内核。
- UI 默认尺寸保持 `1100x760`，标题栏/工具栏/标签栏/查找栏/状态栏基准高度分别保持 `36/44/40/42/26` DPI=96 逻辑像素。
- 不改变已有文件编辑、编码、查找、格式化和保存业务行为，除非为修复 UI 交互边界所必需。
- 新增布局计算必须可在非 Windows 测试环境中执行，不依赖 HWND 或 GDI 句柄。
- 修改前先阅读当前工作区状态；不得覆盖或回滚无关的用户改动。
- 每个任务完成后运行对应测试，并保持 `cargo test --bin crabpad` 通过。

## 文件边界

- Modify: `src/main.rs`：UI 布局结构、控件位置、窗口消息、绘制和交互接入。
- Modify: `src/editor.rs`：仅在 DPI/字体同步或焦点行为确有需要时调整 Scintilla 封装。
- Modify: `src/lang.rs`：本计划不预期修改；只有 UI 测试暴露与状态文字相关的纯逻辑问题时才调整。
- Modify: `README.md`：同步已完成的 UI 行为和验证方式，不夸大未实现能力。
- Create: `docs/superpowers/plans/2026-08-21-crabpad-ui-polish.md`：本计划。
- Test: `src/main.rs` 内新增 `#[cfg(test)]` 的纯布局测试；Windows 运行验证使用命令行启动和截图/人工检查记录。

---

### Task 1: 建立统一 UI 布局模型

**目标:** 消除 `layout()`、`paint()`、`on_lbuttondown()`、`on_mousemove()` 之间重复的坐标公式。

**Files:**
- Modify: `src/main.rs`，新增布局类型并替换重复坐标计算。
- Test: `src/main.rs` 内新增纯布局单元测试。

**Interfaces:**
- Produces `UiLayout::calculate(width: i32, height: i32, find_visible: bool, tab_count: usize) -> UiLayout`。
- `UiLayout` 至少提供 `title`, `toolbar`, `tabs`, `find`, `editor`, `status` 六个 `RECT`，以及菜单按钮、工具按钮、查找按钮的命中矩形。
- `layout()` 仅负责将 `UiLayout` 中的矩形应用到 Scintilla 和查找输入框。
- `paint()`, `on_lbuttondown()`, `on_mousemove()` 使用同一份 `UiLayout` 计算结果。

- [ ] **Step 1: 写失败测试**

为固定尺寸、查找栏开关和过小窗口添加测试，断言区域不重叠，编辑区位于状态栏上方，查找按钮位于查找栏内。测试只调用纯 Rust 布局函数。

```rust
#[test]
fn ui_layout_partitions_default_window() {
    let l = UiLayout::calculate(1100, 760, false, 3);
    assert_eq!(l.title.bottom, TITLE_H);
    assert_eq!(l.toolbar.top, l.title.bottom);
    assert_eq!(l.tabs.top, l.toolbar.bottom);
    assert_eq!(l.editor.bottom, l.status.top);
    assert!(l.editor.height() > 0);
}

#[test]
fn ui_layout_reserves_find_bar() {
    let l = UiLayout::calculate(1100, 760, true, 1);
    assert_eq!(l.editor.top, l.find.unwrap().rect.bottom);
    assert!(l.find.unwrap().input.width() >= 120);
}

#[test]
fn ui_layout_clamps_narrow_window_without_negative_rects() {
    let l = UiLayout::calculate(360, 220, true, 5);
    for r in [l.title, l.toolbar, l.tabs, l.editor, l.status] {
        assert!(r.right >= r.left);
        assert!(r.bottom >= r.top);
    }
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad ui_layout -- --nocapture`
Expected: FAIL because `UiLayout` and its calculation do not yet exist.

- [ ] **Step 3: 实现最小布局模型**

在 `main.rs` 的布局常量后定义 `UiLayout`、`FindLayout` 和必要的矩形辅助函数。将固定高度按照当前常量计算；对输入框宽度、工具按钮和状态栏可用区域设置最小值，避免负宽度。不要在这一步改变视觉样式。

- [ ] **Step 4: 接入绘制与交互**

让 `paint()` 使用布局中的矩形绘制；让 `layout()` 使用 `editor` 和 `find.input`；让标签、工具栏、查找按钮的点击和 hover 判断统一调用矩形命中函数。删除相同区域的局部坐标公式。

- [ ] **Step 5: 运行测试**

Run: `cargo test --bin crabpad`
Expected: 现有 11 个语言测试加新增布局测试全部 PASS。

- [ ] **Step 6: Commit**

```bash
git add src/main.rs
git commit -m "refactor: centralize CrabPad UI layout"
```

---

### Task 2: 窄窗口和窗口尺寸边界

**目标:** 窗口缩小时不发生负尺寸、控件重叠或状态栏文本覆盖。

**Files:**
- Modify: `src/main.rs`。
- Test: `src/main.rs` 的布局测试。

**Interfaces:**
- `UiLayout` 暴露 `compact: bool` 或等价布局状态。
- 工具栏、查找栏和状态栏根据布局状态隐藏或压缩次要元素，但不改变菜单动作。

- [ ] **Step 1: 写失败测试**

增加 `360x220`、`640x360` 和默认尺寸测试，断言工具按钮矩形不互相重叠；断言状态栏左、中、右区域按顺序排列。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad ui_layout -- --nocapture`
Expected: 至少一个窄窗口布局断言失败，暴露当前固定坐标模型的不足。

- [ ] **Step 3: 实现窄窗口策略**

优先级从低到高隐藏：字号减小、字号增大、自动换行图标；菜单始终保留。查找栏在紧凑模式下使用最小输入框宽度，必要时只保留下一个和关闭按钮。状态栏在空间不足时只保留格式、行列和只读状态，状态消息采用省略号。

- [ ] **Step 4: 设置窗口最小尺寸**

在 `WM_GETMINMAXINFO` 中设置与布局策略一致的最小客户区/窗口尺寸，避免低于编辑区最小可用高度。不能阻止正常最大化和恢复。

- [ ] **Step 5: 运行验证**

Run: `cargo test --bin crabpad`
Run on Windows: `cargo run --release -- testdata/sample.json`
验证窗口从默认尺寸缩小到最小尺寸时无控件负尺寸、无明显重叠，编辑区仍可输入。

- [ ] **Step 6: Commit**

```bash
git add src/main.rs
git commit -m "fix: make CrabPad layout resilient to narrow windows"
```

---

### Task 3: 动态 DPI 与窗口行为

**目标:** 窗口跨显示器或 DPI 改变时，UI 字体、编辑器字体和布局同步更新。

**Files:**
- Modify: `src/main.rs`。
- Modify: `src/editor.rs`，仅补充字号/布局同步接口。
- Test: `src/main.rs` 纯计算 DPI 测试。

**Interfaces:**
- 新增 `UiScale::from_dpi(dpi: u32) -> UiScale`，统一计算 UI 字体大小和逻辑尺寸。
- `App` 新增或复用当前 DPI/scale 字段；`WM_DPICHANGED` 更新字体、布局和 Scintilla 字号。

- [ ] **Step 1: 写失败测试**

测试 `96`、`144`、`192` DPI 下的缩放值单调递增，且尺寸不会变成零。

```rust
#[test]
fn ui_scale_tracks_dpi() {
    let base = UiScale::from_dpi(96);
    let high = UiScale::from_dpi(192);
    assert_eq!(base.factor, 1.0);
    assert!(high.factor > base.factor);
    assert!(high.title_h >= base.title_h);
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad ui_scale -- --nocapture`
Expected: FAIL because `UiScale` does not yet exist.

- [ ] **Step 3: 实现统一缩放计算**

将当前启动时的 DPI 字体计算迁移到 `UiScale`，标题栏、工具栏、标签栏、查找栏、状态栏和字号均通过缩放结果计算。保留 96 DPI 下现有视觉尺寸。

- [ ] **Step 4: 处理 `WM_DPICHANGED`**

读取新 DPI，更新 `App` 的 scale 和 UI 字体；调用每个 Scintilla 编辑器的字体更新方法；重新布局并刷新窗口。使用系统建议矩形调整窗口位置/尺寸时，避免窗口跳出当前显示器。

- [ ] **Step 5: 验证窗口行为**

在 Windows 上验证：启动、最大化/恢复、双击标题栏、窗口贴靠、跨 100%/150% 显示器移动、查找栏打开状态和深色模式下均无明显错位。

- [ ] **Step 6: Commit**

```bash
git add src/main.rs src/editor.rs
git commit -m "fix: rescale CrabPad UI across DPI changes"
```

---

### Task 4: 标签栏溢出与标签操作反馈

**目标:** 多标签和长文件名下仍能找到、切换和关闭文件。

**Files:**
- Modify: `src/main.rs`。
- Test: `src/main.rs` 的标签布局测试。

**Interfaces:**
- 标签布局函数接收可用宽度，返回可见标签矩形、被截断标题和新建按钮矩形。
- `tab_width()` 不再直接无限扩展；长标题按最大宽度截断。

- [ ] **Step 1: 写失败测试**

用 5 个长标题和 360/640 宽度，断言新建按钮仍在标签栏可用区域，标签矩形不超出边界；断言截断标题不为空且短标题保持完整。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad tab_layout -- --nocapture`
Expected: 当前无限累加标签宽度，至少一个边界断言失败。

- [ ] **Step 3: 实现标签宽度和截断策略**

为标签设置最小宽度和最大宽度；根据剩余可用宽度裁剪可见标签；当前标签优先保留；对标题使用 UTF-16 宽度测量并生成省略号文本。保留关闭按钮命中区域。

- [ ] **Step 4: 添加 tooltip 和溢出访问**

当鼠标悬停在截断标签上时显示完整标题/路径；当标签超出可见区域时增加“更多标签”入口，入口显示不可见标签列表并允许激活。

- [ ] **Step 5: 补齐交互状态**

为标签关闭按钮增加 hover 和 pressed 反馈；确保关闭标签不会误触发标签切换；保留 dirty 圆点和当前标签高亮。

- [ ] **Step 6: 运行验证并提交**

Run: `cargo test --bin crabpad`
Windows manual: 打开至少 8 个文件，验证当前标签、长标题、关闭按钮和溢出入口。

```bash
git add src/main.rs
git commit -m "feat: handle CrabPad tab overflow and long titles"
```

---

### Task 5: 查找栏和状态栏产品化

**目标:** 统一查找栏按钮命中区域，避免状态栏覆盖，并补齐无结果/焦点反馈。

**Files:**
- Modify: `src/main.rs`。
- Test: `src/main.rs` 布局测试。

**Interfaces:**
- `FindLayout` 提供 `input`, `next`, `close` 三个矩形。
- `StatusLayout` 提供 `left`, `message`, `right` 三个区域。
- 绘制和鼠标命中全部消费这些矩形。

- [ ] **Step 1: 写失败测试**

增加查找栏和状态栏矩形测试，断言输入框、下一个、关闭按钮无重叠且位于查找栏内；状态栏左中右区域按顺序排列且无交集。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad ui_layout -- --nocapture`
Expected: 当前独立固定坐标不能满足所有尺寸断言。

- [ ] **Step 3: 统一查找栏布局**

用 `FindLayout` 的矩形同时驱动 `MoveWindow`、绘制、点击和 hover。为输入框设置 placeholder；打开查找栏时保留上次搜索词并选中内容；关闭后把焦点还给当前编辑器。

- [ ] **Step 4: 增加查找失败反馈**

未找到时更新状态消息并给输入框绘制错误边框/弱红色背景；找到时恢复正常边框。F3 执行下一个，Shift+F3 执行上一个时复用已有搜索逻辑。

- [ ] **Step 5: 重构状态栏**

将状态栏拆为左侧固定信息、中间可截断消息、右侧状态标记。错误消息使用危险色，普通消息使用次级文字色。禁止中间消息覆盖右侧区域。

- [ ] **Step 6: 运行验证并提交**

Run: `cargo test --bin crabpad`
Windows manual: 查找成功、失败、空关键字、窄窗口、长错误消息、只读文件和自动换行状态。

```bash
git add src/main.rs
 git commit -m "fix: polish CrabPad find bar and status layout"
```

---

### Task 6: 完善键盘焦点、按下态和菜单边界

**目标:** 让鼠标和键盘交互具有一致的反馈，并保证弹出菜单始终位于屏幕可见范围。

**Files:**
- Modify: `src/main.rs`。
- Test: 纯菜单矩形边界测试；Windows 手工验证菜单键盘操作。

**Interfaces:**
- 新增 `place_popup(anchor: RECT, popup_size: SIZE, work_area: RECT) -> POINT` 纯函数。
- 菜单项状态区分 normal、hover、pressed、disabled、keyboard-selected。

- [ ] **Step 1: 写失败测试**

测试菜单在屏幕右边缘和底部边缘时自动翻转或夹紧，结果矩形完全位于工作区内。

- [ ] **Step 2: 运行测试确认失败**

Run: `cargo test --bin crabpad popup -- --nocapture`
Expected: 当前固定屏幕坐标逻辑无法保证 popup 完全位于工作区。

- [ ] **Step 3: 实现菜单边界定位**

获取当前显示器工作区，默认菜单向下展开；如果下方空间不足则向上展开；如果右侧空间不足则向左对齐；最终夹紧到工作区边界。

- [ ] **Step 4: 完善菜单输入**

支持点击外部关闭、Esc 关闭、上下键移动选择、Enter 执行动作；disabled 项不可执行；菜单按钮保留当前展开状态。

- [ ] **Step 5: 完善按钮焦点和按下态**

为标题栏按钮、工具按钮、标签关闭按钮、查找按钮和新建按钮增加按下态；键盘可访问的控件在获得焦点时显示细蓝色 focus ring，但不改变编辑器文本区域视觉。

- [ ] **Step 6: 运行验证并提交**

Run: `cargo test --bin crabpad`
Windows manual: 每个菜单从屏幕四角附近打开，使用鼠标和键盘完成动作。

```bash
git add src/main.rs
 git commit -m "feat: add robust popup placement and UI interaction states"
```

---

### Task 7: GDI/GDI+ 资源与回归验证

**目标:** 确认高频重绘、窗口关闭和主题切换不会导致资源泄漏或 UI 回归。

**Files:**
- Modify: `src/main.rs`，必要时补充资源释放和调试计数。
- Modify: `README.md`，记录真实 UI 能力和验证方式。
- Test: Windows 手工回归清单。

- [ ] **Step 1: 建立回归基线**

Run:

```bash
cargo fmt -- --check
cargo test --bin crabpad
cargo build --release
```

Expected: 格式检查、11 个既有测试加布局测试全部通过，Release 构建成功。

- [ ] **Step 2: 检查 GDI 资源释放**

逐一审查 `paint()`, `menu_proc()`, `draw_crab()`, `draw_text_rect()` 和窗口关闭路径，确认每个 `Create*`/`GdipCreate*` 都有对应删除；确认 popup 的 `PopupData` 在销毁消息和主动关闭路径不会重复释放。

- [ ] **Step 3: 执行 Windows UI 回归**

使用 `cargo run --release -- testdata/sample.json` 验证：

- 默认尺寸和最大化
- 最小尺寸
- 浅色/深色模式
- 1/2/8 个标签
- 长标题和 dirty 标签
- 查找栏打开、找到、未找到、关闭
- JSON/SQL 菜单禁用和启用状态
- 字号和自动换行按钮
- 拖放文件
- 窗口跨不同 DPI 显示器移动
- 关闭 dirty 标签和退出确认

- [ ] **Step 4: 更新 README**

准确描述当前 UI 已支持的主题、标签、查找、拖放、窗口控制和 DPI 行为；不要把尚未实现的 GB 级虚拟化日志能力写成已完成能力。

- [ ] **Step 5: 最终验证**

Run:

```bash
cargo fmt -- --check
cargo test --bin crabpad
cargo build --release
git diff --check
git status --short
```

Expected: 全部命令成功，工作区只包含本计划范围内的改动。

- [ ] **Step 6: Commit**

```bash
git add src/main.rs src/editor.rs README.md
git commit -m "chore: finish CrabPad UI release validation"
```

## 计划自检

- 视觉布局：Task 1、Task 2、Task 5。
- 窄窗口：Task 2。
- DPI：Task 3。
- 标签溢出：Task 4。
- 查找栏与状态栏：Task 5。
- 菜单、焦点和按下态：Task 6。
- 资源、构建和 Windows 回归：Task 7。
- 未包含编辑器内核、大文件架构、编码逻辑和 JSON 实时校验，因为这些不属于本轮 UI 收尾范围。
- 所有任务都有明确文件、接口、测试命令和提交边界。

# embed-poc — E5 议题 1「宿主循环整合」b-原 spike（2026-10-01）

手写 Win32 宿主（主线程 GetMessageW，模拟 CrabPad 壳）× 自研栈编辑器（独立线程
自有 winit 0.30 loop + wgpu 30 Vulkan，`with_parent_window` WS_CHILD 子窗嵌入）。

## 结论

- **b-原五点全过**：① 子窗嵌入落位（编辑器线程 resumed 内自治布局 0,60 884x501）
  ② wgpu surface 从子窗创建/首帧/Resized reconfigure 零错误 ③ 几何同步链路
  （宿主 WM_SIZE → SetWindowPos → 子窗 884x501→1174x629 精确跟随）④ 退出协调
  （WM_DESTROY → 子窗 WM_CLOSE → CloseRequested → winit exit → join=true）
  ⑤ 双循环同进程共存互不扰。
- **b'（同线程混合泵）排除**：winit 0.30.13 `pump_app_events` 仅 macOS 实现。
- **跨线程创建教训**：WS_CHILD 创建期间系统向父窗口同步 SendMessage
  （WM_PARENTNOTIFY 等），父线程不泵消息则 create_window 阻塞（spike 中曾拖到 5s；
  宿主常驻消息循环后 0.0s）。**集成铁律：宿主线程必须持续泵消息**。
- **留真机人工清单**：呈现可见性 / 焦点切换 / 键盘 IME——沙箱三重环境限制
  （gui-poc 本体窗口抓屏同样全黑、SendInput 不达、PowerShell P/Invoke 失灵），
  非代码问题。

## 复跑

```sh
cargo build --release --offline
EMBED=1 ./target/release/embed-poc.exe          # 子窗模式（缺省）
EMBED=0 ./target/release/embed-poc.exe          # 顶层窗口对照
python smoke_resize.py                           # 改宿主尺寸验几何同步
python smoke_embed.py                            # 截图 + WM_CLOSE 优雅退出
python smoke_input.py                            # 焦点/键盘注入（真机有效，沙箱不达）
```

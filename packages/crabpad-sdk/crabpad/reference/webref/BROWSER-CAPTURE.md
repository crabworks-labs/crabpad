# 官方浏览器截图导入

`check-webref.cjs` 的导入路径把独立采集的浏览器帧交给现有 12 条像素/几何判据，再在**本次调用的新空目录**里生成原生帧。它不会用浏览器截图代替原生帧，也不会修改原有跨引擎容差。

## 1. 准备新一轮页面

```text
node packages/crabpad-sdk/crabpad/reference/check-webref.cjs --prepare-browser target/webref-capture-<唯一标签> --base-url http://127.0.0.1:8765/
```

- 目录必须位于当前项目 `target/` 内，且不存在或为空。URL 只接受本机 loopback HTTP。
- 先保存旧 webref 产物到本轮 `prior-build/`，再实际重建五场景；构建前后核对源文件与已安装依赖。
- `capture-manifest.json` 固定本轮身份、五场景 HTML/JS/CSS、六帧 URL 和预期图像路径。`pages/` 是采集用快照，脚本和样式带内容 hash 与 SRI。
- `browser-results.template.json` **不是采集结果**：视口、DPR、标题、采集时间、错误数组、图像 hash 都是空值，导入时必然拒绝。
- 当前输入封印覆盖整个 `ui/node_modules/`，是保守的安装输入集合，**不是最终链接依赖或许可证清单**。依赖变化必须重做采集准备。
- 构建固定使用封印内 `ui/tsconfig.json` 的配置对象，不自动寻找祖先配置；本模式拒绝 `extends`、`references`、`baseUrl`、`paths`、`rootDirs`，以及 `CRABPAD_NODE_MODULES`、`NODE_PATH`、`NODE_OPTIONS`、`ESBUILD_BINARY_PATH` 环境覆盖和祖先替代安装目录。需要这些能力时先扩展可核验的输入合同，不静默读取封印之外的配置。
- 在创建目录、搬动旧产物或启动构建之前，验证捕获目录、构建目录和五个场景目录的所有既有祖先；链接目录即使为空也拒绝。

用仅绑定 loopback 的静态服务器把这个采集目录作为文档根。服务器必须按原字节提供文件，不注入热更新脚本，不覆盖页面 CSS。

## 2. 真实采集

使用官方 Browser Use 打开 manifest 中每条 `frames[].url`。本工具不包含自动浏览器采集器；不要用 shell 启动浏览器、私接 CDP、伪造 DOMRect/DPR、缩放截图来填充证据。

逐帧记录：

1. 真实 `innerWidth/innerHeight` 必须为 `960×560`，真实 `devicePixelRatio` 必须为 `1`。不满足就记阻塞，不改数字。
2. 页面标题必须已变为 `webref <scene>#<frame>`。核对页面错误、拒绝和加载失败；有错误不能填空数组冒充正常。
3. 采集**整个视口**的原始 PNG，保存到 manifest 指定的 `images/<scene>-<frame>.png`。不能用元素裁剪/后处理冒充该视口。当前支持 8-bit RGB 或全部像素 alpha=255 的 RGBA，区块只接受 IHDR、连续 IDAT、IEND，及 IDAT 前唯一合法的 pHYs。调色板、透明色键、动画、gamma/色彩配置、方向等元数据均不在该截图合同内，照记拒绝。
4. 记录实际页面 URL、标题、采集时间及错误列表。用原始 PNG 字节计算 SHA-256。
5. 顶层 `provenance` 填实际浏览器名称、采集方式和时间；每条结果保留对应 manifest 身份与页面 hash。

完成后另存为同目录的 `browser-results.json`，保留空模板供审计。不要覆盖 manifest 或页面来迁就截图。

## 3. 导入和比较

先构建与这些源文件一致的当前产品 release exe/bundle/样式并完成资源清单校验，然后：

```text
node packages/crabpad-sdk/crabpad/reference/check-webref.cjs --browser-results target/webref-capture-<唯一标签>/browser-results.json
```

也可以通过 `CRABPAD_WEBREF_BROWSER_RESULTS` 指向结果文件，显式 CLI 值优先。导入路径不会重建已采页面；没有结果时立即失败，旧 shell/Edge 自动出图路径已移除。

导入前核对：当前源/依赖/构建字节、页面快照、完整六帧、时间、URL/标题、尺寸、PNG CRC/格式/解压上限。缺件、重复、陈旧、错 hash、越界路径、链接资源、错误页面都会失败，且不会启动原生进程。

原生帧每次写 `target/webref/native-<随机后缀>/`；该目录同时保存原始 stdout/stderr。退出码为零**并且**公共 `gateShotUi` 确认唯一完整六场景绿色终态才进入比较。缺少原生帧照记 FAIL，不缩减分母，不复用上一轮 PNG。

## 结论边界

- hash 能发现陈旧/混代/篡改字节，**不是采集来源的数字签名**；`collector` 字段也是来源声明，不自动证明实际调用过官方浏览器。
- `packages/crabpad-sdk/tests/build/webref-browser-results.test.cjs` 中的合成 PNG 只验证导入器与判据区分力，不是 UI 保真证据。
- 本导入合同仅覆盖五场景六帧、DPR 1 的原有 12 条不变量；不等于布局矩阵 102 组、DPR 1.5/2、真实 IME/输入或干净机器验收。
- 工具不替代构建链对 exe/bundle/样式来自当前源码的证明；实际验收必须保留同轮构建日志、输入身份与清单。最新源码的测试通过，不代表旧 release exe 已更新。

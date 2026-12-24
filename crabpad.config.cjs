'use strict'
// CrabPad 业务应用的唯一构建清单：窗口、Rust 产物、随包资产、验收门禁与安装器参数。
// 构建、封印、门禁执行与打包全部由 crabpad-sdk 的 `crabpad-sdk release` 驱动，本仓库不再保留平行脚本。

module.exports = {
  entry: 'ui/src/main.ts',
  app: {
    identifier: 'com.crabpad.editor',
    name: 'CrabPad',
    version: '0.1.0',
  },
  window: {
    title: 'CrabPad',
    width: 1080,
    height: 720,
    decorations: false,
    center: true,
    visible: false,
  },
  rust: {
    manifest: 'Cargo.toml',
    // 随包发布的 exe 只有一个：`crabpad.exe`（首个即包名里的可执行文件）。
    binaries: ['crabpad'],
    // 检查器编进 target/release 供门禁与资产准备使用，但它不进用户分发包。
    tools: ['crabpad-check'],
    tests: [
      'crabpad',
      'crabpad-app',
      'crabpad-check',
      'crabpad-editor',
      'crabpad-meeting',
      'crabpad-plugins',
      'crabpad-store',
      'crabpad-text',
      'crabpad-workspace',
    ],
    runArgs: ['--root'],
  },
  assets: {
    // 打包前先让检查器核对 ASR 资产清单与哈希，缺件在 staging 之前就点名。
    steps: [
      {
        name: 'ASR 资产校验',
        command: 'crabpad-check.exe',
        args: ['asr-assets', '--asr-root', 'assets/asr/approved/v1', '--root', '.'],
      },
    ],
    trees: [
      {
        source: 'assets/asr/approved/v1',
        destination: 'asr',
        // .mimosa 是本地缓存，分片目录由 asr-assets 校验后并入整体模型，二者都不随包。
        skip: ['.mimosa', 'model.int8.onnx.parts'],
        require: [
          'models/sensevoice-small/model.int8.onnx',
          'runtime/win-x64/v1.13.8/onnxruntime.dll',
        ],
      },
      // 语言高亮插件整棵拷进包的 plugins/（`assets.plugins` 只做校验，不负责复制）。
      { source: 'ui/public/plugins', destination: 'plugins' },
    ],
    files: [{ source: 'installer/package-README.md', destination: 'README.md' }],
    texts: [
      { destination: 'Data/portable.marker', content: 'CrabPad portable (V-line test package)\n' },
    ],
    // 每个插件目录都必须带 id 与目录名一致的 plugin.json，缺件在打包时点名失败。
    plugins: [
      { source: 'ui/public/plugins/crabpad-lang-config', destination: 'plugins/crabpad-lang-config' },
      { source: 'ui/public/plugins/crabpad-lang-cpp', destination: 'plugins/crabpad-lang-cpp' },
      { source: 'ui/public/plugins/crabpad-lang-csharp', destination: 'plugins/crabpad-lang-csharp' },
      { source: 'ui/public/plugins/crabpad-lang-go', destination: 'plugins/crabpad-lang-go' },
      { source: 'ui/public/plugins/crabpad-lang-java', destination: 'plugins/crabpad-lang-java' },
      { source: 'ui/public/plugins/crabpad-lang-json', destination: 'plugins/crabpad-lang-json' },
      { source: 'ui/public/plugins/crabpad-lang-log', destination: 'plugins/crabpad-lang-log' },
      { source: 'ui/public/plugins/crabpad-lang-lua', destination: 'plugins/crabpad-lang-lua' },
      { source: 'ui/public/plugins/crabpad-lang-markdown', destination: 'plugins/crabpad-lang-markdown' },
      { source: 'ui/public/plugins/crabpad-lang-php', destination: 'plugins/crabpad-lang-php' },
      { source: 'ui/public/plugins/crabpad-lang-python', destination: 'plugins/crabpad-lang-python' },
      { source: 'ui/public/plugins/crabpad-lang-rust', destination: 'plugins/crabpad-lang-rust' },
      { source: 'ui/public/plugins/crabpad-lang-shell', destination: 'plugins/crabpad-lang-shell' },
      { source: 'ui/public/plugins/crabpad-lang-sql', destination: 'plugins/crabpad-lang-sql' },
      { source: 'ui/public/plugins/crabpad-lang-svg', destination: 'plugins/crabpad-lang-svg' },
      { source: 'ui/public/plugins/crabpad-lang-web', destination: 'plugins/crabpad-lang-web' },
      { source: 'ui/public/plugins/crabpad-lang-xml', destination: 'plugins/crabpad-lang-xml' },
    ],
  },
  verifyGates: [
    { name: '桥通道预检', command: 'crabpad-check.exe', args: ['check-bridge'] },
    { name: '整壳装载验收', command: 'crabpad-check.exe', args: ['check-app'] },
    { name: '内核桥链路', command: 'crabpad-check.exe', args: ['check-kernel'] },
    { name: '文档仓装载', command: 'crabpad-check.exe', args: ['check-stores'] },
    { name: '业务桥对账', command: 'crabpad-check.exe', args: ['coverage-bridge'] },
    { name: '业务桥可达性', command: 'crabpad-check.exe', args: ['coverage-reach'] },
    { name: '台账完整性', command: 'crabpad-check.exe', args: ['ledger-complete'] },
    { name: '样式表对账', command: 'crabpad-check.exe', args: ['coverage-sheet'] },
    { name: 'ASR 资产清单', command: 'crabpad-check.exe', args: ['check-asr'] },
    {
      name: 'ASR 中文识别',
      command: 'crabpad-check.exe',
      args: ['check-asr', '--wav', 'assets/asr/fixtures/zh-verify-16k.wav', '--lang', 'zh', '--expect', '乡村振兴'],
    },
    { name: '覆盖率工具口径', command: 'python', args: ['tools/check/check-coverage-tools.py'] },
    {
      name: 'UI 类型检查',
      command: 'node',
      args: ['ui/node_modules/vue-tsc/bin/vue-tsc.js', '--noEmit', '--project', 'ui/tsconfig.typecheck.json'],
    },
  ],
  // Node 测试目录由 SDK 统一发现与执行（文件级回执，不到 100% 不算过）。
  nodeTests: { roots: ['tests', 'ui/tests'] },
  licenses: {
    approval: 'assets/licenses/crabpad-distribution-approval.json',
    sources: 'assets/licenses/sources.json',
    assetIndex: 'assets/licenses/asset-license-sources.json',
    declared: ['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem'],
  },
  installer: {
    language: 'installer/ChineseSimplified.isl',
    readme: 'installer/package-README.md',
    icon: 'assets/crabpad.ico',
    // 高熵 ASR 权重不压：Inno Setup 的 lzma2 对 onnx/dll 几乎无收益却拖长编译与安装。
    // 声明的是包内相对子树，SDK 的安装器生成器据此出 `nocompression` 条目。
    uncompressed: ['asr'],
    compile: true,
  },
  build: {
    maxRunMinutes: 10,
    minFreeMemoryMb: 4096,
    // 前端依赖只装在 ui/（单入口视图层的私有 node_modules），SDK 的 NativeProject 从这里解析
    // esbuild / naive-ui / vue，并以 ui/package-lock.json 锁版本。
    nodeModules: 'ui/node_modules',
    // Concurrency (cargoJobs / rustTestThreads / nodeTestWorkers) is derived from this machine's
    // RAM and cores when left unset; set a key here to pin it. The memory reserve above stays the guard.
  },
}

# 文件类型图标源（CrabPad Fluent v2 图标族）

CrabPad 文件类型关联图标 SVG 源。v2（2026-08-31）起为自研 **Fluent 图标族**，
与主图标（assets/crabpad-logo.svg「珊瑚曜石」）同一设计语言：
**类型色对角渐变底板（rx 22%）+ 白色粗符号 + 顶部 22% 高光**。

| 文件 | 底板渐变 | 符号 | 用途 |
|---|---|---|---|
| txt.svg | #60A5FA → #2563EB（蓝） | 大写 T | .txt 关联图标 |
| log.svg | #34D399 → #059669（绿） | 终端 >_ | .log 关联图标 |
| sql.svg | #FBBF24 → #D97706（琥珀） | 三层圆柱 | .sql 关联图标 |
| md.svg | #A78BFA → #7C3AED（紫） | M▼ | .md 关联图标 |
| json.svg | #FDE047 → #CA8A04（黄） | 花括号 { } | .json 关联图标 |
| jsonc.svg | #99F6E4 → #0F766E（青绿） | 花括号 { } + 注释斜线 | .jsonc 关联图标 |
| xml.svg | #FDBA74 → #EA580C（橙） | 自闭合尖括号 < / > | .xml 关联图标 |
| svg.svg | #BEF264 → #4D7C0F（黄绿） | 圆角框 SVG 字样 | .svg 关联图标 |

再生成 ICO 产物（assets/crabpad-*.ico）与主图标全家桶：

```sh
# 主图标（满幅珊瑚底板，N2 起四边无留白）
python packages/crabpad-sdk/crabpad/tools/generate/gen-icon.py --svg assets/crabpad-logo.svg \
    --ico assets/crabpad.ico --png-dir assets/icons --png-prefix crabpad \
    --sizes 16,32,48,64,128,256,512
# 文件类型图标同理（逐语言 svg → assets/crabpad-<类型>.ico）
python packages/crabpad-sdk/crabpad/tools/generate/gen-icon.py --svg assets/icons/txt.svg --ico assets/crabpad-txt.ico --sizes 16,32,48,64,128,256
```

要求：Edge（系统自带）+ Python 3 标准库（不需要 Pillow）。渲染走 Edge headless
（Chromium SVG 引擎，透明背景），类型图标逐尺寸独立渲染保证 16px 锐利，
六尺寸（16/32/48/64/128/256）封包。`packages/crabpad-sdk/crabpad/tools/generate/gen-icon.py` 自带**满幅断言**：
画稿四边一旦退回留白（旧主图标底板是 240/256），任务栏上就会比邻座应用小一圈
（N2），脚本直接 FAIL 而不是静默产出一套小图标。ICO/PNG 产物已随仓库提交，
离线 cargo 构建不依赖 Python。

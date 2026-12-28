# ScreenTime UI 设计系统（DESIGN.md）

> 版本：v1.0（已确认）
> 日期：2026-12-28
> 产品：ScreenTime 1.0.2 · Windows 10/11 x64 · Tauri 2 + WebView2 · 原生 HTML/CSS/JS（无框架、无 CDN、无外部字体）
> 业务基线：`docs/SPEC.md`、`README.md`、v1.0.2 改动规划（桌面 `ScreenTime-改动规划-v1.0.2.md`）
> 说明：本文是 UI/UX 设计规范，不替代 `docs/SPEC.md`（实现/架构规范）。本文位于仓库根目录 `DESIGN.md`，于 2026-12-28 经用户全部确认，后续实现以此为实现基线。

## 0. 决策总表

| 类别 | 状态 | 结论 |
| --- | --- | --- |
| 1 参照物与气质 | 已定 | A · Apple Native Experience 精修延续 |
| 2 平台惯例 | 已委托 | 系统标题栏 + Windows 桌面键鼠习惯 |
| 3 色彩 | 已定 | C1 · 靛蓝延续（浅 + 深） |
| 4 字体与字阶 | 已定 | T1 · iOS 系统无衬线精修 |
| 5 间距与密度 | 已定 | D1 · 舒适桌面 |
| 6 形状语言 | 已定 | R1 · iOS 柔和圆角 |
| 7 动效与反馈 | 已定 | M1 · 克制 iOS |
| 8 布局骨架 | 已定（2026-12-29 调整） | 顶栏仅保留设置/退出；设置 5 分区：通用 → 采集与通知 → 数据 → 应用管理 → 关于；主面板保留现有骨架；行式应用列表；设置分区卡片 + 列表/表单 |
| 9 关键状态 | 已定 | 温和内联状态；行内校验 + 原生确认 |
| 10 反目标 | 已委托 | 业务底线默认避免 |
| 11 范围 | 已定 | 全界面 + 设置视图（v1.0.2 口径） |

## 1. 参照物与气质

**方向 A · Apple Native Experience 精修延续**（来源：ui-ux-pro-max `apple-native-experience` + 现有 `ui/style.css` tokens）。

- 保留现有 iOS Screen Time 的 DNA：柔和卡片、大圆角、靛蓝英雄区、轻阴影、胶囊分段控件；在其上做精修而非推倒重来。
- 气质关键词：安静、健康感、熟悉、轻盈、内容优先；避免过度装饰（见反目标）。
- 探索过但未采用的对照方向（临时样张，仅存在于临时目录，不入库）：B Fluent 2、C Swiss、D Bento、E E-Ink/Paper、F Material 3、G Glass/Aurora、H–K daisyUI 主题、L–N Tremor、O–Q Framework7、R–S Puppertino。

## 2. 平台惯例（已委托）

- Windows 10/11 x64、WebView2；保留系统原生标题栏与窗口按钮（`tauri.conf.json` 的 `decorations: true` 不动，不引入无边框/Mica）。
- 主题支持三态：**跟随系统（默认）/ 浅色 / 深色**，在设置页「通用」最上方用下拉选择，即时生效并持久化；选浅/深时同步原生窗口标题栏（Tauri `window.set_theme`），选跟随系统时交回系统并实时响应 `prefers-color-scheme`。
- 桌面键鼠交互：hover、`:focus-visible`、Esc 关闭对话框；不做移动端手势、底部导航、手机布局。
- 窗口 1180×860、最小 960×620 保持；内容区在 960–1440 窗口宽度自适应。
- 系统字体全部本地可用，不新增字体文件、不引入 CDN。

## 3. 色彩（C1 · 靛蓝延续）

### 3.1 语义 tokens

| Token | Light | Dark | 用途 |
| --- | --- | --- | --- |
| `--bg` | `#F2F2F7` | `#0F0F12` | 页面背景 |
| `--surface` | `#FFFFFF` | `#1C1C22` | 卡片/分组背景 |
| `--surface-2` | `#E9E9EF` | `#26262D` | 次级表面、空轨道、悬停底 |
| `--text` | `#1C1C1E` | `#F2F2F7` | 主文字 |
| `--text-2` | `#6E6E73` | `#A1A1AA` | 次级文字 |
| `--text-3` | `#9A9AA0` | `#6E6E78` | 辅助/说明文字 |
| `--separator` | `rgba(60,60,67,.10)` | `rgba(255,255,255,.09)` | 1px 分隔、卡片描边 |
| `--primary` | `#5856D6` | `#7B79FF` | 主色（按钮、选中、进度） |
| `--primary-strong` | `#4B49C9` | `#8B89FF` | 主色 hover/pressed 深阶 |
| `--primary-soft` | `rgba(88,86,214,.12)` | `rgba(123,121,255,.18)` | 软标签底、选中行底、提示条底 |
| `--on-primary` | `#FFFFFF` | `#FFFFFF` | 主色上的文字 |
| `--selection` | `#FF9F0A` | `#FFB340` | 时间轴选中态/重点强调 |
| `--success` | `#34C759` | `#30D158` | 正常/建议 good |
| `--info` | `#32ADE6` | `#64D2FF` | 信息/建议 info |
| `--danger` | `#FF3B30` | `#FF453A` | 危险/错误填充、图标、退出 |
| `--danger-ink` | `#C62828` | `#FF6961` | 错误文字、破坏性文字（满足 ≥4.5:1） |
| `--hero-gradient` | `linear-gradient(135deg, #6D6AF7 0%, #5856D6 46%, #4B49C9 100%)` | 同左（白字） | 今日使用 Hero |

- 保留现有 `--indigo / --indigo-2 / --indigo-3 / --teal / --green / --amber / --red` 作为上述语义 token 的别名，减少回归面。
- 深色主色由 `#5856D6` 提亮为 `#7B79FF` 用于文字/图标/进度，确保深色底 ≥4.5:1；验收时用对比度脚本校验所有文本组合。
- 来源：现有 `ui/style.css` + ui-ux-pro-max `apple-native-experience`；未采用 C2 Apple 系统蓝、C3 薄荷青绿 + 暖橙。

### 3.2 主题模式与 tokens 选择器

- 主题由 `html[data-theme]` 控制：`system`（默认）/ `light` / `dark`；`color-scheme` 随主题同步。
- 浅色 tokens：`:root, :root[data-theme="light"]`；深色 tokens：`:root[data-theme="dark"]`，以及 `@media (prefers-color-scheme: dark)` 下的 `:root[data-theme="system"]`。
- 持久化：`settings.theme`（`system/light/dark`，默认 `system`）；`get_settings` 返回 `theme`，`set_theme` 写入并同步原生标题栏。
- 启动防闪烁：外部 `ui/theme-init.js` 在 CSS 加载前从 `localStorage` 读取缓存设置 `data-theme`；`get_settings` 返回后以数据库值为准再校准一次。

## 4. 字体与字阶（T1 · iOS 系统无衬线精修）

### 4.1 字体栈（全部系统字体）

- Display/标题：`-apple-system, "SF Pro Display", "Segoe UI Variable Display", "Segoe UI", "Microsoft YaHei UI", sans-serif`
- Body/正文：`-apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", "Microsoft YaHei", sans-serif`
- 数字：统一 `font-variant-numeric: tabular-nums`；不单独使用等宽字体族。
- 来源：ui-ux-pro-max `apple-native-experience`（system typography）+ 现有 `style.css`；`typography: Chinese Simplified`（Noto Sans SC）因需内嵌字体（本机 VF 约 17MB）且需修改 SPEC 的无外部字体约定而不采用。

### 4.2 字阶

| 角色 | 字号 | 字重 | 字距 / 行高 | 用途 |
| --- | --- | --- | --- | --- |
| Hero | 48px | 600 | -1.2px / 1.05 | 今日/本周/本月总时长 |
| Page title | 28px | 700 | -0.5px / 1.2 | 面板/设置视图大标题 |
| Section | 16px | 600 | 0 / 1.3 | 卡片标题、分区标题 |
| Card title | 15px | 600 | 0 / 1.35 | 子卡片标题、应用名 |
| Body | 14px | 400 | 0 / 1.5 | 正文、列表次要行 |
| Secondary | 12px | 400 | 0 / 1.4 | 辅助说明、标签 |
| Caption | 11px | 400 | 0 / 1.3 | 时间刻度、脚注 |
| Micro label | 10px | 500 | 0 / 1.2 | 仅限图表刻度、角标（禁止作为正文） |

## 5. 间距与密度（D1 · 舒适桌面）

- 基准单位 4px，8pt 节奏。
- 间距梯度：`4 / 8 / 12 / 16 / 20 / 24 / 32`。
- 页面左右内边距 24px；顶部 24px、底部 44px；卡片内边距 18–20px（紧凑小卡 14–16px）；卡片间距 16–18px；列间距 18px。
- 常规可点击列表行最小高度 40px（应用行沿用 40px 图标 + 上下 9px 内边距）；主要按钮高度 36px（小按钮 32px）；相邻可点击元素 ≥8px 间距。
- 内容最大宽 1160px 居中；窗口 960–1440 自适应；小于 980px 时双列退化为单列（沿用现有断点逻辑）。
- 来源：ui-ux-pro-max `apple-native-experience`（`--space-unit: 4px`、8pt-aligned spacing）+ 现有 `style.css`。

## 6. 形状语言（R1 · iOS 柔和圆角）

| 元素 | 圆角 | 阴影 / 描边 |
| --- | --- | --- |
| 卡片 / 指标卡 / 列表容器 | 20px（指标卡可用 18px） | Light `0 8px 24px rgba(28,28,30,.07)`；Dark `0 10px 30px rgba(0,0,0,.35)`；可选 1px `--separator` 描边 |
| Hero 大卡 | 24px | Light `0 12px 30px rgba(88,86,214,.28)`；Dark `0 10px 30px rgba(0,0,0,.35)` |
| 按钮 / 状态 chip / 分类标签 | 胶囊 999px | 轻描边 `--separator`，无重阴影 |
| 应用图标底 | 10px | 无 |
| 输入框 / 下拉 / 表单控件 | 12px | 1px `--separator`；focus ring 2px `--primary` + 2px offset |
| 时间轴柱 / 迷你进度条 | 8px / 999px | 柱顶圆角 8px；进度条全圆角 |
| 设置视图内分组卡片行 | 14–16px 容器；行间 1px 内缩分隔线 | 分组卡片沿用卡片阴影 |

- 来源：现有 `style.css`（22/26/999/9）+ ui-ux-pro-max `apple-native-experience`（控制圆角 10–16px、restrained borders/shadows）。

## 7. 动效与反馈（M1 · 克制 iOS）

| Token | 值 | 用途 |
| --- | --- | --- |
| `--motion-hover` | `180ms ease-out` | hover 背景/颜色/描边 |
| `--motion-press` | `120ms ease-out` | 按钮按下 `transform: scale(.97)` |
| `--motion-surface` | `200ms ease` | 分段控制切换、卡片展开 |
| `--motion-bar` | `320ms cubic-bezier(.22,1,.36,1)` | 时间轴柱高度、进度条 |
| `--motion-toast` | `240ms ease` | Toast 淡入淡出 |
| `--lift-hover` | `0` | 默认 hover 不位移 |

- 只对 `transform`、`opacity`、`background-color`、`border-color`、`box-shadow`（必要时）做过渡；不动画化 layout 属性（时间轴柱高度延续现有实现）。
- 动效必须有意义：hover 反馈、当前选中、面板展开、Toast；无入场动画、无视差、无装饰性循环动画（系统状态 spark 除外）。
- `@media (prefers-reduced-motion: reduce)`：全部过渡与柱状高度动画降为 `0.01ms` 或取消，不改变最终状态；骨架屏 shimmer 改为静态底。
- 焦点：`focus-visible` 2px 主色 outline + 2px offset；所有操作可点击/键盘完成；Toast `role="status"`；对话框原生 focus 管理由 dialog 插件负责。
- 来源：ui-ux-pro-max `apple-native-experience`（150–300ms ease-out）+ `ux` Reduced Motion + `gsap` Hover Micro-interaction 150–200ms。

## 8. 布局骨架

### 8.1 应用外壳与导航

- 采用 **顶栏 + 设置内左侧分区**：顶栏保留品牌区与操作区，操作区只保留「设置」chip；退出只保留在托盘右键菜单（避免常驻后台应用在面板内误点退出）；暂停采集、开机自启、数据目录全部收进设置视图。主面板与设置视图在同一窗口内整页切换（不新增路由，不改 5s/2s/30s 轮询与 `visibilitychange` 逻辑）。
- 主面板内容最大宽 1160px 居中，页面内边距 24px。
- 设置视图为两栏：左侧窄分区导航（约 180–200px）列出 5 个分区——**通用 / 采集与通知 / 数据 / 应用管理 / 关于**，并提供「返回面板」；右侧为分区内容，内容区最大宽约 880px。顶栏仍保留。
- 状态：`view = "panel" | "settings"`；进入设置默认落在「通用」分区（记住上次停留分区）；「应用管理」页内二级切换默认「应用规则」。

### 8.2 主面板骨架（保留现有骨架并精修）

```text
.app (max 1160, padding 24)
  header.topbar（品牌图标 40 + 标题 20/600 + statusLine 12；右侧 chip：设置）
  section.hero（渐变卡 24 圆角：范围标题 / Hero 48/600 / 前台+后台说明；右侧分段控制 24 小时 / 7 天 / 30 天）
  section.card.timeline（标题 + 提示；柱子；图例：前台 / 已选中 / 无使用 / 尚未发生）
  section.metrics（4 列：在电脑前 / 前台时长 / 后台时长 / 打开次数；<980px 退化为 2 列）
  .columns（桌面 1.55fr : 1fr，gap 18）
    .col-main：应用列表卡（行式列表 + 点击展开 64px 详情图）
    .col-side：系统状态卡（双环 + spark）、通知来源卡、建议卡
  .toast（底部居中）
```

- 信息字段、文案口径、点击筛选（`sel` 切换）、应用展开详情、滚动位置恢复、图标就地异步更新、`<980px` 单列折叠、Hero 总量不随 `sel` 变化，全部保留现有行为。
- 只按第 3–7 节 tokens 精修卡片圆角/阴影、间距、字阶、动效与色彩。
- 主面板内容栈 `#panelContent` 使用纵向 flex + `gap: 16px`，保证 hero / 时间轴 / 指标 / 双列之间的垂直间距；根元素 `html { scrollbar-gutter: stable }`，避免主页与设置页切换时因滚动条显隐产生横向跳动。

### 8.3 应用列表与详情

- **行式列表 + 展开详情图**：沿用现有应用行结构（40px 图标 + 名称 + 分类标签 + 进度条 + 右侧时长/副信息），点击展开 64px Canvas 详情图，再点收起。
- 分类标签使用分类颜色圆点/浅底；自定义分类颜色来自 `categories.color`；内置分类用固定色。后台应用显示「后台」标签。
- 不做行内操作菜单；规则/分类统一在设置视图中管理。

### 8.4 设置视图内部布局（分组卡片 + 列表/表单）

- 每个分区由 **分组卡片行**（左图标 + 标题/说明，右开关/值/chevron）与 **列表/表单** 组成，沿用 iOS 设置与现有卡片气质：

| 分区（顺序） | 内容与内部排序 |
| --- | --- |
| 1 通用 | 主题（下拉选择：跟随系统 / 浅色 / 深色，默认跟随系统，即时生效并同步标题栏）→ 采集状态（开关行：开=采集中、关=已暂停；行内保留绿/红点 +「采集线程运行中/未运行」+「采集中/已暂停」文案；异常时开关仍可切换）→ 开机自启（开关行）。暂停时主面板提示条仍带快捷「恢复采集」。 |
| 2 采集与通知 | 采集窗口标题开关（默认关，带说明与本地存储提示）→ 暂停通知采集开关（不影响时长统计）。 |
| 3 数据 | 卡片一「存储与导出」：保留期（数字输入框 0=永久保留、否则 ≥30 天 + 显式保存按钮，保存后立即清理一次）→ 导出全部历史（loading 态）→ 备份数据（快照）→ 数据目录（路径 + 打开数据目录按钮）；卡片二「危险操作」置底（红色）：立即清理 → 恢复备份（二次确认后重启）。 |
| 4 应用管理 | 页内二级切换「应用规则（默认）/ 分类」。应用规则：新建表单（类型选择、从已记录应用下拉或手输 exe 并按小写归一、值：分类下拉 / 显示名 / 合并目标下拉）+ 已有规则列表（删除/撤销合并/忽略恢复）；分类：内置 8 个分类固定只读展示 + 自定义分类列表（颜色点、名称、编辑/删除）+ 新增/编辑表单（名称 + `<input type="color">`）；删除被引用分类时提示并同步删除其 category 规则。严格唯一与校验规则见第 9 节与业务文稿。 |
| 5 关于 | 版本号 1.0.2 → 隐私说明（所有数据仅本机 SQLite、不联网、无遥测、无账号、窗口标题默认不采集）；不重复展示数据目录，不引入联网链接。 |

### 8.5 表单与反馈

- 输入框/下拉：圆角 12、1px `--separator`、`--surface` 背景、可见 label；focus ring 2px `--primary` + 2px offset。
- 错误信息显示在对应字段下方（`--danger-ink`），附 `aria-describedby`；成功保存以 Toast 反馈。
- 按钮 loading 时禁用并显示 CSS spinner（无外部资源）；失败/成功均有明确文案。
- 不可逆操作（恢复备份、立即清理、删除被引用的自定义分类）使用 dialog 插件原生 message confirm 二次确认；文件选择使用同一插件原生对话框。

## 9. 关键状态（温和内联状态 + 行内校验 + 原生确认）

| 状态 | 触发 | 表现 |
| --- | --- | --- |
| 首次加载 | 首次调用 `dashboard` 未返回 | `statusLine` 显示「正在读取本机数据…」；主区显示轻量卡片骨架（超过约 300ms 才出现，避免闪烁；reduced-motion 下静态底）；无全屏遮罩。 |
| 后续刷新 | 5s/2s 定时刷新 | 静默更新并保留旧数据直至新数据返回；不显示 spinner、不清空列表、不跳动滚动位置。 |
| 空数据 | 当前范围无记录 | 卡片内温和文案：应用列表「这个时段还没有记录到使用数据。」；时间轴零柱；通知来源「这段时间没有收到通知。」；不伪造示例数据。 |
| 低数据建议锁定 | 有效日 <3 | 沿用现有锁定文案与样式（「再用 N 天才能给建议」），按新 tokens 精修。 |
| 暂停采集 | `paused=true` | 设置 → 通用 的「采集状态」开关切到关（文案变「已暂停」）；`statusLine` 显示「采集已暂停」；主区顶部显示一条 `--primary-soft` 底浅色提示条，含说明「采集已暂停，休息时间不会计入」与快捷「恢复采集」按钮；历史数据保持可见。 |
| 空闲 / 锁屏 / 睡眠 | OS 行为 | 界面不额外弹层或报错；采集按 SPEC 暂停计时，恢复后下一轮刷新自然更新。 |
| 采集异常 | `collector_alive=false` 或 IPC 读取失败 | `statusLine` 用 `--danger-ink` 警示文字显示「采集未运行」/「读取失败：…」；系统状态卡提示「采集未运行」；主区顶部提示条（危险浅底）说明采集异常；不自动弹 Toast；保留最后一次成功数据。 |
| 规则/分类校验 | 新建/编辑规则或分类 | 字段下方即时行内错误：exe 格式/空值、同类型重复、合并自合并/目标已被合并/链式合并、忽略与合并冲突、内置分类不可改名删除、重名分类；非法时禁用保存；删除被引用分类需确认。 |
| 导出 / 备份进行中 | 点击导出或备份 | 按钮 loading + 文案「正在导出…」/「正在备份…」并禁用防重复；原生对话框取消则不提示；成功/失败以 Toast 明示。 |
| 恢复备份 | 选择备份文件 | 先校验完整性/版本：无效则错误提示且不改动当前库；有效则原生确认（说明将覆盖当前数据、已自动备份当前库）→ 关闭连接并替换 → 提示「恢复完成，正在重启…」后重启；失败保留当前库并提示。 |
| 危险操作 | 立即清理 / 恢复 / 删除被引用分类 | 原生 message confirm，说明后果与可否撤销；清理完成 Toast 显示删除范围/剩余状态。 |
| 深色模式 | 系统切换 | 全部 tokens 按 `prefers-color-scheme` 切换，无额外主题开关；弹层/提示条/错误态/骨架全部有深色值，对比度 ≥4.5:1。 |
| 键盘 / 辅助 | Tab / Shift+Tab / Esc | 所有控件可 Tab 到达，`:focus-visible` 2px 主色 ring；Esc 关闭原生 dialog；Toast `role="status"`；禁用态 `aria-disabled`。 |
| 减弱动效 | `prefers-reduced-motion: reduce` | 过渡与柱状高度动画全部降为 `0.01ms` 或取消；不改变任何最终状态。 |

## 10. 范围（全界面 + 设置视图）

- 覆盖：主面板 + v1.0.2 设置视图（通用 / 采集与通知 / 数据 / 应用管理 / 关于）。
- 功能口径严格按 v1.0.2：不加入 v1.1 的网站统计、提醒、番茄钟、托盘实时显示、双语等；仅 Windows 桌面窗口（浅 + 深），不做移动端/手机布局。
- 业务约束（来自 v1.0.2 规划，供实现遵循）：
  - 设置视图为独立整页视图（同窗口、不新增路由）；默认关闭标题采集；暂停通知采集为独立开关；保留期默认 0=永久保留，可设 ≥30 天并在变更后立即清理一次；导出固定全部历史（`summary.csv` + `sessions.csv` + `export.json`，通知不导出）；导出/备份/恢复使用官方 dialog 插件原生对话框；恢复前先校验并自动备份当前库，再替换并经确认后重启；`--export` 为无头 CLI。
  - 规则仅按 exe 名匹配；同一 exe 每类最多一条；ignore 优先于 merge → rename → category；合并禁止链式/自合并，可撤销；内置 8 个分类固定不可改名/删除，自定义分类可增删改（名称 + 颜色）。
  - 规则/分类只在设置视图管理，主面板应用行不加操作菜单；点击应用行只展开详情图。
  - 面板现有信息不得丢失：Hero 总量不随 `sel` 变化、时间轴点击筛选、4 项指标、应用列表 + 展开详情、系统状态、通知来源、建议引擎锁定/最多 4 条、暂停/自启/数据目录/退出、toast。

## 11. 已委托（跳过 = 采纳默认）

- **平台惯例**：系统标题栏 + 桌面键鼠习惯（见第 2 节）。
- **反目标**：业务底线默认避免——无云/账号/登录暗示；无外部字体/CDN；不做移动端/底部导航；不游戏化、不用焦虑红惩罚用户；不用 emoji 当图标；不加 v1.1 功能；浅/深双主题对比度 ≥4.5:1；支持 `prefers-reduced-motion`；保持零联网姿态。

## 12. 用户确认记录（2026-12-28 全部确认）

- [x] 本 `DESIGN.md` 作为唯一 UI 设计基线，已落盘仓库根目录 `DESIGN.md`。
- [x] 第 3–7 节最终 tokens（含新增 `--danger-ink`）定稿。
- [x] 第 8 节布局骨架（顶栏 + 设置内左侧分区；设置默认落在「采集」分区）确认。
- [x] 第 9 节关键状态与文案（暂停提示条、采集异常提示条、恢复重启提示、危险操作确认范围）确认。
- [x] 第 10 节范围与业务约束确认（规则/分类只在设置视图管理；不改动现有面板交互与轮询时序）。
- [x] 第 11 节已委托项（平台惯例、反目标）按默认执行。

- [x] 2026-12-29 追加确认：设置页「通用」新增主题下拉（跟随系统/浅色/深色），默认跟随系统，手动模式同步 Windows 标题栏；不增加强调色/自定义主题。

> 后续实现以本文件为 UI 基线；功能与架构口径以 `docs/SPEC.md` 与 v1.0.2 规划为准。

## 13. 参考与临时样张

- 样张（未入库，位于 `C:\Users\liyi\AppData\Local\Temp\opencode\screentime-ui\`）：`round1-style.html`（A–C）、`round1b-style.html`（D–G）、`round1c-daisyui.html`（H–K）、`round1d-tremor.html`（L–N）、`round1e-framework7.html`（O–Q）、`round1f-puppertino.html`（R–S）、`round2-tokens.html`（C/T/D/R/M tokens）。
- 数据来源：`ui-ux-pro-max`（apple-native-experience、Chinese Simplified typography、Productivity Tool/Healthcare/Spatial OS colors、data-dense-dashboard、ux Reduced Motion、gsap hover）；仓库 `docs/SPEC.md`、`ui/style.css`、`ui/index.html`、`ui/app.js`；daisyUI 5 / Tremor 3.18.7 / Framework7 9.4.0 / Puppertino 2.0.0 源码 tokens（仅用于已排除的探索样张）。

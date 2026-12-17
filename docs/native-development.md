# Githly 原生开发进度

当前 Cargo 版本为 0.1.16。自动 CI 和标签发布的目标是 Windows x64。

## 技术与构建

- 固定 Rust 1.99.1 和 NSH 0.10.0。Windows 使用 MSVC，Linux 使用 GTK 4.14 或更高版本。
- 系统 Git CLI，异步读取；不内置 Git，不引入 libgit2。
- 日常使用 `cargo build` / `cargo run`。Windows 单文件发布使用 `./scripts/build-windows.ps1` 静态链接 C 运行库并裁剪 NSH 宿主注册表。
- Cargo 使用默认 CPU 并发，没有固定 jobs 限制。
- Windows 图标和版本信息由 `build.rs` 嵌入 EXE。
- Windows 标题栏用 NSH `TitleBar`，项目、工作树及分支选择器共用同一行。系统处理窗口按钮、拖动与贴靠。
- Windows 宿主关闭默认特性，`nsh-base/editor` 提供 DiffView，`nsh-core/svg` 提供 SVG 尺寸读取和受限渲染。界面只嵌入实际使用的 Lucide SVG 图标，使用 NSH 原生 `Svg` 显示。用 `cargo tree --locked --target x86_64-pc-windows-msvc -e normal` 检查发行依赖。
- NSH 0.8.1 的 `nsh-base` 会编译 `markdown`。对 18,622,976 字节的 Windows Release 进行机器码一致的对照构建后，未发现 Markdown 解析器或 TextView 渲染器。DiffView 会复用文本样式并保留 Markdown 文件类型信息。该构建保留了一个由 `markdown` 实例化的通用 `Vec<(String, String)>` 析构函数，NSH 网络代码也调用它。
- 同一静态 CRT 配置下，移除 Windows 宿主的默认控件注册后，EXE 降至 18,113,024 字节。纯 Rust 引擎再跳过 JS 模块注册后，EXE 降至 16,845,312 字节。CI 直接在发行 EXE 中检查 `AccordionItem` 和 WebSocket 模块的完整类型名，防止这些注册代码重新进入成品。
- 文本补丁直接传给 NSH `DiffView`，启用 `editor` 以显示双栏差异、自动换行、行号和行内改动。图片对比的两侧各使用一个 `Image`，透明区域使用 `ColorSwatch` 的棋盘格。[DiffView](https://nsh.dev/elements/diff-view/) · [Image](https://nsh.dev/elements/image/)
- 工作区的分组文件使用 `Tree`，提交历史和详情文件使用 `list`，可拖动分栏使用 `ResizablePanel`。设置使用 `Dialog`、`Tabs`、`RadioGroup` 和 `Switch`。提交关系图按可见行绘制 Git 父子关系。发行包携带 [NSH 许可证](../assets/licenses/NSH-LICENSE-APACHE)。

### NSH 0.10 的组件分工

| 功能 | 使用的上游能力 | Githly 负责的部分 |
| --- | --- | --- |
| 标题栏和工具栏 | 图标按钮直接承载 `Tooltip` 和无障碍名称，普通 `Button` 直接接收文字。设置提示通过 `key_label` 显示当前平台的组合键 | 按钮的图标、文案和动作 |
| 分支和工作树选择器 | `Select` 负责打开菜单、选中状态和键盘导航 | 新版弹层默认与触发按钮同宽。应用按窗口可用空间设置弹层的最小和最大宽度，给分支名和工作树路径留出空间 |
| 工作区文件树 | `TreeItem::expandable` 将空分组标记为文件夹，`Tooltip` 显示文件路径 | 已跟踪和未跟踪标题按滚动位置同时吸附。行移出或在静止指针下移动时，取消已打开及等待中的路径提示 |
| 提交历史 | Rust `list()` 按可见行挂载内容，通过 `on_prefetch` 和 `on_load_more` 通知应用续载 | 按 Git 父子关系排列图线，分批读取提交，按提交 ID 恢复选择 |
| 提交搜索和 Git 检测 | `async_computed` 跟踪搜索词和提交快照，`Resource` 管理 Git 检测结果、加载状态和错误 | 搜索等待输入停顿 130 毫秒后在后台扫描。检测通过后才保存新 Git 路径 |
| 分栏和提示 | `ResizablePanel` 支持 Tab 聚焦分隔线和方向键调整尺寸，`Toast` 支持指定无障碍角色 | 保存分栏尺寸，区分普通状态与错误警报 |
| 大型文本 Diff | `DiffView` 负责双栏布局、词级高亮和差异块导航 | 按差异块和字节预算分页，单个超大差异块使用可选择的统一文本 |
| 图片 Diff | `Image` 显示解码后的 RGBA，`ColorSwatch` 提供透明背景 | 限制 Git 对象读取量、解码尺寸与内存，再生成预览。WebP 由 `image/webp` 解码 |
| 应用更新 | `nsh-updater` 选择版本并校验长度与 SHA-256，Windows 使用 NSH 的网络客户端 | 核对官方资产地址，处理镜像回退，区分单文件与 Inno 安装。网络引擎要求 `ureq ~3.5.2`，与应用共用该版本以启用 Windows 系统代理 |

大补丁仍需分页，因为软换行时 DiffView 会计算所有逻辑行的高度。文件树继续处理整行提示，因为 NSH 的滚动取消逻辑只覆盖文本片段上的提示。[DiffView 行高计算](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-base/src/diff/controller.rs#L501-L558) · [滚动时的提示处理](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-core/src/core/overlay.rs#L1869-L1898)

### Windows x64 发行体积

以下均为静态 CRT、fat LTO 的独立 EXE，按文件的实际字节数比较。第一行取已发布的 v0.1.14，其余三行在同一台 Windows 机器上用 Rust 1.99.1 构建，测量期间应用版本号固定为 0.1.14。

| 构建 | EXE 字节数 | 较上一行 |
| --- | ---: | ---: |
| 已发布的 NSH 0.8.1 版 | 16,858,112 | — |
| NSH 0.9.0 升级后 | 17,715,712 | +837.5 KiB |
| 关闭 WOFF/WOFF2 解码器 | 17,452,544 | −257 KiB |
| 再跳过 NSH 整包更新宿主 | 17,434,112 | −18 KiB |

升级时机器码段增加 679.5 KiB，只读数据增加 133.5 KiB，异常展开表增加 23.5 KiB。Githly 的 PNG 标志和主题保持相同，NSH 内置菜单翻译增长约 6.1 KiB。裁剪后收回原增量的 32.8%，只读数据段比旧版小 23 KiB。

按两版源码、各自锁文件和 Windows 发行补丁在同机重新链接，用 MAP 与 PDB 对照实际保留的代码。裁剪前的两次重建相差 688.4 KiB 机器码，按链接后的符号归属，NSH 占 523.0 KiB（76%）。其中 `nsh-core` 增加 407.0 KiB，集中在核心状态、布局与元素实现，Windows 宿主增加 116.2 KiB，`nsh-base` 控件库减少 14.3 KiB。fat LTO 会内联并合并泛型代码，旧版重建的机器码段与已发布文件相差约 8.7 KiB，因此这些数字用于定位主要来源。

Windows 界面使用系统字体，SVG 预览也会为文字加载系统字体。启用 `nsh-core/woff-gate` 后，发行 EXE 移除了 WOFF/WOFF2 解码代码和两版都有的 122,784 字节 Brotli 字典。更新方面，Githly 仍使用 `nsh-updater` 校验清单和下载，配合自己的便携版和 Inno 安装流程。CI 检查发行 EXE 中的解码器和整包更新宿主特征字符串。[NSH 字体解码开关](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-core/src/text/woff.rs#L10-L22) · [发布与更新](releases.md)

上游的 Rust API、组件特性和测试行为见 [NSH 0.10.0 发布说明](https://github.com/longbridge/nsh/releases/tag/v0.10.0)。Windows 宿主的裁剪和更新包的安装条件见[发布与更新](releases.md)。

## 已实现

- 普通启动显示项目选择页，可从最近项目选择仓库或拖入目录。启动参数指定仓库时直接打开该目录。
- 本地 / 远程跟踪分支历史浏览、全部分支范围；独立入口切换已有本地分支，拒绝脏工作区和进行中的 Git 操作。
- 更改列表汇总已暂存和未暂存的文件，支持路径筛选，保留双重状态，并在后台统计净增删行数。Stash 文件和 Diff 包含保存的未跟踪内容，绑定固定对象。
- 当前浏览范围首批读取 64 条提交，接近底部自动滚动续载；支持关系图 / 普通列表、搜索已加载记录和元数据显示配置。
- 前台从 3 秒开始核对本地状态，连续无变化时逐步延长到 60 秒。切回窗口时立即核对，3 秒内的重复切换复用最近一次读取。进入后台后每 600 秒核对一次。
- 点击提交默认打开第一个变更文件；双栏文本 Diff 等宽换行，保留行号和增删标色。
- 图片 Diff：PNG、JPEG、GIF、WebP、BMP、ICO、TIFF、SVG；GIF / WebP 预览首帧。
- 更改、历史、分支及 Diff 文件列表按可见范围渲染。
- 关闭详情释放文件数据、旧 Diff 状态和图片纹理；过期异步结果不会覆盖当前选择。
- 深浅主题、轻微动效、独立设置弹窗、原生标题栏拖动与窗口按钮。
- Git 缺失提示、重新检测、手动选择现有 git.exe、官网入口。
- Worktree 按需浏览及打开、异常 Git 操作提示、完整提交说明、Diff 上下变化导航、清除最近项目、面板尺寸持久化。
- Ctrl+F、Ctrl+B、历史与文件方向键 / Home / End；完整键盘和无障碍流程仍有待补齐。
- GitHub Actions 在稳定标签发布 Windows 单文件、兼容 ZIP 和 Inno 安装包。便携版从 NSH 清单获取独立 EXE 的长度和 SHA-256，校验后替换当前 EXE。详见 [发布与更新](releases.md)。

## 边界与后续工作

完整开发与验收清单见 [TODO](../TODO.md)。

- 常规轮询只读取工作区状态。引用、stash 和 worktree 列表在低频完整核对时读取。行数统计通过变更摘要、文件大小和修改时间复用结果，每 15 分钟重新计数，以涵盖保留时间戳的等长编辑。超过 512 个变更文件时，Git 状态变化触发重算，状态相同则每 5 分钟重新计数。
- 完整键盘导航、历史缓存淘汰重载、真实仓库性能采样及干净环境跨版本升级仍暂缓。
- 发布包暂未配置代码签名证书。下载失败时会自动尝试内置镜像。
- 不提供提交、暂存、丢弃更改、Pull、Push、Fetch 或冲突解决操作。
- 远程分支及领先 / 落后数量只基于本地已有引用，不代表服务器实时状态。

## 配置

启动时优先读写可执行文件同目录的 `config.json`。该文件不存在时使用用户配置目录，Windows 下为 `%APPDATA%\githly\config.json`，缺失时创建默认配置。配置保存 Git 路径、最近项目、主题、动效、历史显示及面板尺寸。损坏或不兼容的配置不被静默覆盖。

临时内存诊断已移除：没有桌面 JSONL 采样、分配器统计、诊断 feature、自检参数或 Ctrl+Shift+M 入口。已完成的内存优化与回归测试继续保留。

## 验证

```powershell
cargo test --locked -- --test-threads=1
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
```

2026-12-10 在 Windows x64 验证 NSH 0.9.0。默认构建和带发行补丁的构建各通过 81 项常规测试，覆盖标题栏按钮、空文件分组、滚动提示、宽窄窗口的工作树菜单以及便携版原位更新。另行运行的历史压力测试通过了 19,685 和 100,000 条提交的完整顺序比对。格式检查和 Clippy 通过，Debug 原生窗口可打开仓库并正常退出。裁剪前的静态 Release 为 17,715,712 字节，通过动态 C/C++ 运行库导入和两项注册代码的检查。本轮验证平台为 Windows。

2026-12-05 的 NSH 迁移已在 Windows 上运行设置与更新的无窗口组件测试，覆盖对话框、即时切换语言、历史显示开关、更新说明和下载进度。使用 Debug 可执行文件在临时目录运行 Windows 打包脚本，核对了 ZIP 注释中的 NSH 许可证以及安装版、便携版两份更新清单的字节数和 SHA-256。以下记录来自迁移前的版本。

2026-11-16：升级 GPUI Kit / Component 至 0.10.0、zip 至 9.6.0、ureq 至 3.5.2，锁文件共更新 41 个包。组件采用上游双栏 Diff 滚动与裁剪选择实现，保留非 UTF-8 路径显示、字号、边界裁剪、完全裁剪文本的选择过滤和分段控件适配。Windows 默认后端执行 `cargo test --locked --features ui-tests -- --test-threads=1`，80 项常规测试通过；另行显式运行历史压力测试通过，覆盖 19,685 和 100,000 条生成提交。100,000 条提交首批约 0.57 秒，全流读取及顺序比较约 2.08 秒。格式检查、`cargo clippy --locked --all-targets --features ui-tests -- -D warnings`、可选后端的 `cargo check --locked --features gpui-fast` 和默认后端的 `cargo build --locked` 均通过。Debug 产物位于 `target/debug/githly.exe`；本轮未运行 macOS / Linux 验证。

2026-11-13：在升级后的锁定依赖上，按 CI 的单线程方式重新运行 `cargo test --locked --features ui-tests -- --test-threads=1`，80 项测试全部通过；另行显式运行历史压力测试通过，覆盖 19,685 和 100,000 条生成提交。100,000 条提交首批约 0.51 秒，全流读取及顺序比较约 2.08 秒。`cargo fmt --all -- --check` 和 `cargo clippy --locked --all-targets --features ui-tests -- -D warnings` 均通过。本轮验证平台为 Windows，使用默认 GPUI 后端。

2026-11-12：升级至 GPUI Kit / Component 0.9.1、gpui-pre 0.3.12、应用图片预览 resvg 0.50.0 和 zip 9.5.1，并更新兼容的间接依赖。组件本地补丁已重新合并并与上游比对。Windows 下 80 项测试通过，1 项手动历史压力测试未运行；格式检查、Clippy 严格检查和默认 Debug 构建通过。已使用 `target/debug/githly.exe` 检查仓库主界面、双栏 Diff 和设置分段控件。GPUI 内部仍按上游依赖使用 resvg 0.45.1 / 0.46.0。

2026-11-06：45 项常规测试通过，另有 1 项显式运行的历史压力测试通过。覆盖真实临时 Git 仓库、分支浏览和安全切换、Stash、暂存 / 工作区、Worktree、统计、刷新和续载合并、图片与 Diff 释放、配置迁移及更新失败路径。格式检查、Clippy 严格检查、Debug 与 Release 构建通过。

Inno Setup 6.7.4 实际编译通过；已生成安装包（约 8.2 MiB）、便携 ZIP（约 9.9 MiB）、update.json 和 SHA256SUMS。已核对清单版本 / 安装包大小与摘要、所有校验条目、ZIP 中 EXE 与 Release 构建一致，以及错误标签被拒绝。此项记录为本机打包验证。

压力测试命令：`cargo test --locked large_history_stream_stress -- --ignored --nocapture`。本机 Debug 后端结果：19,685 条生成提交首批约 0.51 秒、全流与顺序比对约 0.86 秒；100,000 条首批约 0.79 秒、全流与比对约 2.28 秒。验证固定会话、完整顺序、批次共享及释放；625 条含合并的独立测试逐行比较关系图。这些结果不替代真实仓库、冷启动、Release UI 帧耗时或长期内存验收。

原生窗口已检查更改范围、统计及设置布局；没有正式 Release 时会显示 HTTP 404 的可恢复错误，不阻塞主界面。

## 读取限制

常规 Git 查询的标准输出上限为 8 MiB，错误输出上限为 64 KiB，读取超时为 20 秒。刷新时逐条读取引用并计算摘要，分支列表和单条引用各限 8 MiB。单文件文本 Diff 上限为 2 MiB，未跟踪文本上限为 1 MiB。超限显示错误。

补丁超过 256 KiB、4,000 行或单行 4 KiB 时分页。能按完整差异块拆分的页面继续使用 NSH 双栏，其余页面显示统一差异文本。两种模式都能访问读取上限内的完整补丁。

图片单侧原始文件上限 8 MiB，位图解码预算 64 MiB，单边最大 16,384 像素，预览最长边不超过 1,600 像素。快速切换文件时只允许一组图片执行读取和解码，撤销已过期的等候请求。SVG 由 NSH 渲染。

这些阈值用于控制读取和渲染成本，并非完整的大型仓库性能承诺。

## 自动刷新与滚动续载

Git 查询、历史解析、图布局和历史搜索在后台执行；没有变化时不替换仓库快照，引用不变时复用历史与图布局。当列表预取范围到达末行或滚动至距末尾半屏时续载，每批 100 条，共享已有批次的字符串和图数据；同一浏览会话沿一个 Git 输出流继续读取，不对每个后续批次从 HEAD 重扫。每批输出限 8 MiB、读取超时 20 秒，最多一个续载任务；失败后至少等待 60 秒重试。

当前所选提交独立保存，外部提交、重置或切分支不会将 Diff 错配到新列表索引。历史变动保留滚动锚点；浏览旧历史期间先提示有更新，回到顶部后自动应用新历史。工作区 Diff 保留打开时的快照，界面明确说明重新选择文件查看最新内容。

关闭 / 切换项目取消刷新计时器、读取及搜索任务，终止并回收历史 Git 子进程，释放仓库批次、分支列表、Diff 与图片资源。已加载历史随实际浏览量增长，尚未实现远离视口批次的淘汰与磁盘重载；此项与大型仓库性能验收继续保留在 TODO。

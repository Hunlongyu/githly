# Windows 发布与更新

## 构建与发布

`.github/workflows/windows.yml` 在 Windows 2025 x64 上使用仓库固定的 Rust 1.99.1 和 Cargo.lock。主分支推送、PR 和手动运行会执行格式检查、测试、Clippy、Release 构建及便携版打包。与 Cargo.toml 版本一致的稳定 `vX.Y.Z` 标签会额外构建 Inno 安装包并发布 Windows GitHub Release。

本地打包使用 PowerShell 7.3 或更高版本。

```powershell
./scripts/package.ps1 -SkipInstaller
```

构建脚本为 x64 MSVC 目标及其原生依赖启用 `+crt-static`，生成 `target/x86_64-pc-windows-msvc/release/githly.exe`。CI 用 MSVC 的 `dumpbin /DEPENDENTS` 检查 EXE 的运行库导入。[Rust C 运行库链接说明](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes)

Githly 直接用 Rust 类型构造控件。NSH 0.10.0 已通过 `js-core` 特性控制 JavaScript 绑定的注册。Windows 发布脚本保留两处补丁，将宿主回退改为空注册表，跳过内置整包更新宿主的注册。脚本校验修改前后的源码散列，从项目锁文件派生本地补丁的锁文件，本地缓存在 `target/nsh-host`。GitHub Actions 使用 `dist/nsh-host`，避免从 Cargo 构建缓存恢复缺少源码的目录。运行 `./scripts/build-windows.ps1 -Mode Test` 可用相同补丁执行 Windows 测试。本机已缓存依赖时可加 `-Offline`。[NSH 0.10.0 宿主注册表](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-platform-windows/src/app.rs#L90-L104) · [NSH 引擎注册点](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-engine/src/lib.rs#L3280-L3294)

打包脚本先增量构建 Windows Release，再将 EXE 复制到 `dist/release` 并生成便携版更新文件。传入 `-Executable` 会直接打包指定的文件。要包含安装包，先运行 `./scripts/install-inno.ps1`，再运行 `./scripts/package.ps1`。安装编译器脚本会校验官方 Inno Setup 6.7.4 的 SHA-256、Windows 签名和发布者，再解压到 `target/tools`。也可使用 PATH 中已有的 Inno Setup 6。

`dist/release` 包含以下 Windows 产物。

- `Githly-X.Y.Z-windows-x64.exe` 可直接运行。EXE 的 Windows 资源包含 NSH 和 Lucide 的许可证。
- `Githly-X.Y.Z-windows-x64.zip` 解压后只有 `Githly.exe`，与独立 EXE 字节一致。ZIP 注释也包含许可证。
- `Githly-X.Y.Z-windows-x64-setup.exe`
- `latest.json` 是 NSH 更新清单，Windows 构建包含单文件与 Inno 两项。`-SkipInstaller` 生成的清单仅包含单文件。
- `update-windows-x64-portable.json` 和 `update.json` 为已发布的旧客户端保留原协议，分别指向便携 ZIP 和 Inno 安装包。
- `SHA256SUMS.txt` 记录本次产物的 SHA-256。

确认版本和产物后，由维护者推送对应版本标签。发布任务只读取本次 Windows 构建的产物，逐项核对 NSH 清单和兼容清单与实际文件的 URL、长度及 SHA-256。发布说明来自 CHANGELOG.md 中对应版本的条目。

最低系统为 Windows 10 1809。Inno 安装包按用户安装到 `%LOCALAPPDATA%/Programs/Githly`，同时写入许可文件、桌面快捷方式和卸载记录。通过安装版发起更新会运行新版本的安装向导，完成后启动新版。用户配置存放在 `%APPDATA%/githly`，卸载后保留。单文件版按当前 EXE 的实际路径替换并重启，和其他文件放在同一目录也能使用。

## 客户端检查与镜像

应用每次启动自动检查一次，也可以在「设置 → 关于」中点击「检查更新」。检测到新版本后，可从关于页或窗口右上角的更新按钮打开更新说明。

客户端读取 Githly 官方 GitHub Releases 的 `releases/latest/download/latest.json`。NSH 按 SemVer 和下表的平台键选择更新。Githly 核对资产地址是否属于对应版本的官方 Release，并按发行形式安装。

| NSH 平台键 | 下载资产 |
| --- | --- |
| `windows-x86_64` | 独立 Windows EXE，可更新单文件和从 ZIP 解压的新版 |
| `windows-x86_64-inno` | Inno Setup EXE |

更新包优先从 GitHub 下载，直连失败后可通过 GH-Proxy 和 GHFast 获取同一资产。每次下载均使用从 GitHub 清单取得的长度与 SHA-256 进行校验。仅校验通过的文件才可安装。

Windows 通过 NSH 的原生 Rust 网络接口 `nsh_engine::net` 获取清单并分块下载更新包。该接口使用 ureq 和 rustls，由 Windows 校验服务器证书。网络组件优先读取代理环境变量，也支持 Windows 设置中手动填写的单一代理地址。使用 PAC/WPAD 的环境可以通过 `HTTPS_PROXY` 指定代理，用 `NO_PROXY` 指定直连主机。更新请求逐次检查重定向地址，只接受 HTTPS。

NSH 0.10.0 的内置安装流程把 Windows 应用目录作为更新单位，下载前会核对 EXE 旁的 `nsh/app.json` 和 `nsh/assets/nsh-updater.json`。Githly 的 Windows 发行补丁跳过该更新宿主的注册。便携版通过 `nsh-updater` 验证版本、大小和 SHA-256 后，仅替换正在运行的 EXE。安装版使用同一套校验，再交给 Inno Setup 升级。[NSH 原生 Rust 更新说明](https://nsh.dev/docs/app-updates/#rust-apps)

## 当前验收边界

干净 Windows 安装、跨版本升级、卸载及真实安装失败恢复仍待验收。

当前使用 GitHub 的 HTTPS 元数据和 SHA-256 校验更新包。代码签名和独立清单签名仍待实现。

更新协议、网络实现和代理变量可查阅对应版本的文档与源码。[nsh-updater 0.10.0](https://docs.rs/nsh-updater/0.10.0/nsh_updater/) · [NSH 0.10.0 原生网络实现](https://github.com/longbridge/nsh/blob/292a3489fbffc1002c8f6b70df44212d704f5316/crates/nsh-engine/src/net.rs) · [ureq 3.5.2 代理设置](https://docs.rs/ureq/3.5.2/ureq/struct.Proxy.html#method.try_from_env)

Windows 安装器的版本和命令行参数见官方文档。[Inno Setup 官方下载](https://jrsoftware.org/isdl.php) · [安装命令行参数](https://jrsoftware.org/ishelp/topic_setupcmdline.htm)

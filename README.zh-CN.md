<div align="center">
  <img src="assets/branding/githly-256.png" width="72" alt="" />
  <h1>Githly</h1>
  <p>本地 Git 仓库浏览器。编辑器、终端或 AI 助手改动仓库时，文件列表和提交历史会自动刷新。</p>
  <p><a href="https://github.com/Hunlongyu/githly/releases/latest"><strong>下载最新版</strong></a> · <a href="CHANGELOG.md">更新日志</a> · <a href="README.md">English</a></p>
</div>

![Githly 深色界面，左侧是文件更改，右侧是提交历史和双栏差异](docs/screenshots/native-dark.png)

截图来自 v0.1.0。[查看浅色主题](docs/screenshots/native-light.png)

## 安装

在 Windows x64（Windows 10 1809 或更高版本）上安装 Git，下载并运行 `Githly-X.Y.Z-windows-x64.exe` 即可使用单文件便携版。需要快捷方式和卸载程序时，可选择 `-setup.exe` 安装包。

Githly 启动时会检查更新，也可以随时在「设置 → 关于」中点击「检查更新」。发现新版后，可在关于页点击「查看新版」，或点击主窗口右上角的更新按钮，查看更新说明并升级。

在 Windows 上随 U 盘携带设置时，退出 Githly，把 `%APPDATA%\githly\config.json` 复制到 U 盘的 `Githly.exe` 旁，再启动 U 盘上的程序。也可以在程序旁新建内容为 `{}` 的 `config.json`。程序优先读写同目录配置，找不到时使用 AppData 中的配置。两处都没有时，程序会在 AppData 中创建默认配置。

## 使用

将仓库目录拖进窗口，或按 `Ctrl+O` 打开。

- 在「更改」中选择文件，并排对比当前提交与工作区的文本或图片。文件状态分两位，左侧是暂存区，右侧是工作区。
- 点击提交查看改动，按 `Ctrl+F` 搜索已加载的提交，按 `Ctrl+B` 选择要浏览的分支。
- 在「储藏」中查看保存的更改，从顶栏「工作树」菜单打开其他工作目录。

## 从源码构建

桌面界面使用 Rust 和 NSH 0.10.0。安装 Visual Studio C++ Build Tools 和 Windows SDK，克隆仓库后在根目录运行 `cargo run --locked`。运行 `./scripts/build-windows.ps1 -Mode Test` 可执行包含 NSH 无窗口交互测试的 Windows 测试集。使用 `./scripts/build-windows.ps1` 构建单文件便携版。[Windows 构建工作流](.github/workflows/windows.yml)

[配置](docs/native-development.md#配置) · [开发文档](docs/native-development.md) · [打包与发布](docs/releases.md)

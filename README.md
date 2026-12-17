<div align="center">
  <img src="assets/branding/githly-256.png" width="72" alt="" />
  <h1>Githly</h1>
  <p>A desktop browser for local Git repositories. File changes and commit history refresh as you work in your editor, in the terminal, or with an AI coding assistant.</p>
  <p><a href="https://github.com/Hunlongyu/githly/releases/latest"><strong>Download the latest release</strong></a> · <a href="CHANGELOG.md">Changelog</a> · <a href="README.zh-CN.md">简体中文</a></p>
</div>

![Githly in dark mode with changed files on the left and commit history and a side-by-side diff on the right](docs/screenshots/native-dark.png)

Screenshots show the v0.1.0 interface. [View the light theme](docs/screenshots/native-light.png)

## Install

Install Git on Windows x64 (Windows 10 version 1809 or later). Download and run `Githly-X.Y.Z-windows-x64.exe` for the portable single-file edition. The `-setup.exe` installer adds shortcuts and an uninstaller.

Githly checks for updates at startup. To check again, open **Settings → About** and click **Check for updates**. When a release is available, choose **View update** there or use the update button in the upper right of the main window.

To carry your settings on a USB drive on Windows, quit Githly, copy `%APPDATA%\githly\config.json` next to `Githly.exe`, then start that copy. You can also create a `config.json` containing `{}` beside the executable. Githly reads and saves that file when present. Otherwise it uses the AppData configuration, creating it with defaults if needed.

## Use

Drag a repository folder into the window or press `Ctrl+O` to open it.

- Select a file in **Changes** to compare text or images in your working tree with the current commit. The two status positions show index and working tree changes, respectively.
- Select a commit to inspect its changes. Press `Ctrl+F` to search loaded commits or `Ctrl+B` to browse another branch.
- Open **Stash** to inspect saved changes or **Worktrees** in the top bar to open another working directory.

## Build from source

The desktop UI uses Rust and NSH 0.10.0. Install Visual Studio C++ Build Tools and the Windows SDK. Clone the repository and run `cargo run --locked` from its root. Run `./scripts/build-windows.ps1 -Mode Test` for the Windows tests, including headless NSH interaction tests. Build the portable executable with `./scripts/build-windows.ps1`. [Windows build workflow](.github/workflows/windows.yml)

[Settings](docs/native-development.md#配置) · [Development notes](docs/native-development.md) · [Packaging and releases](docs/releases.md)

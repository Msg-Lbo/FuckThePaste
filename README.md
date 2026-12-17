# PasteFlow

[![Build](https://github.com/Msg-Lbo/PasteFlow/actions/workflows/build.yml/badge.svg)](https://github.com/Msg-Lbo/PasteFlow/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/Msg-Lbo/PasteFlow)](https://github.com/Msg-Lbo/PasteFlow/releases/latest)
[![License](https://img.shields.io/github/license/Msg-Lbo/PasteFlow)](LICENSE)

PasteFlow 是一个用 Rust 直接调用 Win32 API 编写的 Windows 剪贴板管理器。它接管 `Win+V`，用一个紧凑的深色卡片弹层展示最近复制的文本、链接、富文本、图片和文件，并让你快速搜索、置顶、收藏和粘贴。

它没有 Electron、WebView、浏览器内核或常驻 Node.js 进程。安装包只有一个 `PasteFlow.exe`。

![PasteFlow 主界面](docs/screenshot.png)

## 功能

- **接管 `Win+V`**：全局低级键盘钩子拦截 `Win+V`，打开 PasteFlow，并阻止 Windows 原生剪贴板面板弹出。
- **PasteFlow 深色卡片弹层**：在鼠标所在屏幕的右下角打开，不带传统标题栏；以品牌标题、`WIN + V` 标识、文字分类胶囊、卡片左侧青色选中条、图片缩略图和键盘提示组成自己的紧凑界面。
- **快速粘贴**：打开后第一张卡片已经选中；左键单击任意卡片、按 `Enter`，或右键选择“粘贴到刚才的窗口”，PasteFlow 会恢复剪贴板并自动发送 `Ctrl+V`。
- **原样恢复常用格式**
  - 文本与中文 Unicode
  - HTML 与 RTF 富文本
  - 图片：读取 PNG、CF_DIB、DIBV5，统一保存为 PNG，还原时同时提供 PNG 和通用 CF_DIB
  - 文件：使用 `CF_HDROP` 保存和还原资源管理器文件列表
- **即时搜索**：输入任意中文、英文或符号过滤历史记录。
- **链接识别**：独立 HTTP/HTTPS 地址会显示为带专属图标的链接卡片。
- **按类型筛选**：文字胶囊可切换全部、收藏、文本与链接、图片、文件；右侧垃圾桶按钮用于清理普通记录。
- **收藏与置顶**：置顶记录始终排在最前；收藏和置顶内容不受普通历史清理影响。
- **长期本地历史**：SQLite 以 WAL 模式保存到本机，不按时间自动过期；普通记录保留最近 5,000 条，受保护记录不受该上限影响。
- **托盘常驻**：关闭或最小化主窗口只会隐藏窗口，剪贴板监听仍继续工作。托盘菜单提供打开、开机启动、检查更新和退出。
- **开机自启**：可在托盘菜单勾选；写入当前用户的 `Run` 注册表项，并以 `--background` 静默启动，不要求管理员权限。
- **在线更新**：从 GitHub Releases 获取最新版本，比较版本号，下载 `PasteFlow.exe` 和对应的 `.sha256`，校验通过后由独立临时更新进程替换并重启。
- **本机优先**：没有账号、遥测、广告或自建服务器；历史只保存在当前 Windows 用户的本地数据目录。

## 安装

1. 打开 [最新版本](https://github.com/Msg-Lbo/PasteFlow/releases/latest)。
2. 下载 `PasteFlow.exe` 和 `PasteFlow.exe.sha256`。
3. 把两个文件放在同一目录，在 PowerShell 中校验：

   ```powershell
   $expected = (Get-Content .\PasteFlow.exe.sha256).Split()[0]
   $actual = (Get-FileHash .\PasteFlow.exe -Algorithm SHA256).Hash.ToLowerInvariant()
   $actual -eq $expected
   ```

4. 双击 `PasteFlow.exe`。启动后会在系统托盘留下蓝色剪贴板图标。

当前构建没有购买商业代码签名证书，因此首次从浏览器下载时 Windows SmartScreen 可能显示“未知发布者”。可以用上面的 SHA-256 校验文件完整性，也可以在审阅源码后自行构建。

运行环境：Windows 10 / Windows 11，x64。

## 使用方法

| 操作 | 效果 |
| --- | --- |
| `Win+V` | 显示或聚焦 PasteFlow，并清空上一次的搜索条件 |
| 左键单击卡片 / `Enter` | 恢复到剪贴板，并粘贴到呼出前的窗口 |
| `Ctrl+C`（焦点不在搜索框） | 只恢复到剪贴板，不自动粘贴 |
| `Ctrl+F` | 聚焦搜索框 |
| `↑` / `↓` | 在卡片之间移动选中项；滚动条会跟随 |
| `Space` | 置顶或取消置顶当前卡片 |
| `Delete` | 删除当前卡片 |
| `Esc` | 隐藏窗口，返回原窗口 |
| 卡片信息行右侧星形 | 收藏或取消收藏 |
| 卡片信息行右侧图钉 | 置顶或取消置顶当前卡片 |
| 右键卡片 | 粘贴、仅复制、收藏、置顶或删除 |
| 右上角 `…` | 快捷键、清理、开机启动、检查更新或退出 |
| 分类栏右侧垃圾桶 | 删除全部未收藏且未置顶的记录 |
| 右键托盘图标 | 打开主界面、切换开机启动、检查更新、查看快捷键或退出 |

首次启动不会强制开启开机启动。需要时请右键托盘图标并勾选“开机自动启动”。

## 数据与隐私

数据目录位于：

```text
%LOCALAPPDATA%\PasteFlow\
├── history.db                 # SQLite 历史记录
└── updates\                  # 仅在线更新期间使用的临时文件
```

历史记录包含剪贴板原文或图片数据，**没有额外加密**。任何能以当前 Windows 用户身份读取本地文件的程序都可以读取该数据库。请不要在共享 Windows 账户中用它保存不希望被该账户其他程序看到的机密内容。

PasteFlow 自身不会上传数据库。不过，无论内容是否被 PasteFlow 保存，Windows 系统剪贴板的“剪贴板历史记录”“跨设备同步”等系统功能仍由 Windows 设置单独控制。

## 在线更新

- 每次启动后会在后台检查一次 GitHub 最新 Release。
- 发现新版本时通过托盘气泡提醒；也可以在托盘菜单或主界面右上角 `…` 中选择“检查更新”。
- 更新安装包只从本仓库的 GitHub Release 下载。
- 下载器遵循 `HTTPS_PROXY` / `HTTP_PROXY` 环境变量和 Windows“Internet 选项”中的系统代理。
- 必须先通过 Release 中 `PasteFlow.exe.sha256` 的 SHA-256 校验，才会启动更新程序。
- 更新器运行在独立临时副本中，等待主程序退出后替换原路径，再以 `--background` 重新启动。

没有代码签名并不等于更新过程提供了发布者身份认证；SHA-256 校验可以检测下载损坏，也依赖 GitHub Release 作为可信来源。请从本仓库 Release 或 Actions 下载。

## 从源码构建

要求：Rust stable、Visual Studio C++ Build Tools（MSVC 链接器和 `rc.exe`）。

```powershell
git clone https://github.com/Msg-Lbo/PasteFlow.git
cd PasteFlow
cargo test --locked
cargo build --release --locked
.\target\release\PasteFlow.exe
```

仓库中的 GitHub Actions 工作流会在 `windows-latest` 上执行格式化检查、Clippy、测试和 Release 构建。推送 `v*` 标签时，工作流自动创建 GitHub Release 并上传：

- `PasteFlow.exe`
- `PasteFlow.exe.sha256`

发布新版本的流程：

```powershell
# 先同步更新 Cargo.toml 中的 version
git commit -am "release: v1.0.1"
git tag v1.0.1
git push origin main --follow-tags
```

## 工程结构

| 路径 | 职责 |
| --- | --- |
| `src/app.rs` | 原生窗口、控件、托盘、快捷键、粘贴流程和界面状态 |
| `src/clipboard.rs` | Win32 剪贴板的读取、格式转换与写回 |
| `src/db.rs` / `src/models.rs` | SQLite 历史、收藏、置顶、搜索和数据模型 |
| `src/updater.rs` | GitHub Release 检查、下载校验与自替换 |
| `build.rs` | 生成应用图标并嵌入现代控件清单、Per-Monitor V2 DPI 支持 |
| `.github/workflows/build.yml` | 自动检查、构建、上传产物和发布 Release |

## 已知边界

- 为了安全起见不会把 `Win+Ctrl+V`、`Win+Shift+V` 等其他组合键当作 `Win+V` 接管。
- 低权限进程通常不能向以管理员身份运行的窗口注入 `Ctrl+V`。此时可让 PasteFlow 也以管理员身份启动，或点击右键使用“仅复制到剪贴板”后手动粘贴。
- 仅保存本文列出的剪贴板格式；应用私有、加密或专有格式不会迁移。
- 单条文本上限为 8 MiB，单张图片上限为 40 MiB；超大数据会被忽略，避免 UI 与数据库无界增长。
- 自更新的文件内容校验依赖 GitHub Release 中的 `.sha256`；项目目前没有 Authenticode 代码签名。

## License

[MIT](LICENSE)


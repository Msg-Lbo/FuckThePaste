# FuckThePaste

[![Build](https://github.com/Msg-Lbo/FuckThePaste/actions/workflows/build.yml/badge.svg)](https://github.com/Msg-Lbo/FuckThePaste/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/Msg-Lbo/FuckThePaste)](https://github.com/Msg-Lbo/FuckThePaste/releases/latest)
[![License](https://img.shields.io/github/license/Msg-Lbo/FuckThePaste)](LICENSE)

FuckThePaste 是一个面向 Windows 10/11 的原生剪贴板管理器。它常驻系统托盘，接管 `Win+V`，用 GPUI 的 GPU 渲染管线显示一个会自动收起、可随时重新呼出的紧凑剪贴板面板。

它没有 Electron、WebView、浏览器内核或常驻 Node.js。界面由 Rust、[GPUI](https://github.com/zed-industries/gpui)、[GPUI Kit](https://github.com/longbridge/gpui-kit) 与同一套 Lucide 线性图标构成。

![FuckThePaste GPUI 主界面](docs/screenshot.png)

## v1.2 重构

### v1.2.6 双屏与多 DPI 定位

- 剪贴板弹层创建时显式绑定鼠标所在显示器的 `DisplayId`。
- 第二块屏幕无论位于主屏左侧、右侧或使用不同缩放比例，都不会再回落到主屏。
- 弹层的 420×640 逻辑尺寸由目标显示器独立换算，避免尺寸被放大。

### v1.2.5 设置布局与轻量动效

- 设置窗口初始尺寸调整为 1040×680，最小宽度 1000，右侧控件与提示完整显示。
- 从设置界面按 `Win+V` 时先关闭设置窗口，剪贴板面板始终保持正常大小。
- 面板和菜单加入短时淡入位移动效，圆角更柔和，同时保持 Windows 10 的扁平风格。

### v1.2.4 菜单与卡片操作

- “更多”菜单增加透明点击捕获层，点击其他区域立即关闭菜单。
- 鼠标悬停卡片时显示收藏、置顶和新增的删除按钮。
- 删除按钮只删除对应条目，不会触发卡片粘贴或关闭面板。

### v1.2.3 更名与拖动修复

- 拖动改为 GPUI 原生窗口控制命中区域，由 Windows 直接处理移动循环，修复拖动闪退。
- 项目名、界面品牌、可执行文件和安装包统一更名为 `FuckThePaste`。
- 自动迁移旧版本地数据目录，并保留旧名称便携资产以支持在线升级。
- 完整历史见 [CHANGELOG.md](CHANGELOG.md)。

### v1.2.1 交互修复

- 弹层使用透明 GPUI 表面并关闭 DWM 非客户区绘制，移除圆角外的直角原生边框。
- `Win+V` 以鼠标位置为锚点，在光标上方或下方选择有足够空间的一侧，并限制在当前显示器工作区内。
- 增加原生前台窗口看门狗，与 GPUI 激活监听共同保证点击其他程序后面板收起。
- Release 改为 Windows GUI 子系统，不再出现空的 CMD 控制台窗口。
- 收藏、置顶按钮阻止点击事件冒泡，更新状态时不再误触整张卡片的粘贴动作。

### v1.2.2 快捷键、拖动与失焦

- 原生前台看门狗改为从面板真正创建后开始判断，不再依赖首次激活通知；即使窗口尚未获得焦点，直接点击外部也会收起。
- 新增 `Win+V 工作方式` 设置：`隔离系统快捷键` 保留 Windows 设置；`替换系统剪贴板` 会保存原值并关闭 Windows 剪贴板历史与云同步，由 FuckThePaste 独占快捷键。切回隔离模式或卸载时会恢复原设置。
- 键盘钩子回调不再调用 `SendInput`，消除低级钩子超时导致系统原生面板偶尔接管 `Win+V` 的问题。
- 面板顶部标题区支持按住拖动；搜索、分类和卡片区域仍保持正常点击。

这个版本替换了 v1.1 的手写 GDI/Win32 页面，重点修复了实际使用中暴露的问题：

- **不再打开黑色启动窗口**：GPUI 只在按下 `Win+V` 或点击托盘时创建已着色的弹层，没有先显示一个空白主窗口。
- **`Win+V` 可以稳定重复呼出**：面板关闭时销毁窗口，但 GPUI 以显式退出模式运行，原生托盘、剪贴板监听与快捷键线程继续存活。
- **不再锁住 Windows 键**：低级键盘钩子只拦截 `V`，完整放行左/右 Windows 键的按下与抬起。触发时注入一个无副作用的组合键标记，阻止开始菜单误弹出。
- **失焦自动收起**：面板监听窗口激活状态；点击其他程序后立即销毁弹层。下一次 `Win+V` 会新建一个已聚焦、已清空搜索的面板。
- **GPU 渲染与虚拟列表**：页面、图标、阴影、过渡和滚动由 GPUI 渲染；`uniform_list` 只构建可见卡片，长历史不会一次创建数千个节点。
- **真正的设置界面**：设置是独立 GPUI 窗口，包含通用、外观、存储、更新与关于四个页面。
- **安装包**：GitHub Actions 同时发布 Inno Setup 安装包、便携版与 SHA-256 校验文件。
- **在线更新修复**：从 GitHub 下载时支持 Windows 系统代理与直连回退，并已用旧版本实际验证下载、校验、替换和重启。

## 功能

### 剪贴板

- 文本、HTML、RTF、独立 HTTP/HTTPS 链接
- PNG、CF_DIB、DIBV5 图片，支持 GPU 缩略图
- 资源管理器文件列表（`CF_HDROP`）
- 瞬时搜索、分类筛选、虚拟滚动
- 收藏、置顶、删除、清理普通记录
- SQLite WAL 本地历史，默认保留最近 5,000 条普通记录；收藏与置顶不会被数量上限裁剪
- 可在设置中把普通记录上限调整为 1,000、5,000、10,000 或 50,000

### Windows 集成

- 单实例托盘进程
- 全局 `Win+V`；普通 `V`、`Win+Ctrl+V`、`Win+Shift+V` 不会被误判
- 关闭/失焦后继续监听剪贴板
- 开机自启（当前用户 `Run` 注册表项，无需管理员权限）
- 安装包提供开始菜单、可选桌面快捷方式和卸载入口

### 设置

- **通用**：开机启动、选择后自动粘贴、启动后检查更新、暂停记录
- **外观**：深邃暗色与清爽浅色，立即应用到设置窗口与剪贴板面板
- **存储**：历史数量、保留上限、打开数据目录、清理未保护记录
- **更新与关于**：当前版本、检查更新、下载并安装、版本说明、GitHub 页面

## 安装

建议从 [最新 Release](https://github.com/Msg-Lbo/FuckThePaste/releases/latest) 下载：

```text
FuckThePaste-Setup-1.2.6-x64.exe
```

安装包默认安装到：

```text
%LOCALAPPDATA%\Programs\FuckThePaste
```

这是当前用户安装，不需要管理员权限。安装器支持中文，提供可选的开机启动与桌面快捷方式，并可通过“应用和功能”或开始菜单中的卸载程序移除。

同一个 Release 也包含单文件便携版 `FuckThePaste.exe`。如果从旧版本升级，建议首次手动下载 v1.2.6 安装包；较新的安装版可直接使用设置中的在线更新。

发布资产旁提供对应的 `.sha256` 文件，可在 PowerShell 中校验：

```powershell
$expected = (Get-Content .\FuckThePaste-Setup-1.2.6-x64.exe.sha256).Split()[0]
$actual = (Get-FileHash .\FuckThePaste-Setup-1.2.6-x64.exe -Algorithm SHA256).Hash.ToLowerInvariant()
$actual -eq $expected
```

当前没有购买商业代码签名证书，因此 Windows SmartScreen 可能显示“未知发布者”。请仅从本仓库 Release 下载并核对校验值。

## 使用

| 操作 | 行为 |
| --- | --- |
| `Win+V` | 打开面板；面板已打开时再次按下可收起 |
| 按住顶部标题区拖动 | 移动面板；下次呼出仍会重新跟随鼠标 |
| 单击卡片 / `Enter` | 恢复剪贴板并粘贴到呼出前的窗口 |
| `Ctrl+C` | 仅复制到剪贴板，不关闭面板 |
| `Ctrl+F` | 聚焦搜索框 |
| `↑` / `↓` | 移动选择并滚动到可见位置 |
| `Ctrl+D` | 切换收藏 |
| `Ctrl+P` | 切换置顶 |
| `Delete` | 删除当前记录 |
| `Esc` | 收起面板 |
| `Ctrl+,` | 打开设置 |
| 点击其他程序 | 面板自动收起 |
| 卡片右侧星形 / 图钉 | 收藏 / 置顶 |
| 右上角齿轮 | 设置 |
| 右上角 `…` | 暂停记录、清理普通记录、设置、退出 |
| 右键托盘图标 | 打开面板、设置或退出 |

## 在线更新

FuckThePaste 使用 GitHub Releases 作为更新源：

1. `设置 → 更新与关于` 调用 GitHub API 获取最新稳定版。
2. 下载 `FuckThePaste.exe.sha256` 与 `FuckThePaste.exe`。
3. 本地计算 SHA-256；不一致时立即取消安装。
4. 将当前程序复制为独立临时更新器，退出 GPUI 进程。
5. 临时更新器等待旧进程退出，替换安装路径下的可执行文件，再以静默方式重启。

下载器依次尝试环境变量代理、Windows“Internet 选项”系统代理和直连，因此兼容需要代理访问 GitHub 的网络。安装版与便携版使用同一个单文件自更新流程，注册表启动项、历史数据库和设置不会丢失。

## 数据与隐私

```text
%LOCALAPPDATA%\FuckThePaste\
├── history.db          # SQLite 历史、设置与状态
├── thumbnails\         # 图片卡片的本地缩略图缓存
└── updates\            # 下载中的更新与临时更新器
```

数据库与图片均留在本机，不上传、不联网同步、没有账号与遥测。剪贴板原文没有额外加密，同一 Windows 账户下能读取这些文件的程序也可以读取它们。Windows 自带的剪贴板历史与跨设备同步仍是独立系统设置，不受 FuckThePaste 控制。

## 从源码构建

要求：

- Rust stable（当前 CI 使用 1.100 或更新版本）
- Visual Studio 2022 C++ Build Tools
- Inno Setup 6（只构建安装包时需要）

```powershell
git clone https://github.com/Msg-Lbo/FuckThePaste.git
cd FuckThePaste
cargo test --locked
cargo build --release --locked
iscc "/DMyAppVersion=1.2.6" "installer\FuckThePaste.iss"
```

构建结果：

```text
target\release\FuckThePaste.exe
dist\FuckThePaste-Setup-1.2.6-x64.exe
```

发布新版本时先更新 `Cargo.toml` 的版本号，再提交并推送标签：

```powershell
git tag v1.2.6
git push origin main --follow-tags
```

GitHub Actions 在 `windows-latest` 上执行格式检查、Clippy、测试、Release 构建、Inno Setup 打包和 GitHub Release 上传。

## 工程结构

| 路径 | 职责 |
| --- | --- |
| `src/main.rs` | GPUI 应用入口、窗口生命周期、全局事件分发 |
| `src/ui/panel.rs` | GPUI 剪贴板面板、InputState、UniformList、交互动作 |
| `src/ui/settings.rs` | GPUI 四分区设置窗口与主题切换 |
| `src/ui/theme.rs` | 明暗色语义令牌与 Lucide 图标 |
| `src/runtime.rs` | 托盘、单实例、剪贴板监听、Win+V 状态机、粘贴注入 |
| `src/store.rs` | 线程安全共享历史、设置与缩略图缓存 |
| `src/clipboard.rs` | 文本/富文本/图片/文件的 Win32 剪贴板转换 |
| `src/updater.rs` | 代理与直连回退、SHA-256、自替换更新器 |
| `installer/FuckThePaste.iss` | Inno Setup 当前用户安装器 |
| `assets/icons/` | GPUI 面板与设置使用的 Lucide 图标及许可证 |

## 设计与产品参考

- [Zed GPUI](https://github.com/zed-industries/gpui)：Entity、GPU 渲染、窗口与异步模型。
- [GPUI Kit](https://github.com/longbridge/gpui-kit)：输入框、开关、按钮、主题与 Lucide 图标资产。
- [EcoPaste](https://github.com/ayangweb/EcoPaste)：参考其本地优先、收藏/置顶、隐私设置、备份与独立设置窗口的产品组织方式；FuckThePaste 的代码、界面和 Windows 原生集成均为独立实现。

第三方图标许可证见 [`assets/icons/LICENSE-LUCIDE`](assets/icons/LICENSE-LUCIDE)。

## License

[MIT](LICENSE)

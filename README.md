# Lumen Launchpad

> 为 Windows 11 打造的轻量玻璃质感应用抽屉 —— Rust + Tauri 2 + Windows 原生 Acrylic。

[![Rust](https://img.shields.io/badge/Rust-1.100%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri-2.x-24C8DB?logo=tauri)](https://tauri.app/)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4)](https://www.microsoft.com/windows)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

Lumen 是一个按 `Ctrl + Shift + Space` 唤出的桌面应用抽屉：清透的浅蓝磨砂玻璃、7 列应用网格、支持拼音的首字母与全拼搜索、文件夹归类，以及完全在界面里完成的拖拽整理。主进程用 Rust 写成，安装物只有一个不到 4 MB 的 `Lumen.exe`。

![Lumen Launchpad 深色模式 · 真机 DWM Acrylic](docs/screenshots/dark.png)

<table>
<tr>
<td width="50%"><img src="docs/screenshots/folder.png" alt="文件夹面板" /></td>
<td width="50%"><img src="docs/screenshots/picker.png" alt="添加应用面板" /></td>
</tr>
<tr>
<td align="center">文件夹面板 · 磨砂浮层</td>
<td align="center">添加应用 · 拼音搜索</td>
</tr>
</table>

## 特性

- **原生 Acrylic 玻璃** — 在 Windows 11 上通过 `window-vibrancy` 请求 DWM 的 transient Acrylic 背板，背景窗口与壁纸会被真实模糊透出；旧版系统回退到 `SetWindowCompositionAttribute` 或 CSS 壁纸模糊。深色是深蓝烟熏玻璃，浅色是奶白霜面。
- **明暗主题** — 默认跟随 Windows 的应用深浅色设置并实时切换；右上角按钮可在「跟随系统 → 深色 → 浅色」之间循环并记住选择。
- **极轻** — Rust 主进程常驻约 36 MB 工作集，可执行文件约 3.6 MB；没有捆绑浏览器内核，复用系统 WebView2。
- **应用枚举与高清图标** — 经 `Get-StartApps` 枚举已安装应用；图标优先使用 Shell 的高清图，发现是低清缩略图时回退读取 exe 内嵌的 `RT_GROUP_ICON` 资源，`.bat/.cmd` 启动器则从同级 `assets/*.ico` 取图。全部归一化为 256×256 透明 PNG。
- **搜索** — 中文、全拼、首字母混输，如 `wx` → 微信；搜索范围覆盖全部已安装应用。
- **可编辑的主页与文件夹** — 新建、重命名、解散文件夹；添加应用、悬停 `×` 移出、文件夹内外拖拽排序、把主页应用拖进文件夹归类；允许同一应用固定在多个位置。
- **本地持久化** — 所有布局只写本机 `layout.json`，原子替换并保留 `.bak`；Rust 侧做白名单校验，写入后即时生效，外部修改也会自动热重载。
- **右键菜单** — 应用磁贴右键可打开、打开文件所在位置（资源管理器选中真实 exe）、以管理员身份运行、复制应用路径、从主页移除/移出文件夹；文件夹右键可打开、重命名、解散。打包应用（UWP/MSIX）也能解析到包内可执行文件。
- **桌面集成** — 全局热键、系统托盘菜单、单实例、失焦自动收起、随 Windows 登录启动。
- **纯本地** — 不联网、不注入其它进程、不修改系统文件，所有数据都在用户目录下。

## 快速上手

### 系统要求

- Windows 10 / 11 x64（原生 Acrylic 需要 Windows 11；WebView2 Runtime 通常已随系统安装）
- 从源码构建需要 [Rust](https://rustup.rs/)（stable，`x86_64-pc-windows-msvc`）、MSVC Build Tools 与 Windows SDK

### 构建

```powershell
git clone https://github.com/Sugarcane233/lumen-launchpad.git
cd lumen-launchpad
cargo build --release
```

产物位于 `target\release\lumen.exe`。可以把它复制到任意固定目录运行（推荐 `%LOCALAPPDATA%\Programs\Lumen\Lumen.exe`），再把 `icons\icon.ico` 一起放进去作为快捷方式图标。

### 使用

| 操作 | 说明 |
|---|---|
| `Ctrl + Shift + Space` | 呼出 / 收起抽屉（被占用时自动尝试 `Ctrl + Alt + Space`） |
| 输入文字 | 搜索全部应用（全拼、首字母、中文） |
| `↑ ↓ ← →` / `Enter` | 键盘选择并启动；`Esc` 依次关文件夹 → 清搜索 → 收起 |
| 底部工具条 | `添加应用` / `新建文件夹`；拖动图标排序 |
| 拖动应用 | 主页内重排、拖到文件夹上归入、文件夹内重排、拖出面板移回主页 |
| 文件夹标题 | 双击重命名；`×` 把应用移出；垃圾桶图标解散文件夹（应用移回主页） |
| 托盘菜单 | 打开 / 重新扫描应用 / 退出 |

首次运行会在 `%APPDATA%\LumenLaunchpad\` 下生成：

```text
apps.json          枚举到的应用与图标索引
icons\             256×256 透明 PNG 图标缓存
layout.json        主页布局（可自由编辑，热重载）
enumerate-apps.ps1 应用枚举脚本副本
```

没有 `layout.json` 时从空主页开始，用界面里的「添加应用」「新建文件夹」即可搭建自己的布局。快捷方式加 `--hidden` 可静默常驻后台，`--show` 直接展开，无参数启动则切换显示。

## 架构

```text
lumen-launchpad/
├─ src/main.rs               Rust 主进程：窗口、Tray、热键、Acrylic、IPC、布局持久化
├─ ui/
│  ├─ index.html             界面骨架
│  ├─ styles.css             浅色磨砂主题与动效
│  ├─ app.js                 网格 / 文件夹 / 拖拽 / 搜索 / 选择面板
│  ├─ bridge.js              window.lumen ↔ Tauri invoke/event 桥
│  └─ vendor/pinyin-pro.js   拼音库（MIT）
├─ scripts/enumerate-apps.ps1 应用与图标提取（内嵌进 exe，运行时释放到数据目录）
├─ capabilities/default.json Tauri v2 权限声明
├─ icons/                    应用图标与托盘图标
├─ tools/                    WebView2 CDP 调试与端到端测试脚本
├─ tauri.conf.json
└─ Cargo.toml
```

**前端 ↔ Rust 桥**

- 命令：`get_apps`、`get_layout`、`get_surface_mode`、`save_layout`、`launch`、`hide`、`refresh`、`quit`
- 事件：`lp:apps`、`lp:layout`、`lp:visibility`

**布局格式**（`%APPDATA%\LumenLaunchpad\layout.json`）：

```json
{
  "version": 1,
  "showAllApps": false,
  "items": [
    {
      "type": "folder",
      "id": "f1a2b3c4",
      "name": "工具",
      "items": [
        { "type": "app", "name": "记事本", "appId": "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "icon": "icons/xxxx.png" }
      ]
    },
    { "type": "app", "name": "Steam", "appId": "{7C5A40EF-...}\\Steam\\Steam.exe", "icon": "icons/yyyy.png" }
  ]
}
```

`showAllApps: true` 会退回展示全部应用；搜索始终覆盖全部应用。图标路径由 Rust 侧根据 `apps.json` 重新绑定，布局文件里写错图标不会生效。

## 开发与测试

```powershell
# 编译检查（很快）
cargo check

# 发布构建
cargo build --release
```

主进程日志在 `%TEMP%\lumen-rs.log`，会记录热键注册、Acrylic 是否成功、应用枚举结果等。

前端可通过 WebView2 远程调试：

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9229 --remote-allow-origins=*'
# 启动应用后：
node tools/cdp-eval.js 9229 "document.title" shot.png
```

`tools/e2e-live.js` 是一套针对真实 WebView2 的端到端脚本，覆盖可见性事件、打开文件夹、拼音搜索、加入/移出应用、重命名、拖拽重排、跨文件夹拖动、新建/解散文件夹等，并直接比对磁盘上的 `layout.json`。它假设了一个具体的示例布局，运行前请先备份自己的布局文件。

## 已知边界

- 仅支持 Windows；`src/main.rs` 中 Acrylic 调用为 Windows 专用实现。
- 应用枚举依赖系统自带的 Windows PowerShell 5.1 与 `Get-StartApps`。
- 没有图形化安装包：目前是单 exe + 可选图标文件；自启与快捷方式需自行创建。
- 从命令行用 `explorer.exe shell:AppsFolder\<appId>` 启动 AUMID 应用；路径型应用使用 `cmd /c start`。个别以特殊协议注册的启动器可能不在支持范围。
- 这是个人自用的桌面工具，不提供商业支持。

## 许可证

[MIT](LICENSE)。内嵌的 [pinyin-pro](https://github.com/zh-lx/pinyin-pro) 同样以 MIT 许可发布，其许可证见 `ui/vendor/pinyin-pro.LICENSE`。

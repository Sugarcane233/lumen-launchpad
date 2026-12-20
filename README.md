<div align="center">

# Lumen Launchpad

**A real liquid-glass app drawer for Windows 11 — 4.3 MB, native Rust, no Electron.**

Refractive glass rendered on the GPU, six hand-tuned themes, an edge dock that summons it in a keystroke.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Windows 11](https://img.shields.io/badge/Windows-11-0078D6?logo=windows&logoColor=white)](#)
[![Rust](https://img.shields.io/badge/Rust-Tauri%202-CE422B?logo=rust&logoColor=white)](#)
[![Release](https://img.shields.io/github/v/release/Sugarcane233/lumen-launchpad?include_prereleases&sort=semver)](https://github.com/Sugarcane233/lumen-launchpad/releases)

![Lumen Launchpad](docs/screenshots/glass-capture-v0.5.png)

[English](#english) · [简体中文](#简体中文)

</div>

---

## English

Lumen is a keyboard-first application launchpad that lives at the edge of your screen. Press **Ctrl + Shift + Space** (or hover the dock) and a pane of *actual* liquid glass slides over your wallpaper — apps, folders and search, refracting whatever is behind it.

Most "glass" launchers fake it with a flat blurred bitmap. Lumen renders **real refraction** on the GPU: a Direct3D 11 + DirectComposition backdrop samples the live screen and bends it through a lens shader, so the glass behaves like glass — edge highlights, frost, tint and saturation you can dial in live.

### Highlights

- 🌊 **True liquid glass** — GPU refraction (D3D11 + DirectComposition + a lens pixel shader), not a static acrylic blur. The pane syncs its dark/light material to the active theme.
- 🎨 **Six themes** — Midnight, Liquid Glass, Aurora, Dusk, Frost (light) and Noir, each with its own palette and glass mood.
- 🎚️ **Live glass tuning** — frost, tint, refraction and saturation sliders; drag them and the backdrop re-renders in real time.
- ⌨️ **Keyboard-first** — global hotkey, instant search, arrow-key navigation, `Esc` to dismiss.
- 🗂️ **Folders & layout** — group apps into folders, drag to arrange, and your layout is persisted safely to disk.
- 🪶 **Featherweight** — a single ~4.3 MB portable executable. Native Rust + Tauri 2, no Electron, no runtime to install.
- 🧲 **Edge dock** — parks off-screen when idle (zero taskbar clutter) and snaps back the instant you call it.

### Gallery

| Home | Dark glass |
|:---:|:---:|
| ![Home](docs/screenshots/home.png) | ![Dark glass](docs/screenshots/dark.png) |

| Folders | Theme picker |
|:---:|:---:|
| ![Folders](docs/screenshots/folder.png) | ![Theme picker](docs/screenshots/picker.png) |

### Install

**Portable (recommended):** grab `Lumen.exe` from the [latest release](https://github.com/Sugarcane233/lumen-launchpad/releases) and run it. It sits in the tray; press **Ctrl + Shift + Space** to open.

**Build from source** (Windows 11, [Rust](https://rustup.rs/) and the [Tauri 2 prerequisites](https://tauri.app/start/prerequisites/)):

```powershell
git clone https://github.com/Sugarcane233/lumen-launchpad.git
cd lumen-launchpad
cargo build --release
# binary at target/release/lumen.exe
```

The glass engine ([`rf-glass`](vendor/rf-glass), from the RustyFiles project, MIT) and a patched [`tao`](vendor/tao) are vendored, so a fresh clone builds offline with no extra setup.

### Usage

| Action | How |
|---|---|
| Open / close | **Ctrl + Shift + Space** (fallback **Ctrl + Alt + Space**), tray icon, or hover the edge dock |
| Search | just start typing |
| Navigate | arrow keys, `Enter` to launch |
| Dismiss | `Esc` or click outside |
| Tune the glass | settings → frost / tint / refraction / saturation sliders |

### How the glass works

Lumen embeds the **HyperGlass** engine (`rf-glass`): a capture pass grabs the screen region behind the window, a lens shader refracts it through a signed-distance-field pane, and DirectComposition composites it *under* the WebView. The result is genuine refraction with frost and tint — and because the engine exposes a live `set_dark`, switching themes flips the whole pane between smoked-dark and bright-light glass without a restart.

### Credits

- Glass engine: [`rf-glass`](vendor/rf-glass) from the **RustyFiles** project (MIT).
- Built with [Tauri 2](https://tauri.app/) and [Rust](https://www.rust-lang.org/).

### License

[MIT](LICENSE) © 2026 Sugarcane233

---

## 简体中文

Lumen 是一个住在屏幕边缘的键盘优先应用抽屉。按下 **Ctrl + Shift + Space**（或把鼠标移到边缘 dock），一整块*真正*的液态玻璃就滑过你的壁纸——应用、文件夹、搜索，把背后的画面真实地折射出来。

大多数「玻璃」启动器是用一张模糊贴图糊弄的。Lumen 在 GPU 上渲染**真实折射**：Direct3D 11 + DirectComposition 背景层实时采样屏幕，透过透镜 shader 把画面弯折，所以玻璃表现得像玻璃——边缘高光、磨砂、染色、饱和度都能实时调。

### 亮点

- 🌊 **真液态玻璃**——GPU 折射（D3D11 + DirectComposition + 透镜像素 shader），不是静态亚克力模糊；玻璃底色随主题明暗自动同步。
- 🎨 **六套主题**——午夜蓝、液态玻璃、极光、暮霞、霜白（浅色）、黑金。
- 🎚️ **实时调玻璃**——磨砂 / 染色 / 折射 / 饱和度滑条，拖动即重渲染。
- ⌨️ **键盘优先**——全局热键、即输即搜、方向键导航、`Esc` 收起。
- 🗂️ **文件夹与布局**——应用分组、拖拽排列，布局安全落盘。
- 🪶 **极轻**——单个约 4.3 MB 便携 exe，原生 Rust + Tauri 2，无 Electron、无需运行时。
- 🧲 **边缘 dock**——空闲时停到屏幕外（任务栏零占位），一唤即回。

### 安装

**便携版（推荐）**：从 [最新 Release](https://github.com/Sugarcane233/lumen-launchpad/releases) 下载 `Lumen.exe` 直接运行，托盘常驻，按 **Ctrl + Shift + Space** 唤出。

**从源码构建**（Windows 11，装好 [Rust](https://rustup.rs/) 与 [Tauri 2 依赖](https://tauri.app/start/prerequisites/)）：

```powershell
git clone https://github.com/Sugarcane233/lumen-launchpad.git
cd lumen-launchpad
cargo build --release
# 产物在 target/release/lumen.exe
```

玻璃引擎 [`rf-glass`](vendor/rf-glass)（来自 RustyFiles 项目，MIT）和补丁版 [`tao`](vendor/tao) 已随仓库 vendored，clone 下来即可离线构建。

### 许可

[MIT](LICENSE) © 2026 Sugarcane233

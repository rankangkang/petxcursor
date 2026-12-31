<div align="center">
  <img src="docs/assets/icon-black-cat.png" alt="petxcursor logo" width="112" height="112" />

  <h1>petxcursor</h1>

  <p>
    <strong>轻量、零 GPU 的跨平台桌面宠物与光标伴侣（macOS / Windows）。</strong><br />
    受 <a href="https://play.catcursor.space/">Cat Cursor</a> 启发、基于 <strong>Rust + <code>egui</code></strong> 独立实现，拥有原生透明穿透覆盖层、按需释放的设置窗口内存与 10 只 3D 萌宠。
  </p>

  <p>
    <a href="https://github.com/rankangkang/petxcursor/actions/workflows/ci.yml">
      <img src="https://github.com/rankangkang/petxcursor/actions/workflows/ci.yml/badge.svg" alt="CI" />
    </a>
    <a href="https://github.com/rankangkang/petxcursor/releases">
      <img src="https://img.shields.io/github/v/release/rankangkang/petxcursor?label=release&color=2b2d31" alt="Release" />
    </a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-2b2d31" alt="Platform: macOS | Windows" />
    <img src="https://img.shields.io/badge/built%20with-Rust-b7410e" alt="Built with Rust" />
    <img src="https://img.shields.io/badge/license-MIT-3b82f6" alt="License: MIT" />
  </p>

  <p>
    <a href="README.md">English</a> &middot; <strong>简体中文</strong>
  </p>

  <p>
    <a href="#内置宠物">内置宠物</a> &middot;
    <a href="#核心亮点">核心亮点</a> &middot;
    <a href="#指针样式">指针样式</a> &middot;
    <a href="#快速开始">快速开始</a> &middot;
    <a href="#自定义宠物包">宠物包</a> &middot;
    <a href="#架构与开发">架构</a> &middot;
    <a href="#致谢">致谢</a>
  </p>
</div>

<p align="center">
  <img src="docs/assets/pets-showcase.png" alt="petxcursor 内置 6 只 3D 宠物的 9 种姿态与特效展示" width="100%" />
  <br />
  <sub>
    由 <code>petxcursor --smoke-check</code> 实时渲染 &mdash;
    待机 &middot; 行走 &middot; 奔跑 &middot; 坐下 &middot; 伸懒腰 &middot; 睡觉 (Zzz) &middot; 拍爪 &middot; 呼噜 &middot; 旋转摔倒
  </sub>
</p>

---

## 内置宠物

开箱即用 10 只 3D 内置伙伴 —— 6 只经典猫狗（四只猫咪与两只柴犬）外加 4 只 PetPack v2 萌宠与浮游生物（**金丝熊** `builtin-golden-hamster`、**围巾企鹅** `builtin-scarf-penguin`、**小雪幽灵** `builtin-snow-ghost`、**薄荷史莱姆** `builtin-mint-slime`）—— 每只都配有按物种调音的合成互动音效，而且你还可以**独立切换**程序坞 / Finder / 窗口的应用图标，不必与当前陪伴宠物相同。

<div align="center">
  <table>
    <tr>
      <td align="center" width="118">
        <img src="docs/assets/icon-black-cat.png" width="84" alt="小黑猫" /><br />
        <strong>小黑猫</strong><br />
        <sub><code>builtin-black-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-orange-cat.png" width="84" alt="小橘猫" /><br />
        <strong>小橘猫</strong><br />
        <sub><code>builtin-orange-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-tuxedo-cat.png" width="84" alt="奶牛猫" /><br />
        <strong>奶牛猫</strong><br />
        <sub><code>builtin-tuxedo-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-calico-cat.png" width="84" alt="三花猫" /><br />
        <strong>三花猫</strong><br />
        <sub><code>builtin-calico-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-shiba-yellow.png" width="84" alt="黄柴犬" /><br />
        <strong>黄柴犬</strong><br />
        <sub><code>builtin-shiba-yellow</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-shiba-black.png" width="84" alt="黑豆柴" /><br />
        <strong>黑豆柴</strong><br />
        <sub><code>builtin-shiba-black</code></sub>
      </td>
    </tr>
  </table>
</div>

> 想换上自己的角色？直接把 `PetPack v1`/`v2` 目录或 `.petpack` / `.zip` 压缩包拖进 **偏好设置 &rarr; 宠物包** 即可。

---

## 核心亮点

| | 特性 | 说明 |
| :---: | :--- | :--- |
| &#x26A1; | **原生极轻** | 无 Electron、无 WebView，常驻模式不初始化任何 GPU 上下文。使用 `tiny-skia` 纯 CPU 复用局部 `Pixmap` 合成，配合原生穿透窗口（macOS `NSPanel` + `CALayer`，Windows `UpdateLayeredWindow` + Per-Monitor DPI V2）。 |
| &#x1F9E0; | **设置窗口零残留** | `eframe` + `egui` 工作室窗口（**舞台** / **偏好** / **宠物包**）作为独立子进程（`--settings`）通过 JSON-Lines stdio IPC 通信。关闭窗口即退出进程，操作系统立即回收 **100%** 的 UI 与字体内存。 |
| &#x1F43E; | **自然 3D 动态** | 平滑步态切换、连续转向、疾跑跟随、点击/滚动/晃动反应、毛线球与小骨头物理互动，以及 `Zzz`、爱心、晕眩星星、拍击等程序化特效。 |
| &#x1F441;&#xFE0F; | **智能防遮挡** | 支持**闪避**、**淡出**、**闪避并淡出**、**聚光灯镂空**多种防遮挡策略，并在文本输入光标附近自动缩小，绝不挡住操作。 |
| &#x1F6E1;&#xFE0F; | **专注与安全恢复** | 全屏应用或黑名单应用获焦时自动隐藏并恢复原生光标。替换模式下在快捷键、休眠唤醒、切换桌面空间时立即还原，Windows 下还配有极简 `--watchdog` 进程在崩溃后自动恢复系统光标。 |
| &#x1F50A; | **5 秒空闲释放音频** | 内置猫狗分物种合成音效，也支持宠物包自定义音频；静音或空闲 5 秒后自动销毁 `rodio::OutputStream` 并退出音频线程，不占后台设备。 |
| &#x1F310; | **完整中英双语** | 托盘菜单、提示文本、状态徽章、校验报错与设置界面均跟随语言设置实时切换（**简体中文** / **English**）。 |
| &#x1F504; | **自动检测更新** | 启动后查询 GitHub Releases；发现新版本时可从托盘或设置页下载对应平台压缩包，并用官方 SHA-256 校验后再保存。 |

---

## 指针样式

随时在菜单栏/托盘小爪子图标或 **舞台** 页面切换。所有自定义样式在悬停文本、链接、缩放边缘时都会自动形变回语义系统光标。

| 样式 | 模式 | 效果 |
| :--- | :--- | :--- |
| **系统光标** *(默认)* | 伴侣模式 | 完全不改动系统原生光标，宠物在旁边陪伴跟随，零光标 Hook。 |
| **柔和圆点** | 替换模式 | 抗锯齿圆点，按需丝滑形变为文本工字、手型、缩放箭头等语义光标。 |
| **激光点** | 替换模式 | 明亮激光红点，带宠物在屏幕上追光互动。 |
| **毛线球** | 替换模式 | 可滚动的 3D 毛线球，会响应移动与小爪拍击。 |
| **小骨头** | 替换模式 | 可爱的小骨头指针，和黄柴犬、黑豆柴绝配。 |

---

## 快速开始

### 下载预编译版本

前往 [**GitHub Releases**](https://github.com/rankangkang/petxcursor/releases) 下载对应平台压缩包：

- **macOS（Apple Silicon）**：`petxcursor-<version>-macos-arm64.zip` &rarr; 解压后将 `petxcursor.app` 拖入 `/Applications`
- **macOS（Intel）**：`petxcursor-<version>-macos-x86_64.zip` &rarr; 解压后将 `petxcursor.app` 拖入 `/Applications`
- **Windows（x64 绿色版）**：`petxcursor-<version>-windows-x64.zip` &rarr; 解压后运行 `petxcursor.exe`

> 可使用同目录下的 `.sha256` 文件校验下载完整性。

应用启动约 15 秒后会读取 GitHub `releases.atom` 检测更新，之后大约每小时再查一次；休眠唤醒后也会补查。发现新版本时不会自动覆盖安装，可在菜单栏/托盘选择 **下载更新**，或打开 **偏好设置 → 关于** 检查并下载。下载前会再核对一次最新版本，完成后校验 SHA-256，并在访达 / 文件资源管理器中显示压缩包；请退出当前进程后再替换 `.app` 或 `petxcursor.exe`。可在偏好设置中关闭自动检查。

### 默认快捷键

| 平台 | 暂停 / 显示快捷键 | 作用 |
| :--- | :--- | :--- |
| **macOS** | `Cmd+Option+Ctrl+P` | 立即隐藏或显示宠物，并恢复原生系统光标。 |
| **Windows** | `Ctrl+Alt+Shift+P` | 立即隐藏或显示宠物，并恢复原生系统光标。 |

可在 **偏好** 页面自定义（对应 `config.toml` 中的 `pause_hotkey`）。

### 常用命令行参数

```bash
petxcursor                                          # 启动常驻桌面覆盖层与托盘小爪子图标
petxcursor --pack builtin-shiba-yellow --scale 1.2  # 启动时指定初始宠物包与缩放比例
petxcursor --mode replace                           # 以替换光标模式启动
petxcursor --settings                               # 单独打开 egui 工作室设置窗口
petxcursor --smoke-check ./smoke-output             # 运行离线自检并导出展示图
petxcursor --export-template ./my-pet --pack builtin-orange-cat
petxcursor --export-icon ./icon.png --pack builtin-calico-cat --size 512
```

---

## 自定义宠物包

从任意内置宠物导出一份可直接编辑的 **PetPack v1/v2** 模板（v2 内置包导出纯 `pack.toml`，经典猫狗同时导出精灵图与图标）：

```bash
cargo run -p petxcursor-app -- --export-template ./my-cat-pack --pack builtin-orange-cat
```

**PetPack v1 &amp; v2** 还支持零美术资源的 3D 程序化宠物包，直接在 `pack.toml` 中声明 `quadruped`、`critter`、`floater` 三种体型，以及可组合部件、3D 纹饰、自定义表情和次级运动。打包前先渲染并检查四张离线验证图：

```bash
cargo run -p petxcursor-app -- --preview-rig .agents/skills/create-petpack/examples/scarf-penguin-v2 --out ./rig-preview
```

`--preview-rig` 会生成 `turntable-idle.png`、`turntable-walk.png`、`poses-sheet.png` 和 `silhouette-compare.png`。

> **用 AI 创建宠物包：** 本仓库内置了 [`create-petpack`](.agents/skills/create-petpack/SKILL.md) Agent Skill（兼容 Antigravity、Codex、Claude Code 等支持 `SKILL.md` 的工具），并附带零依赖校验与打包脚本 `validate_and_package.py`。

通过 [`skills.sh`](https://skills.sh) CLI 一键全局安装，然后直接让 AI 按该 skill 制作你的专属宠物：

```bash
# 一键全局安装（跳过交互提示）
npx skills add rankangkang/petxcursor --skill create-petpack -g -y

# 交互式安装（自选项目级/全局与目标 Agent）
npx skills add rankangkang/petxcursor --skill create-petpack

# 仅安装到指定 Agent（如 claude-code、codex、cursor、antigravity）
npx skills add rankangkang/petxcursor --skill create-petpack -g -a claude-code cursor -y
```

把生成的 `.petpack` 拖入 **偏好设置 &rarr; 宠物包** 即可。

```text
my-cat-pack/
├── pack.toml            # 必填清单文件（schema_version = 1 或 2）
├── icon.png             # 可选卡片 / 应用图标缩略图
├── sprites/
│   └── sheet.png        # PNG 或 WebP 精灵图
└── sounds/              # 可选自定义音频（WAV / OGG / MP3）
    ├── meow.ogg         # 支持键名：meow, purr, paw, tap, roll,
    ├── purr.ogg         #   alert, wake, rub, drop, sleep
    └── paw.ogg
```

<details>
<summary><strong>清单规范、动作降级链与导入安全限制</strong></summary>

- **最少动作要求**：仅 `animations.idle` 与 `animations.walk` 必填。未提供的动作（`run`、`sit`、`stretch`、`lie_down`、`sleep`、`wake`、`paw_left`、`paw_right`、`paw_both`、`drag`、`roll`、`purr`、`fall`、`meow`）会自动沿规范降级链平滑回退，并保留程序化特效。
- **3D 骨骼规范**：`schema_version = 1` 保留原四足骨骼；`schema_version = 2` 新增 `quadruped`/`critter`/`floater` 体型、`[[rig.parts]]`、`[[rig.markings]]`、`[rig.face]` 和次级运动。两级 LOD 均限制为 `224` 个椭球与 `48` 个跨度。
- **支持的方向布局**：`"1_flip"`（单行自动水平翻转）、`"2_lr"`、`"4_dir"`、`"8_dir"`。
- **安全校验**：阻止路径穿越、符号链接逃逸、压缩炸弹（单文件 `16 MiB` / 总包 `64 MiB`）、超大精灵图（上限 `4096 × 4096`）与超额像素预算（`32M px`），并提供双语报错诊断。

</details>

---

## 架构与开发

单一二进制（`petxcursor`），三种各司其职的运行模式：

```mermaid
flowchart LR
    Resident["常驻覆盖层（默认）\nNSPanel / Win32 Layered + 托盘"]
    Settings["工作室设置窗口（--settings）\neframe + egui 子进程"]
    Watchdog["Windows 守护进程（--watchdog）\n崩溃光标自动恢复"]
    Core["Core + Pack + Render\n纯 CPU tiny-skia"]

    Core --> Resident
    Resident <-->|"JSON-Lines stdio IPC"| Settings
    Resident -.->|"仅替换模式启用"| Watchdog
```

| Crate | 职责 |
| :--- | :--- |
| `petxcursor-core` | 跟随物理、16 动作状态机、光标形变与恢复守卫、黑名单/全屏策略、原子 TOML 配置、IPC 协议。 |
| `petxcursor-pack` | `PetPack v1/v2` 清单与归档加载器（含安全校验）、图集缓存、10 只内置宠物（6 经典 + 4 内嵌 v2）、图标渲染与模板导出。 |
| `petxcursor-render` | 纯 CPU `tiny-skia` 局部合成器、3D 程序化骨骼与毛色渲染、圆角徽章应用图标生成器、抗锯齿光标与特效。 |
| `petxcursor-platform` | 跨平台抽象（`PlatformOverlay`、`CursorController`、`InputSampler`、`ForegroundMonitor`、`Autostart`），含 macOS（`objc2`）、Windows（`windows`）与 `stub` 后端。 |
| `petxcursor-settings` | 按需启动的 `eframe + egui` 设置界面（**舞台** / **偏好** / **宠物包**），支持实时预览与拖拽导入。 |
| `petxcursor-app` | 单二进制 CLI 与运行时协调器（`resident`、`companion`、`audio`、`tray`、`hotkey`、`settings_proc`、`smoke`、`watchdog_win`）。 |

<details>
<summary><strong>构建、测试、打包与发布命令</strong></summary>

### 开发与测试

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 在 macOS 或 Linux 上交叉检查 Windows 目标
cargo check --workspace --target x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu -- -D warnings

# 运行离线自检并本地启动
cargo run -p petxcursor-app -- --smoke-check ./smoke-output
cargo run -p petxcursor-app
```

### 桌面打包

```bash
# macOS（生成带 LSUIElement = true、.icns 与 ad-hoc 签名的 .app、.zip 与 .sha256）
bash scripts/package-macos.sh
```

```powershell
# Windows（生成含 PerMonitorV2 清单、.ico 与 README 的绿色 .zip 与 .sha256）
pwsh -File scripts/package-windows.ps1
```

### 发布流程

推送 tag 会触发 GitHub Actions 构建并验证 Windows x64 绿色包；macOS 包（`arm64` 与 `x86_64`）在本地构建，与 CI 产物汇总校验 SHA-256 后统一发布到 GitHub Releases。

```bash
# 1. 更新 Cargo.toml 版本号，提交、打 tag 并推送
git tag v0.1.0
git push origin v0.1.0

# 2. 在 macOS 上切换到该 tag 提交后执行：
bash scripts/publish-release.sh v0.1.0
```

带有后缀的预发布版本（如 `v0.2.0-beta.1`，需与 `Cargo.toml` 保持一致）会自动标记为 GitHub prerelease，不会覆盖最新稳定版。

</details>

---

## 致谢

本项目受 [**Cat Cursor**](https://play.catcursor.space/)（原作者：**Bitan Paul** / [`@bitan_builds`](https://x.com/bitan_builds)）启发，是一个基于 **Rust + `egui`** 独立实现与探索的版本。

向原作者的创意与用心致敬！如果你喜欢这个点子，也请前往并支持原作者的 [Cat Cursor](https://play.catcursor.space/)。

内置的 **围巾企鹅**（`builtin-scarf-penguin`）为个人学习与非官方致敬作品，造型参考了经典企鹅吉祥物设计规范（含腾讯 [QQ Design 形象规范](https://qq.design/brand/BrandDesign/ImageSpecification/)），相关原始品牌形象权利归原权利人所有。

---

<div align="center">
  <sub>基于 <strong>MIT License</strong> 开源 &middot; <a href="https://github.com/rankangkang/petxcursor">rankangkang/petxcursor</a></sub>
</div>

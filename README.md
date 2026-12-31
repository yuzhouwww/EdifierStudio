# Edifier Studio

> **超轻量、免账号、模块化旗舰级漫步者桌面音箱控制台**（基于 **Tauri v2 + Rust + React/TypeScript**）  
> Ultra-lightweight (~12 MB) native Windows acoustic & RGB controller for **EDIFIER R20** and extensible Edifier USB HID / BLE speakers — replacing the bloated 1.1 GB official TempoHub app.  
> macOS 版本已在 **MacBook Pro M1 Pro + EDIFIER R20** 上实测（分支 `feat/macos-support`，需要 macOS 13+）；各功能验证状态见下文「macOS 支持」表格。

[![Build Windows EXE](https://img.shields.io/badge/Build-GitHub%20Actions%20Windows%20x64-amber?style=flat-square)](#编译与下载)
[![Build macOS App](https://img.shields.io/badge/Build-GitHub%20Actions-macOS%20arm64-lightgrey?style=flat-square)](#编译与下载)
[![Tech Stack](https://img.shields.io/badge/Stack-Tauri%20v2%20%7C%20Rust%20%7C%20React-22d3ee?style=flat-square)](#技术栈与架构)
[![License: MIT](https://img.shields.io/badge/License-MIT-emerald?style=flat-square)](LICENSE)

---

## 为什么做这个项目？

官方 **EDIFIER TempoHub** 安装体积超过 **1.1 GB**（打包了 PyTorch、FFmpeg、3D 模型、QQ 音乐 SDK 与大量无关组件），在桌面端经常出现**识别不到设备、启动缓慢、必须登录云端账号、基础调音功能偏少**的问题。

**Edifier Studio** 通过对 **EDIFIER R20** 免驱 USB HID 接口（`VID_2D99 / PID_A121 / UsagePage 0xFF14`）的实测验证，实现了：
- **极致轻量**：All-in-One 便携单文件 `.exe`（约 **10–15 MB**），对比官方缩减约 **99%** 体积；
- **毫秒秒连**：Rust 原生 `hidapi` 直连硬件，单帧往返延迟仅 **~2.2 ms**，彻底告别识别失败；
- **把选择权还给用户**：所有额外后台模块（音乐律动、屏幕拾色、动态等响度、应用联动、托盘常驻、全局快捷键、开机自启）**默认全部关闭**，提供**独立总开关**，关闭即刻销毁工作线程（**0% CPU、零钩子、零进程扫描**）；
- **硬件潜能挖掘 + 旗舰功能越级**：不仅解锁了 R20 隐藏的**硬件 6 段自定义中心频点 EQ**，还可选接入开源 **Equalizer APO** 实现“关闭本软件后依然全局生效”的桌面声学补偿与无限段 PEQ；
- **多漫步者设备可扩展架构**：通过声明式 JSON 设备能力档案驱动 UI 与协议，支持热加载外部新机型配置，方便持续适配更多漫步者音箱。

---

## 核心功能与三层生效机制

| 生效层级 | 关闭本软件后 | 换手机蓝牙后 | 包含功能 |
| :--- | :---: | :---: | :--- |
| **第 1 层：写入音箱芯片闪存**<br>（纯硬件 USB HID 直控） | ✅ **持续生效** | ✅ **持续生效** | • 硬件功放音量 (`0–16`) 与输入源切换（USB 声卡 / 蓝牙 6.0）<br>• 预设音效（音乐 / 游戏 / 电影 / DIY）<br>• **6 段硬件半参数 EQ（支持 40Hz–18kHz 自定义中心频点 + ±6dB 增益）**<br>• 内置 R20 硬件声学预设库（无限本地保存 + JSON 导入导出）<br>• 7 种硬件 RGB 氛围灯效、24-bit 纯色静光、亮度与速率<br>• 硬件左右声道互换、蓝牙提示音开关、定时关机 |
| **第 2 层：Windows 系统底层音频引擎**<br>（可选一键挂载开源 Equalizer APO） | ✅ **持续生效** | ❌ 仅本电脑 | • **R20 桌面与贴墙声学补偿向导**（对标 KEF Connect / Genelec GLM：削减 115Hz 贴墙堆积与 185Hz 桌面 SBIR 反射轰鸣）<br>• **2.75" 小单元防拍边高通低切保护**（默认 70Hz）<br>• **无限段参数均衡器 PEQ**（`PK / LSC / HSC / HPQ / LPQ`，自动防削波 Preamp）<br>• **心理声学虚拟低音**、**近场立体声声场展宽**、**人声清晰 (Dialog+)**、**深夜观影模式** |
| **第 3 层：按需启停动态服务**<br>（**默认关闭**，独立开关控制） | ❌ 关即停线程 | ❌ 仅本电脑 | • **全系统音乐律动**：WASAPI Loopback 512 点 FFT 频谱直推 R20 RGB（免绑 QQ 音乐）<br>• **屏幕拾色同步 (Ambilight)**：32×18 超低占用屏幕采样实时驱动底座氛围灯<br>• **动态等响度补偿**：监听 Core Audio 系统音量，小音量按 ISO-226 自动补足高低频<br>• **应用联动自动切情景**：检测指定前台游戏/播放器自动切换硬件 EQ 与灯效<br>• **系统托盘常驻 / 开机自启 / 全局快捷键 (`Ctrl+Alt+↑/↓/I`)** |

---

## EDIFIER R20 实测 USB HID 协议摘要

经实际硬件抓包与验证（EDIFIER R20，固件 `v1.0.1`）：
- **USB 标识**：`VID = 0x2D99`, `PID = 0xA121`
- **控制接口**：`MI_04 Col02` -> `Usage Page = 0xFF14`, `Usage = 0x0001`（64 字节固定报文，Windows 免驱）
- **帧格式**：
  - 发送（Host → R20）：`2E AA EC <CMD> <LEN_HI> <LEN_LO> <PAYLOAD...> <SUM8> [00 补齐至 64B]`
  - 响应（R20 → Host）：`2F BB EC <CMD> <LEN_HI> <LEN_LO> <PAYLOAD...> <SUM8> [00 补齐至 64B]`
  - 校验和：`SUM8 = sum(从 0xAA/0xBB 到 PAYLOAD 末尾) & 0xFF`（不含 Report ID）

| 功能 | 查询指令 | 写入指令 | 已验证载荷格式 |
| :--- | :---: | :---: | :--- |
| 设备名 / 固件 / MAC | `0xC9` / `0xC6` / `0xC8` | — | 只读返回 UTF-8 / `[major, minor, patch]` / 6B MAC |
| 硬件音量 | `0x66` (`[max, cur]`) | `0x67` | `[level]` (`0x00..0x10`) |
| 输入源 | `0x61` (`[04, src]`) | `0x62` | `[0x04, source_id]` (`0x01`=蓝牙, `0x02`=USB 声卡，带 table_id 前缀；macOS 实测生效) |
| EQ 模式 | `0xC3` | `0xC4` | `[mode_id]` (`0`=音乐, `1`=游戏, `2`=电影, `3`=DIY) |
| 6 段自定义频点 EQ | `0x43` | `0x44` | `[band_idx, freq_hi, freq_lo, gain_raw]` (`gain_raw = dB + 6`) |
| RGB 氛围灯效 | `0x6A` | `0x6B` | `[0x16, mode, R, G, B, brightness, speed]`（Mode `04` 实测单包即亮，RTT 2.2 ms） |
| 左右声道互换 | `0xBB` (`[04, ch]`) | `0xBC` | `[0x04, option_id]` (`0x01`=主右副左, `0x02`=主左副右) |
| 蓝牙提示音 | `0x86` (`[02, en]`) | `0x87` | `[0x02, 0x01, en]`（3 字节：`en` `0x01`=开 / `0x00`=关；2 字节载荷会被回显但不生效，macOS 实测） |
| 定时关机 | `0xD0` | `0xD1` / `0xD2` | `[minutes]` / `[]` 取消 |

---

## 扩展其他漫步者设备

Edifier Studio 采用 **Transport 抽象层 (`UsbHid` / 预留 `BleGatt`) + 声明式设备档案 (`profiles/*.json`) + 能力驱动动态 UI** 架构：
- 内置档案位于 [`src-tauri/profiles/`](src-tauri/profiles/)（已包含实测的 `edifier_r20.json`，以及 `edifier_halo_pixelbar.json`、`edifier_m60_ble.json` 扩展模板）；
- **无需重新编译**：将新机型的 JSON 档案放入 `%APPDATA%\EdifierStudio\profiles\`（macOS 为 `~/Library/Application Support/EdifierStudio/profiles/`）后重启软件即可自动加载识别；
- 详细字段规范与抓包方法见 [多设备适配开发指南 (`docs/ADDING_DEVICES.md`)](docs/ADDING_DEVICES.md)。

---

## 可选进阶配置：Equalizer APO（PC 系统级 DSP）

如果仅使用**音箱硬件控制、硬件 6 段自定义频点 EQ、RGB 氛围灯、全系统音乐律动、屏幕拾色同步、应用联动**，**无需安装任何额外组件**，直接运行单文件 `EdifierStudio-Portable-x64.exe` 即可。

如需开启 **“旗舰 PC DSP（桌面声学补偿 / 无限段 PEQ / 虚拟低音 / 动态等响度，且关闭软件依然生效）”**：
1. 打开本软件的「旗舰 PC DSP」页面，点击 **下载官方 Equalizer APO**（约 3 MB，开源免费无广告），安装时在 Configurator 中勾选 `扬声器 (EDIFIER R20)`；
2. 回到本软件点击 **一键挂载并授权目录**（仅需授权一次，只追加一行 `Include: edifier_studio.txt`，不会覆盖你原有的任何配置）；
3. 之后所有声学调校均在 Edifier Studio 面板中毫秒级热生效，无需再打开 Equalizer APO 原生界面。

---

## macOS 支持

分支：`feat/macos-support`（需要 macOS 13+）。核心 USB HID 直连协议与 Windows 完全一致，macOS 适配主要替换系统级能力（屏幕取色、媒体封面、前台应用、菜单栏、快捷键、打包）。

**实测环境**：MacBook Pro M1 Pro（macOS 27.3.1），通过 USB 连接 EDIFIER R20。

### 适配进度

| 功能 | 状态 |
| :--- | :---: |
| 设备扫描与连接 | ✅ 已验证 |
| 硬件音量滑块 | ✅ 已验证 |
| 输入源切换（USB / 蓝牙） | ✅ 已验证 |
| 左右声道互换 | ✅ 已验证 |
| 蓝牙连接提示音 | ✅ 已验证 |
| 内置灯光模式（流光 / 内置律动 / 潮汐 / 纯色 / 呼吸 / 波浪 / 关闭） | ✅ 已验证 |
| 灯光颜色 / 亮度 / 速度调节 | ✅ 已验证 |
| 音乐律动（系统音频回环 + FFT） | ✅ 已验证 |
| 歌曲封面取色 | ✅ 已验证 |
| 屏幕光同步（Ambilight） | ✅ 已验证 |
| 菜单栏图标（模板图适配） | ✅ 已验证 |
| 定时关机 | 未测试 |
| EQ 模式切换（音乐 / 游戏 / 电影 / 自定义） | 未测试 |
| 6 段硬件 EQ | 未测试 |
| EQ 自定义预设（保存 / 删除 / 导入 / 导出） | 未测试 |
| 场景联动（按前台应用切换） | 未测试 |
| 菜单栏菜单（打开主界面 / 输入源 USB / 输入源蓝牙 / 退出） | 未测试 |
| 开机自启动（静默到菜单栏） | 未测试 |
| 全局快捷键（⌘ + ⌥ + ↑ / ↓ / I） | 未测试 |
| 后台自动重连 | 未测试 |
| 防休眠保活 | 未测试 |
| 自定义设备档案目录热加载 | 未测试 |
| USB 软重置 | 未测试（降级实现） |
| 电脑音效增强（Equalizer APO / PEQ） | 不适用（仅 Windows） |
| 动态等响度 | 不适用（仅 Windows） |

---

## 编译与下载

### 方式一：GitHub Actions 云端自动构建（推荐，无需本地装 Rust/Node）
- 每次推送到 `main` 分支，GitHub Actions 会自动运行 TypeScript 检查、Rust 协议与 DSP 单元测试，并在 **Actions** 产出：
  - Windows：`EdifierStudio-Windows-x64` → `EdifierStudio-Portable-x64.exe`（All-in-One 便携单文件版）、`Edifier Studio_*_x64-setup.exe`（NSIS 安装包）
  - macOS（Apple Silicon）：`EdifierStudio-macOS-arm64` → `EdifierStudio-macOS-arm64.app.zip`、`EdifierStudio_<version>_aarch64.dmg`
- 推送 `v*` 标签（如 `git tag v1.0.0 && git push --tags`）会自动创建 GitHub Release 并附带上述二进制文件。

### 方式二：本地构建
Windows 需要 Node.js 20+、Rust Stable 工具链与 Windows WebView2 Runtime（Windows 10/11 默认内置）；macOS 需要 Xcode Command Line Tools 与 macOS 13+：
```bash
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build                          # Windows
npx tauri build --bundles dmg
```

---

## 安全与免责声明

- 本项目为社区开源工具，与漫步者（EDIFIER）官方无隶属关系。
- 软件**零网络遥测、零强制登录、绝不执行高风险固件刷写 (OTA/DFU)**，所有 HID 操作均为安全的参数读写。如需升级音箱固件，请使用官方手机端 EDIFIER ConneX。

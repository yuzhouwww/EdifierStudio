# AGENTS.md

面向在本仓库工作的开发者与 AI Agent。面向用户的功能说明与 macOS 适配进度表见 [README.md](README.md)。

## 1. 项目概览

- **技术栈**：Tauri v2 + Rust + React / TypeScript，控制 EDIFIER R20（及可扩展的漫步者 USB HID / BLE 音箱）。
- **平台**：Windows 为主平台；macOS 适配在分支 `feat/macos-support`（最低 macOS 13.0）；其他平台仅有编译 stub。
- **目录**：
  - `src/`：前端（`App.tsx`、`components/`、`api/tauri.ts`、`types/edifier.ts`）。
  - `src-tauri/src/lib.rs`：Tauri 命令、全局快捷键、托盘、单实例、事件循环。
  - `src-tauri/src/protocol/`：`transport.rs`（Windows 原生 HID / 非 Windows hidapi fallback）、`device.rs`、`codec.rs`、`profile.rs`。
  - `src-tauri/src/services/`：`lighting_engine.rs`、`ambilight.rs`、`music_rhythm.rs`、`media_color.rs`、`auto_profile.rs`、`loudness.rs`、`connection_guard.rs`，以及 macOS 专属 `macos_audio.rs`、`macos_media.rs`。
  - `src-tauri/src/dsp/equalizer_apo.rs`、`src-tauri/src/win32_native.rs`：Windows 专属。
  - `src-tauri/src/macos_native.rs`、`src-tauri/tauri.macos.conf.json`、`src-tauri/resources/mediaremote-adapter/`：macOS 专属。
  - `src-tauri/profiles/*.json`：声明式设备档案；用户热加载目录 `~/Library/Application Support/EdifierStudio/profiles/`（Windows 为 `%APPDATA%\EdifierStudio\profiles\`）。
- **Git 约定**：
  - `src-tauri/Cargo.lock` 与 `.workbuddy/` 不跟踪（已在 `.gitignore`），不要强制 `git add`。
  - 重写或重排历史时保留每个提交原有的 author / committer 时间（`git commit-tree` 或显式 `GIT_*_DATE`），除非用户明确要求修改。
  - README 适配进度表只对**用户明确确认验证正常**的功能标 `✅ 已验证`，其余一律 `未测试`；不要自行推断为已验证。

## 2. 构建与测试

通用命令：

```bash
npm install
npm run build                                          # 前端类型检查 + Vite 打包
cargo test --manifest-path src-tauri/Cargo.toml        # Rust 单元测试
```

### Windows

```bash
npx tauri build        # 产出 All-in-One 便携 exe + NSIS 安装包
```

前置：Node.js 20+、Rust stable、WebView2 Runtime（Win10/11 内置）。

### macOS

前置：macOS 13+（ScreenCaptureKit 音频回环要求）、Xcode Command Line Tools、Rust stable、Node.js 22。

开发构建（一次产出 `.app` 与 `.dmg`）：

```bash
npx tauri build --bundles dmg
```

产物：

- App：`src-tauri/target/release/bundle/macos/Edifier Studio.app`（约 5 MB，Apple Silicon）
- DMG：`src-tauri/target/release/bundle/dmg/EdifierStudio_<version>_aarch64.dmg`

> 若本机的 `bundle_dmg.sh` 因新版 `hdiutil` 输出格式变化而失败（grep 匹配不到挂载设备），改用 `npx tauri build --bundles app` 后手动打包 DMG（CI 同样做法）：

```bash
VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
STAGE=$(mktemp -d)
ditto "src-tauri/target/release/bundle/macos/Edifier Studio.app" "$STAGE/Edifier Studio.app"
ln -s /Applications "$STAGE/Applications"
mkdir -p src-tauri/target/release/bundle/dmg
hdiutil create -volname "Edifier Studio" -srcfolder "$STAGE" -ov -format UDZO \
  "src-tauri/target/release/bundle/dmg/EdifierStudio_${VERSION}_aarch64.dmg"
rm -rf "$STAGE"
```

排障：release 构建若出现离奇的 proc-macro / derive 错误（`can't find crate`、`E0282`），通常是 `target/release/deps/*.dylib` 损坏或并发编译竞争导致。用 `CARGO_BUILD_JOBS=1 npx tauri build ...` 单线程构建，或删除损坏的 `lib*.dylib` 后重编。

CI：`.github/workflows/build.yml` 含 Windows job 与 macOS job（`macos-14`，只打 `.app` 再手动 zip/dmg）；推送 `v*` tag 时两个 job 各自调用 `softprops/action-gh-release` 上传各自产物（并发写同一 Release 属已知低风险，后续可统一为单 job 发布）。

## 3. macOS 本地签名、部署与启动

**每次 macOS 构建后都按以下流程部署**（用户约定：构建完自动替换 `/Applications` 并启动）：

1. 结束旧实例：`pkill -x edifier-studio`。
2. 用固定 Apple Development 证书重签 `.app`：

```bash
codesign --force --sign "Apple Development: Yu Zhou (X4687BJUB4)" \
  --identifier "com.edifierstudio.app" --timestamp=none \
  "src-tauri/target/release/bundle/macos/Edifier Studio.app"
```

3. 校验并部署：`codesign --verify --strict` 通过后，`rm -rf "/Applications/Edifier Studio.app"`，用 `ditto` 复制到 `/Applications/Edifier Studio.app`。
4. 若刚构建的 DMG 需要同步为已签名版本，用上面「手动打包 DMG」命令重新生成 DMG（覆盖旧文件）。
5. 启动 `open "/Applications/Edifier Studio.app"`，用 `pgrep -x edifier-studio` 确认进程。

**为什么必须重签**：Tauri 默认对产物做 ad-hoc 签名（仅 linker-signed），每次重新编译 CDHash 都会变化；macOS TCC 会把新构建当成全新 App，导致「屏幕录制 / 系统音频」授权失效，而配置里音乐律动/屏幕光同步通常是开启状态，于是每次重建后启动都会重复弹窗。固定 Apple Development 证书后，TCC 按 Bundle ID + 证书指定要求记录授权，跨构建保留。切换证书后第一次启动仍需在 `系统设置 → 隐私与安全性 → 屏幕与系统录音` 允许一次；之后同一证书 + Bundle ID 不变则不再弹。

分发注意：CI 产物没有本地证书，他人首次打开需右键 →「打开」，或执行 `xattr -dr com.apple.quarantine "/Applications/Edifier Studio.app"`；对外正式分发仍需 Developer ID 签名 + 公证。

## 4. macOS 平台实现与约定

### 平台隔离

- macOS 专属代码：`macos_native.rs`、`services/macos_audio.rs`、`services/macos_media.rs`、`services/ambilight.rs` 的 `mac_impl`、`services/media_color.rs` 的 macOS 模块。新增 macOS 依赖必须放在 `[target.'cfg(target_os = "macos")'.dependencies]`；`tauri.macos.conf.json` 只对 macOS 生效。
- Windows 专属：`win32_native.rs`、`transport.rs` 的 Windows 原生 overlapped HID、`lighting_engine.rs` 的 WASAPI、`media_color.rs` 的 SMTC loop、`dsp/equalizer_apo.rs`、动态等响度（`services/loudness.rs`）。macOS 使用 `fallback_hid`（hidapi / IOKit）。
- 前端通过 `get_platform_info` 返回的 `PlatformInfo` 判断能力：`supports_pc_dsp` / `supports_music_rhythm` / `supports_ambilight` / `supports_media_color` / `supports_usb_restart`。`DEFAULT_PLATFORM_INFO` 默认按 Windows 全 true，避免 Windows 首屏变化；macOS 上 `DspPanel` 提前返回不支持提示。
- 修改 `protocol/device.rs`、`lib.rs`、`lighting_engine.rs` 或前端共享组件会同时影响 Windows，合并前看第 6 节回归清单。

### 功能实现详情

| 功能 | macOS 实现 |
| :--- | :--- |
| HID 连接与写命令 | `hidapi`（IOKit），协议帧与 Windows 一致；`fallback_hid::exchange` 发送前清空残留输入（`drain_pending_input`）、跳过 `CC EC` 主动上报帧、按请求命令字匹配回复、沿用 Windows 的 MCU 节拍（`command_pacing_ms`）；`DeviceManager::connect` 重开前先释放旧 HID 句柄并等 60ms（避免 IOKit `kIOReturnExclusiveAccess`） |
| 屏幕光同步（Ambilight） | CoreGraphics `CGDisplayCreateImage` + `CGBitmapContext` 32×18 离屏缩放，共享 `ambilight.rs::sample_from_buffer` 的色度加权采样；需「屏幕录制」权限；无权限时通过 `platform_status()` 返回中文引导 |
| 音乐律动 | ScreenCaptureKit 仅音频流（48 kHz 立体声，排除本进程音频），float32 混单声道写入环形缓冲送入现有 FFT / AGC / 灯光引擎；需「屏幕录制」权限，macOS 13+；支持 `EDIFIER_DEBUG_AUDIO=1` 打印回调摘要 |
| 歌曲封面取色 | 内置 [mediaremote-adapter](https://github.com/ungive/mediaremote-adapter)（BSD-3-Clause，`src-tauri/resources/mediaremote-adapter/`）：借道 `/usr/bin/perl` 绕过 macOS 15.4+ 的 MediaRemote entitlement 限制，读取全系统 Now Playing 元数据与 base64 封面（`--no-artwork` 轮询元数据，切歌时再拉封面）；`image` 解码并缩到 32×32，按色相 18 桶 + 饱和度加权提取主色 / 点缀色（点缀色与主色色相至少相隔 2 桶，权重门槛为主色 15%），再做 LED 增强（饱和度 ×1.35 下限 0.45，亮度下限 0.55）。适配器不可用时回退直连 `MediaRemote`，无封面/取色失败自动回退屏幕取色或默认配色 |
| 场景联动 | `NSWorkspace.frontmostApplication` 获取前台应用名，按可执行名/关键词匹配（如 `Spotify`、`Music`），不读取窗口内容 |
| 菜单栏托盘 | 复用原项目的 Tray 与四个菜单项（打开主界面 / 输入源 USB / 输入源蓝牙 / 退出）；macOS 左键展开原生菜单（`on_tray_icon_event` 仅非 macOS 绑定）；图标为 `icons/tray-template.png`（44×44 黑色 + Alpha 模板图，由应用图标光环 + 中心圆点 + 淡外环提取重绘），通过 `TrayIconBuilder::icon_templated` 交给系统按浅/深色菜单栏自动着色；`RunEvent::Reopen` 在无可见窗口时 `show + unminimize + set_focus` 恢复被隐藏的主窗口（Dock 图标点击） |
| 开机自启 | `tauri-plugin-autostart` LaunchAgent，参数 `--autostart`；autostart 启动时保持静默不弹主窗 |
| 全局快捷键 | `CommandOrControl+Alt+Up/Down/I`（macOS 为 ⌘ + ⌥ + ↑ / ↓ / I；Windows 等价 Ctrl+Alt+…） |
| 电脑音效增强 / 动态等响度 | 仅 Windows（Equalizer APO）；macOS 用「音箱均衡器」写 6 段硬件 EQ 替代，前端禁用并提示 |
| USB 软重置 | 仅 Windows 调 `win32_native::restart_usb_device` 并等待 1600ms；macOS 降级为关闭并重新打开 HID 句柄 |

**macOS 专属配置**（`src-tauri/tauri.macos.conf.json`）：窗口 `titleBarStyle: "Overlay"` + `hiddenTitle: true`（前端 `TitleBar` 预留 78px 给红黄绿交通灯）；最低系统 `13.0`；打包目标 `app` + `dmg`；应用图标 `icons/icon.icns`；`bundle.resources` 打包 `mediaremote-adapter`。

**灯效取色优先级**（`lighting_engine.rs`）：颜色源优先级为 封面 > 屏幕 > 律动默认调色板。仅开「歌曲封面取色」时只用主色；同时开「音乐律动」且 600ms 内有音频（能量 > 0.02）时，点缀色按 `accent_mix = clamp(norm_high × 0.50 + norm_bass × 0.35, 0, 0.55)` 与主色混合，亮度随整体能量起伏；暂停时封面退出，回退屏幕取色或律动调色板。屏幕采样在封面优先时仍会在后台运行（遥测照常更新，但不驱动灯）。

### 权限与首次使用

1. **屏幕光同步 / 音乐律动**：首次开启触发系统授权弹窗；未授权时到 `系统设置 → 隐私与安全性 → 屏幕与系统录音` 勾选 Edifier Studio，按提示重启应用。两者共用「屏幕录制」权限。
2. **歌曲封面取色**：使用内置 `mediaremote-adapter`，无需额外授权，支持任意向系统上报 Now Playing 的播放器（MyGo Music、Apple Music、Spotify、浏览器等）；失败时状态栏提示并自动回退。
3. **应用联动**：仅读取前台应用可执行文件名，不读取窗口内容。

## 5. 协议要点与排查

- R20：`VID = 0x2D99`、`PID = 0xA121`、`Usage Page = 0xFF14`，64 字节固定报文；帧与校验见 README 协议表。
- **写命令必须回读校验，不能只信 ACK**：R20 MCU 对格式不符的写命令会回显但不执行。
  - 输入源 `0x62`：正确载荷带 table_id 前缀 `[0x04, source_id]`（`0x01`=蓝牙、`0x02`=USB）；写入后轮询 `0x61` 确认，先试 `[source_id]` 失败再回退 `[table_id, source_id]`，未确认返回中文错误，不再静默改 UI。
  - 蓝牙提示音 `0x87`：必须 3 字节 `[0x02, 0x01, enabled]`；2 字节 `[0x02, en]` 会被回显但不生效；写入后 `0x86` 回读校验。
- macOS 设备名乱码 / 固件 `unknown`：根因是 `CC EC` 主动推送帧或上一轮迟到响应导致后续回复整体错位一位；已在 `fallback_hid::exchange` 处理（清队列、跳过 push、按 cmd 匹配，最多等 80ms 兜底），新增用例在 `protocol/transport.rs` 测试中。
- 排查日志：`EDIFIER_DEBUG_HID=1` 打印每次 HID `tx/rx` 摘要；`EDIFIER_DEBUG_AUDIO=1` 打印音频回调摘要：

```bash
EDIFIER_DEBUG_HID=1 EDIFIER_DEBUG_AUDIO=1 "/Applications/Edifier Studio.app/Contents/MacOS/edifier-studio" 2>/tmp/edifier-hid.log
```

- 每次重建后重复弹录屏授权：见第 3 节（ad-hoc 签名 CDHash 变化，换固定证书重签解决）。
- 「重新检测设备」报 `kIOReturnExclusiveAccess (0xE00002C5)`：旧 HID 句柄未释放，`DeviceManager::connect` 已改为先释放旧 transport 再重开。

## 6. 验证状态与合并前检查

- macOS 功能的真实验证状态以 README「适配进度」表为准；**只有用户明确确认正常的功能才能标 ✅**。当前未测试项：定时关机、EQ 模式切换、6 段硬件 EQ、EQ 预设、场景联动、菜单栏菜单、开机自启动、全局快捷键、后台自动重连、防休眠保活、自定义设备档案目录热加载、USB 软重置（降级实现）。
- macOS 改动提交前至少运行：

```bash
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

- **Windows 回归清单**（共享代码改动后必查；分支合并 / 推送前至少跑通 CI Windows job，有条件做 Windows 实机验证）：
  1. 输入源切换（USB ↔ 蓝牙）——共享 `device.rs` 改为回读校验 + 载荷回退。
  2. 蓝牙连接提示音——共享 `device.rs` 改为 3 字节载荷 + 回读校验。
  3. 重新检测设备 / 重连——共享 `connect()` 改为先释放旧 HID 再重开。
  4. 全局快捷键——注册串统一为 `CommandOrControl+Alt+...`。
  5. `npm run build` 与 `cargo test` 全绿；Windows CI job 通过。
- CI / 构建注意：`Cargo.lock` 不跟踪（Windows CI 每次按 Cargo.toml 解析依赖）；workflow Windows job 步骤不要改动；macOS job 的 DMG 手动打包与 `dmg` 内置脚本失败问题见第 2 节。

## 7. macOS 后续路线

1. **系统级 DSP**：评估 AudioUnit 局部处理、HAL 插件或虚拟声卡（BlackHole）方案，替代 Equalizer APO 的桌面补偿 / PEQ / 动态等响度。
2. **真正的 USB 重置**：通过 IOKit `IOUSBDeviceInterface::USBDeviceReEnumerate` 实现免管理员权限的设备重启。
3. **分发**：Developer ID 签名 + 公证（notarization），并评估 App Sandbox 对 HID / 屏幕录制的影响。
4. **Intel 构建**：当前 CI 仅产出 Apple Silicon（`macos-14`）；如需 x86_64 可增加 `x86_64-apple-darwin` 目标或使用 `macos-13` runner。

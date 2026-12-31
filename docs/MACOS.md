# macOS 适配说明（macOS Support）

分支：`feat/macos-support`（起步版本，持续完善中）

Edifier Studio 的核心是 USB HID 协议直连音箱，这部分与操作系统无关；macOS 适配主要替换「系统级」能力（屏幕取色、媒体封面、前台应用、托盘、快捷键、打包）。

## 支持矩阵

| 功能 | macOS 状态 | 实现方式 |
| :--- | :---: | :--- |
| 音箱硬件控制（音量 / 输入源 / 6 段硬件 EQ / 灯效 / 声道互换 / 提示音 / 定时关机） | ✅ | `hidapi`（IOKit），协议帧与 Windows 完全一致 |
| 系统托盘（菜单栏）图标与菜单 | ✅ | Tauri Tray，左键展开原生菜单 |
| 开机自启（静默到菜单栏） | ✅ | `tauri-plugin-autostart` LaunchAgent，参数 `--autostart` |
| 全局快捷键 | ✅ | `CommandOrControl+Alt+Up/Down/I`（macOS 为 ⌘ + ⌥ + ↑ / ↓ / I） |
| 屏幕光同步（Ambilight） | ✅ | CoreGraphics `CGDisplayCreateImage` + 32×18 离屏缩放，需「屏幕录制」权限 |
| 歌曲封面取色 | ✅ | 内置 [mediaremote-adapter](https://github.com/ungive/mediaremote-adapter)（BSD-3-Clause）：借道系统 `/usr/bin/perl` 绕过 macOS 15.4+ 的 MediaRemote 权限限制，读取全系统正在播放信息与封面（base64），`image` 解码缩略图；旧系统回退直连 `MediaRemote` |
| 场景联动（按前台应用切换） | ✅ | `NSWorkspace.frontmostApplication`，按可执行文件名匹配（如 `Spotify`、`Music`） |
| 音乐律动（系统音频回环 + FFT） | ✅ | ScreenCaptureKit 仅音频流（48 kHz 立体声，排除本进程音频）混为单声道送入现有 FFT；需「屏幕录制」权限，macOS 13+ |
| 电脑音效增强（Equalizer APO / PEQ / 动态等响度） | ❌ 不适用 | Equalizer APO 是 Windows 音频引擎；macOS 暂用「音箱均衡器」写入硬件 EQ 替代 |
| USB 软重置 | ⚠️ 降级 | macOS 无 `pnputil` 等价物，按钮改为关闭并重新打开 HID 句柄 |

## 权限与首次使用

1. **屏幕光同步 / 音乐律动**：首次开启时触发系统授权弹窗；未授权时到 `系统设置 → 隐私与安全性 → 屏幕与系统录音` 勾选 Edifier Studio，按提示重启应用。音乐律动与屏幕光同步共用这一权限。
2. **歌曲封面取色**：使用内置的 `mediaremote-adapter`（`src-tauri/resources/mediaremote-adapter/`，含 Perl 脚本与通用架构 `MediaRemoteAdapter.framework`）读取系统「正在播放」信息与封面，无需额外授权，支持任意向系统上报 Now Playing 的播放器（MyGo Music、Apple Music、Spotify、浏览器等）；若适配器不可用会回退直连 MediaRemote，失败时状态栏给出提示并自动回退到屏幕取色 / 默认配色。
3. **应用联动**：仅读取前台应用的可执行文件名，不读取窗口内容。

## 构建

前置：macOS 13+（ScreenCaptureKit 音频回环要求）、Xcode Command Line Tools、Rust stable、Node.js 22。

```bash
npm install
npm run build                 # 前端类型检查 + 打包
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build --bundles app
```

产物位于 `src-tauri/target/release/bundle/macos/Edifier Studio.app`（约 5 MB，Apple Silicon）。

> 注：`npx tauri build --bundles app,dmg` 内置的 `bundle_dmg.sh` 依赖旧版 `hdiutil` 输出格式，在最新 macOS 上会因 grep 正则不匹配而失败。DMG 请用下面方式手动打包（CI 也采用同样做法）：
>
> ```bash
> VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
> STAGE=$(mktemp -d)
> cp -R "src-tauri/target/release/bundle/macos/Edifier Studio.app" "$STAGE/"
> ln -s /Applications "$STAGE/Applications"
> hdiutil create -volname "Edifier Studio" -srcfolder "$STAGE" -ov -format UDZO \
>   "src-tauri/target/release/bundle/dmg/EdifierStudio_${VERSION}_aarch64.dmg"
> rm -rf "$STAGE"
> ```

macOS 专属配置在 `src-tauri/tauri.macos.conf.json`（Tauri 会按平台自动合并）：
- 窗口使用 `titleBarStyle: "Overlay"` + `hiddenTitle: true`，保留原生红黄绿交通灯，前端 `TitleBar` 仅预留 78px 左侧空间并负责拖拽；
- 打包目标为 `app` + `dmg`，图标使用 `icons/icon.icns`（由 256px 源图生成，后续可替换为 1024px 设计稿）；
- 菜单栏图标使用 `icons/tray-template.png`（44×44 黑色 + Alpha 模板图，由应用图标 `128x128@2x.png` 的光环与中心圆点提取重绘：主光环 + 中心圆点 + 淡外环），通过 `icon_templated` 交给系统按浅/深色菜单栏与高亮状态自动着色；其他平台仍用应用图标。

本地构建默认会被 Tauri 以临时签名（ad-hoc）处理，每次重新编译后二进制的 CDHash 都会变化，macOS TCC 会把新构建当成一个全新的 App，导致「屏幕录制 / 系统音频」授权失效并每次重建后重复弹窗。本地部署时用固定的 Apple Development 证书重签即可让授权跨构建保留：

```bash
codesign --force --sign "Apple Development: Yu Zhou (X4687BJUB4)" \
  --identifier "com.edifierstudio.app" --timestamp=none \
  "src-tauri/target/release/bundle/macos/Edifier Studio.app"
```

改用稳定证书后的第一次启动仍需在「系统设置 → 隐私与安全性 → 屏幕与系统录音」里允许一次；之后只要证书与 Bundle ID 不变，重建不会再弹。CI 产物没有本地证书，对外分发仍需 Developer ID 签名与公证，否则首次打开需右键 →「打开」，或执行
`xattr -dr com.apple.quarantine "/Applications/Edifier Studio.app"`。

## 排查：设备信息错乱 / 名称乱码 / 固件 unknown

macOS 走 `hidapi`（IOKit）。R20 在空闲时可能推送 `CC EC` 主动上报帧，或上一轮超时留下迟到响应；若不做队列清理，下一次查询会把旧包当成响应，导致之后所有回复错位一位，表现为名称乱码、固件 `unknown`。

当前实现（`protocol/transport.rs` 的 `fallback_hid`）已处理：
- 每次发送前清空队列中的残留输入报告（`drain_pending_input`）；
- 响应读取循环跳过 `CC EC` 主动上报帧，并按请求命令字匹配响应（错位包会被丢弃，最多等待 80ms 兜底）；
- 与 Windows 一致的 MCU 发送节拍（`command_pacing_ms`）。

仍异常时可在终端带日志启动排查原始帧（音乐律动音频回调可加 `EDIFIER_DEBUG_AUDIO=1`）：

```bash
EDIFIER_DEBUG_HID=1 EDIFIER_DEBUG_AUDIO=1 "/Applications/Edifier Studio.app/Contents/MacOS/edifier-studio" 2>/tmp/edifier-hid.log
```

## 后续路线

1. **系统级 DSP**：评估 AudioUnit 局部处理、HAL 插件或虚拟声卡（BlackHole）方案，替代 Equalizer APO 的桌面补偿 / PEQ / 动态等响度。
2. **真正的 USB 重置**：通过 IOKit `IOUSBDeviceInterface::USBDeviceReEnumerate` 实现免管理员权限的设备重启。
3. **分发**：Developer ID 签名 + 公证（notarization），并评估 App Sandbox 对 HID / 屏幕录制的影响。
4. **Intel 构建**：当前 CI 仅产出 Apple Silicon（`macos-14`）；如需 x86_64 可增加 `x86_64-apple-darwin` 目标或使用 `macos-13` runner。

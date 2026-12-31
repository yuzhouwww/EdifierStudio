# 多漫步者设备适配开发指南 (Adding New Edifier Devices)

Edifier Studio 通过 **声明式 JSON Profile** 与 **抽象传输层 (`Transport`)** 实现多机型扩展。对于同样遵循漫步者 `AA EC` / `AA ED` 帧协议的 USB HID 设备，通常无需修改任何 Rust 或前端代码即可直接兼容。

## 1. 热加载目录

编译后的程序启动时会自动加载以下两处设备档案（同 `id` 外部优先覆盖内置）：
1. 内置档案：`src-tauri/profiles/*.json`
2. 用户热加载目录：`%APPDATA%\EdifierStudio\profiles\*.json`（macOS 为 `~/Library/Application Support/EdifierStudio/profiles/*.json`）

## 2. 如何探测新机型的 USB HID 参数

在 Windows PowerShell 中查找目标设备的 `VID`、`PID` 与 `UsagePage`：

```powershell
Get-PnpDevice | Where-Object { $_.InstanceId -match 'VID_2D99' } | Select-Object Status, Class, FriendlyName, InstanceId
```

常见漫步者参数规律：
- `VID`：统一为 `0x2D99` (`11673`)
- 控制接口：`MI_04` 下的 `Usage Page 0xFF14` (`65300`), `Usage 0x0001`
- HID 报文：64 字节固定长度，`tx_report_id = 46 (0x2E)`，`rx_report_id = 47 (0x2F)`
- 帧头：`tx_magic = [170, 236]` (`AA EC`) 或花再系列 `[170, 237]` (`AA ED`)；响应 `rx_magic = [187, 236]` (`BB EC`)

## 3. Profile JSON 字段说明

可复制 [`src-tauri/profiles/edifier_r20.json`](../src-tauri/profiles/edifier_r20.json) 作为模板：
- `transport`：配置 `usb_hid`（VID/PID/UsagePage/Report ID/Magic）或预留的 `ble_gatt`（Service/TX/RX UUID）。
- `capabilities`：声明该机型支持的能力模块（音量上限、输入源选项表、EQ 段数与是否支持自定义频点、灯效 `profile_id` 与实时推色模式 ID、左右声道互换、提示音等）。前端 UI 会自动根据这些开关动态增减面板控件。
- `acoustic_profile`：提供单元尺寸、低频下潜极限、桌面/贴墙参考频点与 Windows 音频端点名称匹配词，供 Equalizer APO 桌面声学补偿向导自动适配。

## 4. 贡献新机型

欢迎实测通过后将新的 JSON Profile 通过 Pull Request 提交到 `src-tauri/profiles/`，并在 PR 中注明实测固件版本与已验证指令列表！

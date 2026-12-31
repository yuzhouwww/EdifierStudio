import React from "react";
import {
  FolderOpen,
  HeartPulse,
  Keyboard,
  Minimize2,
  Power,
  RefreshCw,
  Sliders,
  Speaker,
} from "lucide-react";
import type {
  DeviceProfile,
  FeatureToggles,
  PlatformInfo,
  ServiceRuntimeStatus,
} from "../types/edifier";
import { SectionTitle, WinSettingsCard, WinToggle } from "./WinUI";

interface SettingsPanelProps {
  platform: PlatformInfo;
  toggles: FeatureToggles;
  runtime: ServiceRuntimeStatus;
  profiles: DeviceProfile[];
  customProfilesDir: string;
  onToggleFeature: (patch: Partial<FeatureToggles>) => void;
  onConnectProfile: (profileId: string) => void;
}

export const SettingsPanel: React.FC<SettingsPanelProps> = ({
  platform,
  toggles,
  runtime,
  profiles,
  customProfilesDir,
  onToggleFeature,
  onConnectProfile,
}) => {
  const isMac = platform.os === "macos";
  return (
    <div className="space-y-4">
      <div className="pb-1">
        <h2 className="text-[24px] font-semibold text-white tracking-tight">设置</h2>
        <p className="text-[12px] text-white/55 mt-0.5">
          管理启动方式、连接策略和支持的音箱型号。
        </p>
      </div>

      {/* General */}
      <SectionTitle>常规</SectionTitle>
      <div className="space-y-1.5">
        <WinSettingsCard
          icon={<Power className="w-4 h-4" />}
          title="开机自动启动"
          description={
            isMac
              ? "登录 macOS 时静默启动到菜单栏，不弹出主窗口"
              : "登录 Windows 时静默启动到系统托盘，不弹出主窗口"
          }
          action={
            <WinToggle
              checked={toggles.autostart}
              onChange={(v) => onToggleFeature({ autostart: v })}
              ariaLabel="开机自动启动"
            />
          }
        />

        <WinSettingsCard
          icon={<Minimize2 className="w-4 h-4" />}
          title="关闭窗口时最小化到系统托盘"
          description={
            isMac
              ? "开启后点击关闭按钮会隐藏窗口并保留在菜单栏运行；关闭此项则直接退出程序"
              : "开启后点击关闭按钮会保留在托盘运行；关闭此项则直接退出程序"
          }
          action={
            <WinToggle
              checked={toggles.minimize_to_tray}
              onChange={(v) => onToggleFeature({ minimize_to_tray: v })}
              ariaLabel="关闭窗口时最小化到系统托盘"
            />
          }
        />

        <WinSettingsCard
          icon={<Keyboard className="w-4 h-4" />}
          title="全局快捷键"
          description={
            isMac
              ? "在任意应用使用 ⌘ + ⌥ + ↑ / ↓ / I 调节音量与输入源"
              : "在任意窗口使用 Ctrl + Alt + ↑ / ↓ / I 调节音量与输入源"
          }
          action={
            <WinToggle
              checked={toggles.global_shortcuts}
              onChange={(v) => onToggleFeature({ global_shortcuts: v })}
              ariaLabel="全局快捷键"
            />
          }
        />
      </div>

      {/* Audio & Connection */}
      <SectionTitle>声音与连接</SectionTitle>
      <div className="space-y-1.5">
        <WinSettingsCard
          icon={<Sliders className="w-4 h-4" />}
          title="开启电脑音效时自动归零音箱均衡器"
          description="启用「电脑音效增强」时自动将音箱内部均衡器设为平直，避免音效叠加"
          action={
            <WinToggle
              checked={toggles.auto_flat_eq_on_dsp}
              onChange={(v) => onToggleFeature({ auto_flat_eq_on_dsp: v })}
              ariaLabel="开启电脑音效时自动归零音箱均衡器"
            />
          }
        />

        <WinSettingsCard
          icon={<RefreshCw className="w-4 h-4" />}
          title="后台自动重连"
          badge={runtime.connection_guard_running && toggles.auto_reconnect ? "运行中" : undefined}
          description="关闭时仅在更改设置时自动重连；开启后拔插 USB 线可自动刷新连接状态"
          action={
            <WinToggle
              checked={toggles.auto_reconnect}
              onChange={(v) => onToggleFeature({ auto_reconnect: v })}
              ariaLabel="后台自动重连"
            />
          }
        />

        <WinSettingsCard
          icon={<HeartPulse className="w-4 h-4" />}
          title="防休眠保活"
          badge={runtime.connection_guard_running && toggles.keep_alive_heartbeat ? "运行中" : undefined}
          description="音箱空闲时每 20 秒发送一次轻量查询，减少息屏后无法连接的情况"
          action={
            <WinToggle
              checked={toggles.keep_alive_heartbeat}
              onChange={(v) => onToggleFeature({ keep_alive_heartbeat: v })}
              ariaLabel="防休眠保活"
            />
          }
        />
      </div>

      {/* Supported Devices */}
      <SectionTitle>设备配置</SectionTitle>
      <div className="space-y-1.5">
        {profiles.map((p) => (
          <div
            key={p.id}
            className="win-card px-4 py-3.5 flex flex-wrap items-center justify-between gap-4"
          >
            <div className="flex items-center gap-3.5 min-w-0">
              <Speaker className="w-4 h-4 text-white/80 shrink-0" />
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="text-[14px] text-white">{p.name}</span>
                  <span className="text-[11px] px-1.5 py-0.5 rounded bg-white/[0.08] text-white/70">
                    {p.verified ? "已适配" : "预留模板"}
                  </span>
                </div>
                <div className="text-[12px] text-white/55 mt-0.5">
                  {p.transport.kind === "usb_hid"
                    ? `USB 连接 (0x${(p.transport.vid ?? 0).toString(16).toUpperCase()} / 0x${(
                        p.transport.pid ?? 0
                      )
                        .toString(16)
                        .toUpperCase()})`
                    : "蓝牙接口（预留）"}
                  {" · "}
                  {[
                    p.capabilities.eq.supported ? `${p.capabilities.eq.band_count} 段均衡器` : null,
                    p.capabilities.lighting.supported ? "氛围灯" : null,
                    p.capabilities.channel_swap.supported ? "声道切换" : null,
                    p.capabilities.pixel_screen ? "像素屏" : null,
                  ]
                    .filter(Boolean)
                    .join("、")}
                </div>
              </div>
            </div>
            <button
              onClick={() => onConnectProfile(p.id)}
              className="win-button px-3 py-1.5 shrink-0"
            >
              连接
            </button>
          </div>
        ))}

        <div className="win-card px-4 py-3 flex flex-wrap items-center justify-between gap-2 text-[12px] text-white/55">
          <span className="flex items-center gap-2">
            <FolderOpen className="w-3.5 h-3.5 text-white/65 shrink-0" />
            自定义型号配置目录
          </span>
          <span className="font-mono text-white/70 select-text">
            {customProfilesDir ||
              (isMac
                ? "~/Library/Application Support/EdifierStudio/profiles"
                : "%APPDATA%\\EdifierStudio\\profiles")}
          </span>
        </div>
      </div>
    </div>
  );
};

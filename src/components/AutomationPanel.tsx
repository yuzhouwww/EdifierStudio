import React, { useState } from "react";
import { Keyboard, Plus, Trash2, Zap } from "lucide-react";
import type {
  AutoProfileEvent,
  AutoProfileRule,
  FeatureToggles,
  PlatformInfo,
  SavedEqPreset,
  ServiceRuntimeStatus,
} from "../types/edifier";
import { SectionTitle, WinToggle } from "./WinUI";

interface AutomationPanelProps {
  platform: PlatformInfo;
  toggles: FeatureToggles;
  runtime: ServiceRuntimeStatus;
  rules: AutoProfileRule[];
  presets: SavedEqPreset[];
  lastEvent: AutoProfileEvent | null;
  onToggleFeature: (patch: Partial<FeatureToggles>) => void;
  onSaveRules: (rules: AutoProfileRule[]) => void;
}

export const AutomationPanel: React.FC<AutomationPanelProps> = ({
  platform,
  toggles,
  runtime,
  rules,
  presets,
  lastEvent,
  onToggleFeature,
  onSaveRules,
}) => {
  const isMac = platform.os === "macos";
  const [label, setLabel] = useState("");
  const [proc, setProc] = useState("");
  const [presetId, setPresetId] = useState(presets[0]?.id ?? "");

  const handleAdd = () => {
    if (!proc.trim()) return;
    const next: AutoProfileRule = {
      id: `rule_${Date.now()}`,
      label: label.trim() || proc.trim(),
      process_name: proc.trim(),
      enabled: true,
      eq_preset_id: presetId || null,
      eq_mode_id: null,
      light_mode: 4,
      light_rgb: [96, 205, 255],
    };
    onSaveRules([...rules, next]);
    setLabel("");
    setProc("");
  };

  return (
    <div className="space-y-4">
      <div className="pb-1">
        <h2 className="text-[24px] font-semibold text-white tracking-tight">场景联动</h2>
        <p className="text-[12px] text-white/55 mt-0.5">
          切换前台应用时自动匹配音箱预设，或通过快捷键盲操音箱。
        </p>
      </div>

      {/* Auto-Profile Switcher */}
      <SectionTitle>按应用自动切换（需保持软件运行）</SectionTitle>
      <div className="win-card overflow-hidden">
        <div className="px-4 py-3.5 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3.5">
            <Zap className="w-4 h-4 text-white/80 shrink-0" />
            <div>
              <div className="text-[14px] text-white">启用应用联动</div>
              <div className="text-[12px] text-white/55">
                仅在开启时检测当前活动窗口，关闭后不读取任何进程信息
              </div>
            </div>
          </div>
          <WinToggle
            checked={toggles.auto_profile}
            onChange={(v) => onToggleFeature({ auto_profile: v })}
            ariaLabel="启用应用联动"
          />
        </div>

        <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3">
          {runtime.auto_profile_running && (
            <div className="rounded-[6px] bg-[#1c1c1c] border border-white/[0.06] px-3 py-2 flex items-center justify-between text-[12px]">
              <span className="text-white/65">
                当前窗口进程：<span className="font-mono text-white/90">{lastEvent?.process_name ?? "检测中..."}</span>
              </span>
              {lastEvent?.matched_rule_label && (
                <span className="px-2 py-0.5 rounded bg-[#60cdff]/15 text-[#60cdff] text-[11px]">
                  已应用：{lastEvent.matched_rule_label}
                </span>
              )}
            </div>
          )}

          {/* Add New Rule */}
          <div className="grid grid-cols-1 sm:grid-cols-12 gap-2">
            <input
              type="text"
              placeholder="规则名称（如：游戏模式）"
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              className="win-input sm:col-span-3 px-2.5 py-1.5"
            />
            <input
              type="text"
              placeholder={isMac ? "应用名（如 Spotify、Music）" : "进程名（如 cs2.exe）"}
              value={proc}
              onChange={(e) => setProc(e.target.value)}
              className="win-input sm:col-span-4 px-2.5 py-1.5 font-mono"
            />
            <select
              value={presetId}
              onChange={(e) => setPresetId(e.target.value)}
              className="win-input sm:col-span-3 px-2.5 py-1.5"
            >
              <option value="">不更改均衡器</option>
              {presets.map((p) => (
                <option key={p.id} value={p.id}>
                  预设：{p.name}
                </option>
              ))}
            </select>
            <button
              onClick={handleAdd}
              className="win-button-accent sm:col-span-2 px-3 py-1.5 flex items-center justify-center gap-1"
            >
              <Plus className="w-3.5 h-3.5" />
              添加
            </button>
          </div>

          {/* Rule List */}
          <div className="space-y-1.5">
            {rules.length === 0 ? (
              <div className="text-[12px] text-white/45 py-2">暂无规则，可在上方添加。</div>
            ) : (
              rules.map((r) => (
                <div
                  key={r.id}
                  className="flex items-center justify-between gap-3 px-3 py-2.5 rounded-[6px] bg-white/[0.03] border border-white/[0.06]"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <input
                      type="checkbox"
                      checked={r.enabled}
                      onChange={(e) =>
                        onSaveRules(
                          rules.map((x) => (x.id === r.id ? { ...x, enabled: e.target.checked } : x))
                        )
                      }
                      className="accent-[#60cdff]"
                    />
                    <div className="min-w-0">
                      <div className="text-[13px] text-white truncate">{r.label}</div>
                      <div className="text-[12px] text-white/50 truncate">
                        <span className="font-mono">{r.process_name}</span>
                        {" · "}
                        {presets.find((p) => p.id === r.eq_preset_id)?.name ?? "保持当前均衡器"}
                      </div>
                    </div>
                  </div>
                  <button
                    onClick={() => onSaveRules(rules.filter((x) => x.id !== r.id))}
                    className="p-1.5 rounded-[4px] text-white/50 hover:text-white hover:bg-white/[0.08] transition"
                    title="删除"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              ))
            )}
          </div>
        </div>
      </div>

      {/* Global Shortcuts */}
      <SectionTitle>全局快捷键（需保持软件运行）</SectionTitle>
      <div className="win-card overflow-hidden">
        <div className="px-4 py-3.5 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3.5">
            <Keyboard className="w-4 h-4 text-white/80 shrink-0" />
            <div>
              <div className="text-[14px] text-white">启用全局快捷键</div>
              <div className="text-[12px] text-white/55">
                在全屏游戏或任意窗口中直接调节音箱音量与输入源
              </div>
            </div>
          </div>
          <WinToggle
            checked={toggles.global_shortcuts}
            onChange={(v) => onToggleFeature({ global_shortcuts: v })}
            ariaLabel="启用全局快捷键"
          />
        </div>

        <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 grid grid-cols-1 sm:grid-cols-3 gap-2.5">
          {[
            { key: "Ctrl + Alt + ↑", desc: "音箱音量加" },
            { key: "Ctrl + Alt + ↓", desc: "音箱音量减" },
            { key: "Ctrl + Alt + I", desc: "切换输入源" },
          ].map((k) => (
            <div
              key={k.key}
              className="px-3 py-2.5 rounded-[6px] bg-white/[0.03] border border-white/[0.06] flex items-center justify-between gap-2"
            >
              <span className="text-[12px] text-white/75">{k.desc}</span>
              <kbd className="px-2 py-0.5 rounded-[4px] bg-[#1c1c1c] border border-white/15 font-mono text-[11px] text-white/90">
                {k.key}
              </kbd>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
};

import React, { useState } from "react";
import {
  Activity,
  Code2,
  Download,
  Headphones,
  Link2,
  Moon,
  Plus,
  RefreshCw,
  Sliders,
  Speaker,
  Trash2,
  Volume2,
  Waves,
} from "lucide-react";
import type {
  ApoStatus,
  DspConfig,
  FeatureToggles,
  LoudnessConfig,
  LoudnessTelemetry,
  PeqFilter,
  PlatformInfo,
  ServiceRuntimeStatus,
} from "../types/edifier";
import { SectionTitle, WinInfoBar, WinSettingsCard, WinToggle } from "./WinUI";

interface DspPanelProps {
  platform: PlatformInfo;
  toggles: FeatureToggles;
  runtime: ServiceRuntimeStatus;
  apoStatus: ApoStatus | null;
  dsp: DspConfig;
  loudness: LoudnessConfig;
  loudnessTelemetry: LoudnessTelemetry | null;
  renderedPreview: string;
  hardwareEqIsFlat: boolean;
  onToggleFeature: (patch: Partial<FeatureToggles>) => void;
  onRefreshApo: () => void;
  onHookApo: () => void;
  onDownloadApo: () => void;
  onUpdateDsp: (next: DspConfig) => void;
  onUpdateLoudness: (next: LoudnessConfig) => void;
  onFlattenHardwareEq: () => void;
}

export const DspPanel: React.FC<DspPanelProps> = ({
  platform,
  toggles,
  runtime,
  apoStatus,
  dsp,
  loudness,
  loudnessTelemetry,
  renderedPreview,
  hardwareEqIsFlat,
  onToggleFeature,
  onRefreshApo,
  onHookApo,
  onDownloadApo,
  onUpdateDsp,
  onUpdateLoudness,
  onFlattenHardwareEq,
}) => {
  const [showPreview, setShowPreview] = useState(false);

  const addPeqBand = () => {
    const next: PeqFilter = {
      id: `peq_${Date.now()}`,
      enabled: true,
      filter_type: "PK",
      freq_hz: 1000,
      gain_db: 0,
      q: 1.41,
    };
    onUpdateDsp({ ...dsp, peq_bands: [...dsp.peq_bands, next] });
  };

  const updatePeqBand = (id: string, patch: Partial<PeqFilter>) => {
    onUpdateDsp({
      ...dsp,
      peq_bands: dsp.peq_bands.map((b) => (b.id === id ? { ...b, ...patch } : b)),
    });
  };

  const removePeqBand = (id: string) => {
    onUpdateDsp({
      ...dsp,
      peq_bands: dsp.peq_bands.filter((b) => b.id !== id),
    });
  };

  const apoReady = Boolean(apoStatus?.installed && apoStatus.hooked && apoStatus.writable);

  // Equalizer APO is a Windows-only system audio engine (APO). On macOS the hardware EQ
  // (written directly into the speaker chip) remains fully available.
  if (!platform.supports_pc_dsp) {
    return (
      <div className="space-y-4">
        <div className="pb-1">
          <h2 className="text-[24px] font-semibold text-white tracking-tight">电脑音效增强</h2>
          <p className="text-[12px] text-white/55 mt-0.5">
            系统级声学补偿与参数均衡器目前仅支持 Windows。
          </p>
        </div>
        <WinInfoBar
          severity="info"
          title="当前平台暂不支持"
          message={
            platform.os === "macos"
              ? "macOS 版本暂未接入系统级音效引擎（Equalizer APO 仅支持 Windows）。你可以直接使用「音箱均衡器」把 6 段硬件 EQ 与预设音效写入音箱芯片，关闭软件后依然生效。"
              : "系统级音效引擎目前仅支持 Windows，请使用「音箱均衡器」调整硬件均衡器。"
          }
        />
      </div>
    );
  }

  return (
    <div className="space-y-4">
      {/* Page Title & Master Toggle */}
      <div className="flex flex-wrap items-center justify-between gap-4 pb-1">
        <div>
          <h2 className="text-[24px] font-semibold text-white tracking-tight">电脑音效增强</h2>
          <p className="text-[12px] text-white/55 mt-0.5">
            由 Equalizer APO 在系统底层处理声音，关闭软件后静态音效依然生效。
          </p>
        </div>
        <WinToggle
          checked={toggles.pc_dsp_enabled}
          onChange={(v) => onToggleFeature({ pc_dsp_enabled: v })}
          ariaLabel="启用电脑音效增强"
        />
      </div>

      {/* Equalizer APO Status InfoBar */}
      {apoReady ? (
        <WinInfoBar
          severity="success"
          title="Equalizer APO 已就绪"
          message={`当前生效 ${apoStatus?.active_filter_count ?? 0} 个滤波器${
            apoStatus?.config_dir ? ` · ${apoStatus.config_dir}` : ""
          }`}
          action={
            <button
              onClick={onRefreshApo}
              className="win-button px-2.5 py-1 text-[12px] flex items-center gap-1.5"
              title="刷新状态"
            >
              <RefreshCw className="w-3 h-3" />
              刷新
            </button>
          }
        />
      ) : apoStatus?.installed ? (
        <WinInfoBar
          severity="warning"
          title="已检测到 Equalizer APO"
          message={`${apoStatus.message}${apoStatus.config_dir ? `（${apoStatus.config_dir}）` : ""}`}
          action={
            <>
              <button
                onClick={onHookApo}
                className="win-button-accent px-3 py-1 text-[12px] flex items-center gap-1.5"
              >
                <Link2 className="w-3.5 h-3.5" />
                一键关联配置
              </button>
              <button
                onClick={onRefreshApo}
                className="win-button p-1.5"
                title="刷新状态"
              >
                <RefreshCw className="w-3.5 h-3.5" />
              </button>
            </>
          }
        />
      ) : (
        <WinInfoBar
          severity="info"
          title="需要安装 Equalizer APO"
          message={
            apoStatus?.message ?? "未检测到 Equalizer APO，安装后即可使用系统级声学补偿与参数均衡器。"
          }
          action={
            <>
              <button
                onClick={onDownloadApo}
                className="win-button-accent px-3 py-1 text-[12px] flex items-center gap-1.5"
              >
                <Download className="w-3.5 h-3.5" />
                下载 Equalizer APO
              </button>
              <button
                onClick={onRefreshApo}
                className="win-button p-1.5"
                title="重新检测"
              >
                <RefreshCw className="w-3.5 h-3.5" />
              </button>
            </>
          }
        />
      )}

      {/* Anti-Double-EQ Warning */}
      {toggles.pc_dsp_enabled && !hardwareEqIsFlat && (
        <WinInfoBar
          severity="warning"
          title="与音箱均衡器叠加中"
          message="音箱内部均衡器当前非平直，建议将其归零，避免与电脑音效重复叠加。"
          action={
            <button onClick={onFlattenHardwareEq} className="win-button px-3 py-1 text-[12px]">
              将音箱归零平直
            </button>
          }
        />
      )}

      {/* Auto-flatten Convenience Switch */}
      <WinSettingsCard
        icon={<Sliders className="w-4 h-4" />}
        title="开启时自动归零音箱均衡器"
        description="开启电脑音效增强时，自动将音箱均衡器恢复平直，防止两套调音互相叠加"
        action={
          <WinToggle
            checked={toggles.auto_flat_eq_on_dsp}
            onChange={(v) => onToggleFeature({ auto_flat_eq_on_dsp: v })}
            ariaLabel="开启时自动归零音箱均衡器"
          />
        }
      />

      {/* 1. Desktop & Wall Acoustic Placement Correction */}
      <SectionTitle>摆放声学补偿</SectionTitle>
      <div className="win-card overflow-hidden">
        <div className="px-4 py-3.5 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3.5">
            <Speaker className="w-4 h-4 text-white/80 shrink-0" />
            <div>
              <div className="text-[14px] text-white">桌面与贴墙补偿</div>
              <div className="text-[12px] text-white/55">
                根据实际摆放位置，减弱桌面反射与贴墙带来的低频发闷
              </div>
            </div>
          </div>
          <WinToggle
            checked={dsp.desktop_correction.enabled}
            onChange={(v) =>
              onUpdateDsp({
                ...dsp,
                desktop_correction: { ...dsp.desktop_correction, enabled: v },
              })
            }
            ariaLabel="桌面与贴墙补偿"
          />
        </div>

        {dsp.desktop_correction.enabled && (
          <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-4">
            <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
              <div>
                <div className="text-[12px] text-white/65 mb-2">距后墙距离</div>
                <div className="grid grid-cols-3 gap-1 rounded-[4px] bg-black/25 p-0.5 border border-white/[0.08]">
                  {[
                    { id: "close", label: "紧贴" },
                    { id: "medium", label: "适中" },
                    { id: "far", label: "远离" },
                  ].map((o) => {
                    const active = dsp.desktop_correction.wall_distance === o.id;
                    return (
                      <button
                        key={o.id}
                        onClick={() =>
                          onUpdateDsp({
                            ...dsp,
                            desktop_correction: {
                              ...dsp.desktop_correction,
                              wall_distance: o.id as DspConfig["desktop_correction"]["wall_distance"],
                            },
                          })
                        }
                        className={`py-1.5 rounded-[3px] text-[12px] transition ${
                          active
                            ? "bg-[#60cdff] text-black font-semibold"
                            : "text-white/75 hover:text-white"
                        }`}
                      >
                        {o.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div>
                <div className="text-[12px] text-white/65 mb-2">摆放方式</div>
                <div className="grid grid-cols-3 gap-1 rounded-[4px] bg-black/25 p-0.5 border border-white/[0.08]">
                  {[
                    { id: "flat_desk", label: "直放桌面" },
                    { id: "angled_stand", label: "增高垫" },
                    { id: "isolated_tall", label: "高支架" },
                  ].map((o) => {
                    const active = dsp.desktop_correction.desk_placement === o.id;
                    return (
                      <button
                        key={o.id}
                        onClick={() =>
                          onUpdateDsp({
                            ...dsp,
                            desktop_correction: {
                              ...dsp.desktop_correction,
                              desk_placement: o.id as DspConfig["desktop_correction"]["desk_placement"],
                            },
                          })
                        }
                        className={`py-1.5 rounded-[3px] text-[12px] transition ${
                          active
                            ? "bg-[#60cdff] text-black font-semibold"
                            : "text-white/75 hover:text-white"
                        }`}
                      >
                        {o.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div>
                <div className="text-[12px] text-white/65 mb-2">桌面材质</div>
                <div className="grid grid-cols-3 gap-1 rounded-[4px] bg-black/25 p-0.5 border border-white/[0.08]">
                  {[
                    { id: "wood", label: "木质" },
                    { id: "glass_metal", label: "玻璃/金属" },
                    { id: "desk_mat", label: "大桌垫" },
                  ].map((o) => {
                    const active = dsp.desktop_correction.desk_material === o.id;
                    return (
                      <button
                        key={o.id}
                        onClick={() =>
                          onUpdateDsp({
                            ...dsp,
                            desktop_correction: {
                              ...dsp.desktop_correction,
                              desk_material: o.id as DspConfig["desktop_correction"]["desk_material"],
                            },
                          })
                        }
                        className={`py-1.5 rounded-[3px] text-[12px] transition ${
                          active
                            ? "bg-[#60cdff] text-black font-semibold"
                            : "text-white/75 hover:text-white"
                        }`}
                      >
                        {o.label}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>

            <div className="pt-3 border-t border-white/[0.06] flex flex-wrap items-center justify-between gap-4">
              <div>
                <div className="text-[13px] text-white">低频保护滤波</div>
                <div className="text-[12px] text-white/50">
                  滤除小单元无法还原的超低频，大音量时声音更干净
                </div>
              </div>
              <div className="flex items-center gap-4">
                {dsp.desktop_correction.highpass_protection && (
                  <div className="flex items-center gap-2.5 w-44">
                    <input
                      type="range"
                      min={50}
                      max={100}
                      step={1}
                      value={dsp.desktop_correction.highpass_hz}
                      onChange={(e) =>
                        onUpdateDsp({
                          ...dsp,
                          desktop_correction: {
                            ...dsp.desktop_correction,
                            highpass_hz: Number(e.target.value),
                          },
                        })
                      }
                      className="win-slider w-full"
                    />
                    <span className="text-[12px] tabular-nums text-white/70 w-12 text-right">
                      {dsp.desktop_correction.highpass_hz} Hz
                    </span>
                  </div>
                )}
                <WinToggle
                  checked={dsp.desktop_correction.highpass_protection}
                  onChange={(v) =>
                    onUpdateDsp({
                      ...dsp,
                      desktop_correction: { ...dsp.desktop_correction, highpass_protection: v },
                    })
                  }
                  ariaLabel="低频保护滤波"
                />
              </div>
            </div>
          </div>
        )}
      </div>

      {/* 2. Sound Enhancements */}
      <SectionTitle>声音增强</SectionTitle>
      <div className="space-y-1.5">
        {/* Virtual Bass */}
        <div className="win-card overflow-hidden">
          <div className="px-4 py-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-3.5">
              <Waves className="w-4 h-4 text-white/80 shrink-0" />
              <div>
                <div className="text-[14px] text-white">低音增强</div>
                <div className="text-[12px] text-white/55">
                  增强低频厚度和氛围感，同时避免单元过载破音
                </div>
              </div>
            </div>
            <WinToggle
              checked={dsp.virtual_bass}
              onChange={(v) => onUpdateDsp({ ...dsp, virtual_bass: v })}
              ariaLabel="低音增强"
            />
          </div>
          {dsp.virtual_bass && (
            <div className="px-4 pb-3.5 pt-2.5 border-t border-white/[0.06] bg-black/15 flex items-center gap-4">
              <span className="text-[12px] text-white/65 shrink-0">增强幅度</span>
              <input
                type="range"
                min={0.1}
                max={1.0}
                step={0.05}
                value={dsp.virtual_bass_amount}
                onChange={(e) =>
                  onUpdateDsp({ ...dsp, virtual_bass_amount: Number(e.target.value) })
                }
                className="win-slider flex-1"
              />
              <span className="text-[12px] tabular-nums text-white/75 w-10 text-right">
                {Math.round(dsp.virtual_bass_amount * 100)}%
              </span>
            </div>
          )}
        </div>

        {/* Stereo Widener */}
        <div className="win-card overflow-hidden">
          <div className="px-4 py-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-3.5">
              <Headphones className="w-4 h-4 text-white/80 shrink-0" />
              <div>
                <div className="text-[14px] text-white">声场拓宽</div>
                <div className="text-[12px] text-white/55">
                  适当拉开左右声道宽度，改善近距离摆放时的拥挤感
                </div>
              </div>
            </div>
            <WinToggle
              checked={dsp.stereo_widener}
              onChange={(v) => onUpdateDsp({ ...dsp, stereo_widener: v })}
              ariaLabel="声场拓宽"
            />
          </div>
          {dsp.stereo_widener && (
            <div className="px-4 pb-3.5 pt-2.5 border-t border-white/[0.06] bg-black/15 flex items-center gap-4">
              <span className="text-[12px] text-white/65 shrink-0">声场宽度</span>
              <input
                type="range"
                min={0.1}
                max={1.0}
                step={0.05}
                value={dsp.stereo_width}
                onChange={(e) => onUpdateDsp({ ...dsp, stereo_width: Number(e.target.value) })}
                className="win-slider flex-1"
              />
              <span className="text-[12px] tabular-nums text-white/75 w-10 text-right">
                {Math.round(dsp.stereo_width * 100)}%
              </span>
            </div>
          )}
        </div>

        {/* Vocal Clarity */}
        <WinSettingsCard
          icon={<Volume2 className="w-4 h-4" />}
          title="人声增强"
          description="提升人声和对白清晰度，适合会议、网课和播客"
          action={
            <WinToggle
              checked={dsp.vocal_clarity}
              onChange={(v) => onUpdateDsp({ ...dsp, vocal_clarity: v })}
              ariaLabel="人声增强"
            />
          }
        />

        {/* Late-Night Mode */}
        <WinSettingsCard
          icon={<Moon className="w-4 h-4" />}
          title="夜间模式"
          description="减弱低频震动和刺耳高音，晚上看片不易打扰他人"
          action={
            <WinToggle
              checked={dsp.late_night_mode}
              onChange={(v) => onUpdateDsp({ ...dsp, late_night_mode: v })}
              ariaLabel="夜间模式"
            />
          }
        />
      </div>

      {/* 3. Dynamic Loudness */}
      <SectionTitle>音量自适应（需保持软件运行）</SectionTitle>
      <div className="win-card overflow-hidden">
        <div className="px-4 py-3.5 flex items-center justify-between gap-4">
          <div className="flex items-center gap-3.5">
            <Activity className="w-4 h-4 text-white/80 shrink-0" />
            <div>
              <div className="text-[14px] text-white">小音量等响度补偿</div>
              <div className="text-[12px] text-white/55">
                调低系统音量时自动补足低音与高音细节，音量调大后恢复平直
              </div>
            </div>
          </div>
          <WinToggle
            checked={toggles.dynamic_loudness}
            onChange={(v) =>
              onToggleFeature({
                dynamic_loudness: v,
                pc_dsp_enabled: v ? true : toggles.pc_dsp_enabled,
              })
            }
            ariaLabel="小音量等响度补偿"
          />
        </div>

        {toggles.dynamic_loudness && (
          <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3.5">
            <div className="grid grid-cols-3 gap-2 rounded-[6px] bg-[#1c1c1c] border border-white/[0.06] p-3 text-center">
              <div>
                <div className="text-[11px] text-white/50">系统音量</div>
                <div className="text-[14px] font-semibold tabular-nums text-white mt-0.5">
                  {runtime.dynamic_loudness_running && loudnessTelemetry
                    ? `${loudnessTelemetry.volume_percent}%`
                    : "--"}
                </div>
              </div>
              <div>
                <div className="text-[11px] text-white/50">低频补偿</div>
                <div className="text-[14px] font-semibold tabular-nums text-[#60cdff] mt-0.5">
                  {runtime.dynamic_loudness_running && loudnessTelemetry
                    ? `+${loudnessTelemetry.bass_boost_db.toFixed(1)} dB`
                    : "0.0 dB"}
                </div>
              </div>
              <div>
                <div className="text-[11px] text-white/50">高频补偿</div>
                <div className="text-[14px] font-semibold tabular-nums text-[#60cdff] mt-0.5">
                  {runtime.dynamic_loudness_running && loudnessTelemetry
                    ? `+${loudnessTelemetry.treble_boost_db.toFixed(1)} dB`
                    : "0.0 dB"}
                </div>
              </div>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              <div>
                <div className="flex justify-between text-[12px] text-white/70 mb-1">
                  <span>补偿强度</span>
                  <span className="tabular-nums">{Math.round(loudness.strength * 100)}%</span>
                </div>
                <input
                  type="range"
                  min={0.1}
                  max={1.0}
                  step={0.05}
                  value={loudness.strength}
                  onChange={(e) =>
                    onUpdateLoudness({ ...loudness, strength: Number(e.target.value) })
                  }
                  className="win-slider w-full"
                />
              </div>
              <div>
                <div className="flex justify-between text-[12px] text-white/70 mb-1">
                  <span>基准音量（高于此值不补偿）</span>
                  <span className="tabular-nums">{Math.round(loudness.reference_volume * 100)}%</span>
                </div>
                <input
                  type="range"
                  min={0.35}
                  max={1.0}
                  step={0.05}
                  value={loudness.reference_volume}
                  onChange={(e) =>
                    onUpdateLoudness({ ...loudness, reference_volume: Number(e.target.value) })
                  }
                  className="win-slider w-full"
                />
              </div>
            </div>
          </div>
        )}
      </div>

      {/* 4. Parametric EQ */}
      <SectionTitle>高级</SectionTitle>
      <div className="win-card overflow-hidden">
        <div className="px-4 py-3.5 flex items-center justify-between gap-4">
          <div>
            <div className="text-[14px] text-white">自定义参数均衡器 (PEQ)</div>
            <div className="text-[12px] text-white/55">
              自由增减多段滤波器，精细调节各频段频响
            </div>
          </div>
          <WinToggle
            checked={dsp.peq_enabled}
            onChange={(v) => onUpdateDsp({ ...dsp, peq_enabled: v })}
            ariaLabel="自定义参数均衡器"
          />
        </div>

        <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label className="inline-flex items-center gap-2 text-[12px] text-white/75 cursor-pointer">
              <input
                type="checkbox"
                checked={dsp.auto_preamp}
                onChange={(e) => onUpdateDsp({ ...dsp, auto_preamp: e.target.checked })}
                className="accent-[#60cdff]"
              />
              自动防止削波破音
            </label>
            <div className="flex items-center gap-2">
              {dsp.peq_enabled && (
                <button
                  onClick={addPeqBand}
                  className="win-button px-2.5 py-1 text-[12px] flex items-center gap-1"
                >
                  <Plus className="w-3.5 h-3.5" />
                  添加频段
                </button>
              )}
              <button
                onClick={() => setShowPreview(!showPreview)}
                className="win-button px-2.5 py-1 text-[12px] flex items-center gap-1"
              >
                <Code2 className="w-3.5 h-3.5" />
                {showPreview ? "隐藏配置" : "查看生成配置"}
              </button>
            </div>
          </div>

          {dsp.peq_enabled && (
            <div className="space-y-1.5">
              {dsp.peq_bands.map((b) => (
                <div
                  key={b.id}
                  className="grid grid-cols-12 gap-2 items-center p-2 rounded-[6px] bg-white/[0.03] border border-white/[0.06] text-[12px]"
                >
                  <div className="col-span-1 flex justify-center">
                    <input
                      type="checkbox"
                      checked={b.enabled}
                      onChange={(e) => updatePeqBand(b.id, { enabled: e.target.checked })}
                      className="accent-[#60cdff]"
                    />
                  </div>
                  <div className="col-span-2">
                    <select
                      value={b.filter_type}
                      onChange={(e) =>
                        updatePeqBand(b.id, {
                          filter_type: e.target.value as PeqFilter["filter_type"],
                        })
                      }
                      className="win-input w-full px-2 py-1 text-[12px]"
                    >
                      <option value="PK">峰值</option>
                      <option value="LSC">低架</option>
                      <option value="HSC">高架</option>
                      <option value="HPQ">高通</option>
                      <option value="LPQ">低通</option>
                    </select>
                  </div>
                  <div className="col-span-3 flex items-center gap-1.5">
                    <input
                      type="number"
                      min={20}
                      max={20000}
                      value={b.freq_hz}
                      onChange={(e) => updatePeqBand(b.id, { freq_hz: Number(e.target.value) })}
                      className="win-input w-full px-2 py-1 text-[12px] tabular-nums"
                    />
                    <span className="text-white/45 shrink-0">Hz</span>
                  </div>
                  <div className="col-span-3 flex items-center gap-1.5">
                    <input
                      type="number"
                      min={-15}
                      max={15}
                      step={0.5}
                      disabled={b.filter_type === "HPQ" || b.filter_type === "LPQ"}
                      value={b.gain_db}
                      onChange={(e) => updatePeqBand(b.id, { gain_db: Number(e.target.value) })}
                      className="win-input w-full px-2 py-1 text-[12px] tabular-nums disabled:opacity-40"
                    />
                    <span className="text-white/45 shrink-0">dB</span>
                  </div>
                  <div className="col-span-2 flex items-center gap-1.5">
                    <span className="text-white/45 shrink-0">Q</span>
                    <input
                      type="number"
                      min={0.2}
                      max={12}
                      step={0.1}
                      value={b.q}
                      onChange={(e) => updatePeqBand(b.id, { q: Number(e.target.value) })}
                      className="win-input w-full px-2 py-1 text-[12px] tabular-nums"
                    />
                  </div>
                  <div className="col-span-1 flex justify-end">
                    <button
                      onClick={() => removePeqBand(b.id)}
                      className="p-1.5 rounded-[4px] text-white/50 hover:text-white hover:bg-white/[0.08] transition"
                      title="删除"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {showPreview && (
            <pre className="p-3 rounded-[6px] bg-[#1c1c1c] border border-white/[0.07] text-[11px] font-mono text-white/75 overflow-x-auto max-h-56 select-text">
              {renderedPreview}
            </pre>
          )}
        </div>
      </div>
    </div>
  );
};

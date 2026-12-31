import React, { useMemo, useState } from "react";
import { Disc3, Monitor, Music, RefreshCw } from "lucide-react";
import type {
  AmbilightConfig,
  AmbilightTelemetry,
  DeviceSnapshot,
  FeatureToggles,
  MediaColorConfig,
  MediaColorTelemetry,
  MediaSessionInfo,
  MusicRhythmConfig,
  PlatformInfo,
  RhythmTelemetry,
  ServiceRuntimeStatus,
} from "../types/edifier";
import { SectionTitle, WinInfoBar, WinToggle } from "./WinUI";

interface LightingPanelProps {
  platform: PlatformInfo;
  snapshot: DeviceSnapshot | null;
  toggles: FeatureToggles;
  runtime: ServiceRuntimeStatus;
  rhythmConfig: MusicRhythmConfig;
  ambilightConfig: AmbilightConfig;
  mediaColorConfig: MediaColorConfig;
  swatches: [number, number, number][];
  rhythmTelemetry: RhythmTelemetry | null;
  ambilightTelemetry: AmbilightTelemetry | null;
  mediaColorTelemetry: MediaColorTelemetry | null;
  mediaSessions: MediaSessionInfo[];
  onSetLighting: (
    mode: number,
    r: number,
    g: number,
    b: number,
    brightness: number,
    speed: number
  ) => void;
  onToggleFeature: (patch: Partial<FeatureToggles>) => void;
  onUpdateRhythmConfig: (cfg: MusicRhythmConfig) => void;
  onUpdateAmbilightConfig: (cfg: AmbilightConfig) => void;
  onUpdateMediaColorConfig: (cfg: MediaColorConfig) => void;
  onRefreshMediaSessions: () => void;
}

function rgbToHex([r, g, b]: [number, number, number]): string {
  return (
    "#" +
    [r, g, b]
      .map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0"))
      .join("")
      .toUpperCase()
  );
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return [255, 157, 28];
  const n = parseInt(clean, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const SHORT_MODE_LABELS: Record<number, string> = {
  1: "流光",
  2: "内置律动",
  3: "潮汐",
  4: "纯色",
  5: "呼吸",
  6: "波浪",
  7: "关闭",
};

export const LightingPanel: React.FC<LightingPanelProps> = ({
  platform,
  snapshot,
  toggles,
  runtime,
  rhythmConfig,
  ambilightConfig,
  mediaColorConfig,
  swatches,
  rhythmTelemetry,
  ambilightTelemetry,
  mediaColorTelemetry,
  mediaSessions,
  onSetLighting,
  onToggleFeature,
  onUpdateRhythmConfig,
  onUpdateAmbilightConfig,
  onUpdateMediaColorConfig,
  onRefreshMediaSessions,
}) => {
  const cap = snapshot?.profile.capabilities.lighting;
  const activeModeId = snapshot?.lighting.active_mode ?? 1;
  const isMac = platform.os === "macos";

  const activeModeState = useMemo(() => {
    return (
      snapshot?.lighting.modes.find((m) => m.mode_id === activeModeId) ?? {
        mode_id: activeModeId,
        rgb: [255, 157, 28] as [number, number, number],
        brightness: 100,
        speed: 8,
      }
    );
  }, [snapshot, activeModeId]);

  const activeModeMeta = useMemo(
    () => cap?.modes.find((m) => m.id === activeModeId),
    [cap, activeModeId]
  );

  const [selectedRgb, setSelectedRgb] = useState<[number, number, number]>(
    activeModeState.rgb[0] + activeModeState.rgb[1] + activeModeState.rgb[2] > 3
      ? activeModeState.rgb
      : [255, 157, 28]
  );
  const [brightness, setBrightness] = useState<number>(
    activeModeState.brightness <= 100 ? activeModeState.brightness : 100
  );
  const [speed, setSpeed] = useState<number>(
    activeModeState.speed >= 1 && activeModeState.speed <= 10 ? activeModeState.speed : 8
  );
  const [customAppMode, setCustomAppMode] = useState(false);

  const applyMode = (
    modeId: number,
    overrideRgb?: [number, number, number],
    overrideBright?: number,
    overrideSpeed?: number
  ) => {
    const meta = cap?.modes.find((m) => m.id === modeId);
    const saved = snapshot?.lighting.modes.find((s) => s.mode_id === modeId);
    const rgb =
      overrideRgb ??
      (meta?.supports_color ? selectedRgb : meta?.default_rgb ?? saved?.rgb ?? [1, 0, 0]);
    const bright = overrideBright ?? (meta?.supports_brightness ? brightness : 0xff);
    const spd = overrideSpeed ?? (meta?.supports_speed ? speed : 0xff);
    onSetLighting(modeId, rgb[0], rgb[1], rgb[2], bright, spd);
  };

  const anyDynamicActive =
    toggles.music_rhythm || toggles.ambilight || toggles.media_color;

  const liveRgb: [number, number, number] =
    runtime.music_rhythm_running && rhythmTelemetry
      ? rhythmTelemetry.rgb
      : runtime.media_color_running && mediaColorTelemetry?.has_color
      ? mediaColorTelemetry.primary_rgb
      : runtime.ambilight_running && ambilightTelemetry?.active !== false && ambilightTelemetry
      ? ambilightTelemetry.rgb
      : selectedRgb;
  const liveHex = rgbToHex(liveRgb);

  const activeDynamicParts: string[] = [];
  if (toggles.music_rhythm) activeDynamicParts.push("音乐律动");
  if (toggles.media_color) activeDynamicParts.push("歌曲封面取色");
  if (toggles.ambilight) activeDynamicParts.push("屏幕光同步");

  const hasColorPicker = toggles.media_color || toggles.ambilight;

  // Build dropdown value for target media app
  const knownAppIds = useMemo(
    () => new Set(mediaSessions.map((s) => s.app_id)),
    [mediaSessions]
  );
  const isCustomTarget =
    customAppMode ||
    (mediaColorConfig.target_app.trim() !== "" &&
      !knownAppIds.has(mediaColorConfig.target_app));

  return (
    <div className="space-y-4">
      <div className="pb-1">
        <h2 className="text-[24px] font-semibold text-white tracking-tight">氛围灯</h2>
        <p className="text-[12px] text-white/55 mt-0.5">
          切换音箱内置灯光，或自由组合音乐律动、歌曲封面取色与屏幕光同步。
        </p>
      </div>

      {/* Built-in Hardware Modes */}
      <SectionTitle>内置灯光模式</SectionTitle>
      <div className="win-card p-4 space-y-4">
        <div className="flex flex-wrap gap-2">
          {(cap?.modes ?? []).map((m) => {
            const selected = !anyDynamicActive && activeModeId === m.id;
            return (
              <button
                key={m.id}
                onClick={() => {
                  const saved = snapshot?.lighting.modes.find((s) => s.mode_id === m.id);
                  if (m.supports_color && saved) setSelectedRgb(saved.rgb);
                  if (m.supports_brightness && saved && saved.brightness <= 100)
                    setBrightness(saved.brightness);
                  if (m.supports_speed && saved && saved.speed <= 10) setSpeed(saved.speed);
                  applyMode(m.id);
                }}
                className={`px-3.5 py-1.5 rounded-[4px] text-[13px] border transition ${
                  selected
                    ? "bg-[#60cdff] text-black font-semibold border-[#60cdff]"
                    : "bg-white/[0.04] text-white/80 border-white/[0.08] hover:bg-white/[0.08]"
                }`}
              >
                {SHORT_MODE_LABELS[m.id] ?? m.label}
              </button>
            );
          })}
        </div>

        {/* Color & Brightness/Speed */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-5 pt-3 border-t border-white/[0.07]">
          <div className="space-y-2.5">
            <div className="flex items-center justify-between text-[13px]">
              <span className="text-white/80">灯光颜色</span>
              <span className="text-[12px] font-mono text-white/55">{rgbToHex(selectedRgb)}</span>
            </div>
            <div className="flex items-center gap-2.5">
              <input
                type="color"
                value={rgbToHex(selectedRgb)}
                onChange={(e) => {
                  const rgb = hexToRgb(e.target.value);
                  setSelectedRgb(rgb);
                  const targetMode = activeModeMeta?.supports_color
                    ? activeModeId
                    : cap?.realtime_rgb_mode ?? 4;
                  applyMode(targetMode, rgb);
                }}
                className="w-10 h-8 rounded-[4px] bg-transparent border border-white/15 cursor-pointer"
              />
              <div className="flex flex-wrap gap-1.5">
                {swatches.map((sw, idx) => {
                  const hx = rgbToHex(sw);
                  return (
                    <button
                      key={idx}
                      onClick={() => {
                        setSelectedRgb(sw);
                        const targetMode = activeModeMeta?.supports_color
                          ? activeModeId
                          : cap?.realtime_rgb_mode ?? 4;
                        applyMode(targetMode, sw);
                      }}
                      className="w-7 h-7 rounded-[4px] border border-white/20 hover:scale-105 transition"
                      style={{ backgroundColor: hx }}
                      title={hx}
                    />
                  );
                })}
              </div>
            </div>
          </div>

          <div className="space-y-3">
            <div>
              <div className="flex justify-between text-[13px] mb-1">
                <span className="text-white/80">亮度</span>
                <span className="text-white/55 tabular-nums">{brightness}%</span>
              </div>
              <input
                type="range"
                min={5}
                max={100}
                value={brightness}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  setBrightness(v);
                  applyMode(activeModeId, undefined, v, undefined);
                }}
                className="win-slider w-full"
              />
            </div>
            <div>
              <div className="flex justify-between text-[13px] mb-1">
                <span className="text-white/80">变化速度</span>
                <span className="text-white/55 tabular-nums">{speed} / 10</span>
              </div>
              <input
                type="range"
                min={1}
                max={10}
                value={speed}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  setSpeed(v);
                  applyMode(activeModeId, undefined, undefined, v);
                }}
                className="win-slider w-full"
              />
            </div>
          </div>
        </div>
      </div>

      {/* Dynamic PC Sync Modes (Combinable SettingsExpanders) */}
      <SectionTitle>电脑动态灯光（需保持软件运行，可叠加开启）</SectionTitle>

      {activeDynamicParts.length >= 2 && (
        <WinInfoBar
          severity="info"
          title={`已叠加：${activeDynamicParts.join(" + ")}`}
          message={
            toggles.music_rhythm
              ? "取色决定灯光色彩，音乐律动驱动明暗节拍；未取到颜色时自动恢复为律动默认配色。"
              : "播放歌曲时优先同步专辑封面主题色，暂停后自动过渡回屏幕光同步。"
          }
        />
      )}

      <div className="space-y-1.5">
        {/* 1. Music Rhythm */}
        <div className="win-card overflow-hidden">
          <div className="px-4 py-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-3.5">
              <Music className="w-4 h-4 text-white/80 shrink-0" />
              <div>
                <div className="text-[14px] text-white">音乐律动</div>
                <div className="text-[12px] text-white/55">
                  {platform.supports_music_rhythm
                    ? "灯光随电脑声音节奏明暗跳动，可与歌曲封面取色或屏幕取色同时开启"
                    : "macOS 暂未接入系统音频回环采集，后续版本支持；可先使用歌曲封面取色或屏幕光同步"}
                </div>
              </div>
            </div>
            <WinToggle
              checked={toggles.music_rhythm}
              disabled={!platform.supports_music_rhythm}
              onChange={(v) => onToggleFeature({ music_rhythm: v })}
              ariaLabel="音乐律动"
            />
          </div>

          {toggles.music_rhythm && (
            <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3">
              <div className="h-16 rounded-[6px] bg-[#1c1c1c] border border-white/[0.06] px-3 py-2 flex items-end gap-1">
                {(rhythmTelemetry?.bands ?? Array(16).fill(0.05)).map((val, i) => (
                  <div
                    key={i}
                    className="flex-1 rounded-t-[2px] transition-all duration-75"
                    style={{
                      height: `${Math.max(5, Math.round(val * 100))}%`,
                      backgroundColor: runtime.music_rhythm_running
                        ? liveHex
                        : "rgba(255,255,255,0.15)",
                    }}
                  />
                ))}
              </div>
              <div className="text-[12px] text-white/55 truncate">
                {rhythmTelemetry?.status ?? "正在连接系统音频..."}
              </div>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-4 items-center">
                <div className="flex items-center gap-2">
                  <span className="text-[12px] text-white/70 shrink-0">
                    {hasColorPicker ? "默认回退配色" : "配色"}
                  </span>
                  <select
                    value={rhythmConfig.palette}
                    onChange={(e) =>
                      onUpdateRhythmConfig({
                        ...rhythmConfig,
                        palette: e.target.value as MusicRhythmConfig["palette"],
                      })
                    }
                    className="win-input flex-1 px-2.5 py-1"
                  >
                    <option value="cyber">霓虹</option>
                    <option value="vinyl">暖金</option>
                    <option value="aurora">极光</option>
                    <option value="ember">火焰</option>
                  </select>
                </div>
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>灵敏度</span>
                    <span className="tabular-nums">{rhythmConfig.sensitivity.toFixed(1)}x</span>
                  </div>
                  <input
                    type="range"
                    min={0.5}
                    max={3.0}
                    step={0.1}
                    value={rhythmConfig.sensitivity}
                    onChange={(e) =>
                      onUpdateRhythmConfig({ ...rhythmConfig, sensitivity: Number(e.target.value) })
                    }
                    className="win-slider w-full"
                  />
                </div>
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>刷新率</span>
                    <span className="tabular-nums">{Math.min(22, rhythmConfig.fps)} FPS</span>
                  </div>
                  <input
                    type="range"
                    min={10}
                    max={22}
                    step={1}
                    value={Math.min(22, rhythmConfig.fps)}
                    onChange={(e) =>
                      onUpdateRhythmConfig({ ...rhythmConfig, fps: Number(e.target.value) })
                    }
                    className="win-slider w-full"
                  />
                </div>
              </div>
            </div>
          )}
        </div>

        {/* 2. Media Cover Color */}
        <div className="win-card overflow-hidden">
          <div className="px-4 py-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-3.5">
              <Disc3 className="w-4 h-4 text-white/80 shrink-0" />
              <div>
                <div className="text-[14px] text-white">歌曲封面取色</div>
                <div className="text-[12px] text-white/55">
                  自动提取指定音频软件当前歌曲的封面主题色，切歌时平滑变色
                </div>
              </div>
            </div>
            <WinToggle
              checked={toggles.media_color}
              onChange={(v) => {
                if (v) onRefreshMediaSessions();
                onToggleFeature({ media_color: v });
              }}
              ariaLabel="歌曲封面取色"
            />
          </div>

          {toggles.media_color && (
            <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3.5">
              {/* Live Now-Playing & Extracted Theme Swatches */}
              <div className="rounded-[6px] bg-[#1c1c1c] border border-white/[0.06] px-3 py-2.5 flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="text-[13px] text-white/90 truncate">
                    {mediaColorTelemetry?.title
                      ? `${mediaColorTelemetry.title}${
                          mediaColorTelemetry.artist ? ` - ${mediaColorTelemetry.artist}` : ""
                        }`
                      : mediaColorTelemetry?.status ?? "正在读取播放信息..."}
                  </div>
                  <div className="text-[11px] text-white/50 truncate mt-0.5">
                    {mediaColorTelemetry?.status ?? "支持 MyGo Music、网易云、QQ 音乐、Spotify、浏览器等"}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <span
                    className="w-6 h-6 rounded-[4px] border border-white/20"
                    style={{
                      backgroundColor: mediaColorTelemetry?.has_color
                        ? rgbToHex(mediaColorTelemetry.primary_rgb)
                        : "#2a2a2a",
                    }}
                    title="主色"
                  />
                  <span
                    className="w-6 h-6 rounded-[4px] border border-white/20"
                    style={{
                      backgroundColor: mediaColorTelemetry?.has_color
                        ? rgbToHex(mediaColorTelemetry.accent_rgb)
                        : "#2a2a2a",
                    }}
                    title="点缀色"
                  />
                </div>
              </div>

              {/* Target Audio App Picker */}
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[12px] text-white/70 shrink-0">指定软件</span>
                <select
                  value={isCustomTarget ? "__custom__" : mediaColorConfig.target_app}
                  onChange={(e) => {
                    const val = e.target.value;
                    if (val === "__custom__") {
                      setCustomAppMode(true);
                    } else {
                      setCustomAppMode(false);
                      onUpdateMediaColorConfig({ ...mediaColorConfig, target_app: val });
                    }
                  }}
                  className="win-input flex-1 min-w-[180px] px-2.5 py-1.5"
                >
                  <option value="">自动跟随正在播放</option>
                  {mediaSessions.map((s) => (
                    <option key={s.app_id} value={s.app_id}>
                      {s.display_name} ({s.app_id})
                      {s.status === "playing" ? " · 播放中" : ""}
                    </option>
                  ))}
                  <option value="__custom__">手动输入软件名...</option>
                </select>
                <button
                  onClick={onRefreshMediaSessions}
                  className="win-button px-2.5 py-1.5 flex items-center gap-1.5 text-[12px]"
                  title="刷新当前打开的音乐软件列表"
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                  刷新软件
                </button>
              </div>

              {isCustomTarget && (
                <input
                  type="text"
                  value={mediaColorConfig.target_app}
                  onChange={(e) =>
                    onUpdateMediaColorConfig({
                      ...mediaColorConfig,
                      target_app: e.target.value,
                    })
                  }
                  placeholder={
                    isMac
                      ? "输入应用名或关键词（如 Spotify、Music、NetEaseMusic）"
                      : "输入软件进程名或关键词（如 MyGo Music.exe、cloudmusic）"
                  }
                  className="win-input w-full px-2.5 py-1.5 font-mono text-[12px]"
                />
              )}

              <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>色彩饱和度</span>
                    <span className="tabular-nums">
                      {mediaColorConfig.saturation_boost.toFixed(2)}x
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0.9}
                    max={2.0}
                    step={0.05}
                    value={mediaColorConfig.saturation_boost}
                    onChange={(e) =>
                      onUpdateMediaColorConfig({
                        ...mediaColorConfig,
                        saturation_boost: Number(e.target.value),
                      })
                    }
                    className="win-slider w-full"
                  />
                </div>
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>基础亮度</span>
                    <span className="tabular-nums">{mediaColorConfig.brightness}%</span>
                  </div>
                  <input
                    type="range"
                    min={15}
                    max={100}
                    step={5}
                    value={mediaColorConfig.brightness}
                    onChange={(e) =>
                      onUpdateMediaColorConfig({
                        ...mediaColorConfig,
                        brightness: Number(e.target.value),
                      })
                    }
                    className="win-slider w-full"
                  />
                </div>
              </div>
            </div>
          )}
        </div>

        {/* 3. Screen Ambilight */}
        <div className="win-card overflow-hidden">
          <div className="px-4 py-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-3.5">
              <Monitor className="w-4 h-4 text-white/80 shrink-0" />
              <div>
                <div className="text-[14px] text-white">屏幕光同步</div>
                <div className="text-[12px] text-white/55">
                  灯光跟随屏幕画面主色调同步变化，可与音乐律动叠加使用
                </div>
              </div>
            </div>
            <WinToggle
              checked={toggles.ambilight}
              onChange={(v) => onToggleFeature({ ambilight: v })}
              ariaLabel="屏幕光同步"
            />
          </div>

          {toggles.ambilight && (
            <div className="px-4 pb-4 pt-3 border-t border-white/[0.06] bg-black/15 space-y-3">
              <div className="flex items-center justify-between">
                <span className="text-[12px] text-white/60">
                  {ambilightTelemetry?.active === false
                    ? ambilightTelemetry?.status || "当前画面过暗或未取到颜色"
                    : `当前拾取颜色：${ambilightTelemetry ? rgbToHex(ambilightTelemetry.rgb) : "--"}`}
                </span>
                <span
                  className="w-6 h-6 rounded-[4px] border border-white/20"
                  style={{
                    backgroundColor:
                      ambilightTelemetry && ambilightTelemetry.active !== false
                        ? rgbToHex(ambilightTelemetry.rgb)
                        : "#2a2a2a",
                  }}
                />
              </div>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-4 items-center">
                <div className="flex items-center gap-2">
                  <span className="text-[12px] text-white/70 shrink-0">区域</span>
                  <select
                    value={ambilightConfig.region}
                    onChange={(e) =>
                      onUpdateAmbilightConfig({
                        ...ambilightConfig,
                        region: e.target.value as AmbilightConfig["region"],
                      })
                    }
                    className="win-input flex-1 px-2.5 py-1"
                  >
                    <option value="edges">屏幕边缘</option>
                    <option value="bottom">底部区域</option>
                    <option value="full">全屏</option>
                  </select>
                </div>
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>色彩饱和度</span>
                    <span className="tabular-nums">
                      {ambilightConfig.saturation_boost.toFixed(2)}x
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0.9}
                    max={2.0}
                    step={0.05}
                    value={ambilightConfig.saturation_boost}
                    onChange={(e) =>
                      onUpdateAmbilightConfig({
                        ...ambilightConfig,
                        saturation_boost: Number(e.target.value),
                      })
                    }
                    className="win-slider w-full"
                  />
                </div>
                <div>
                  <div className="flex justify-between text-[12px] text-white/70 mb-1">
                    <span>过渡平滑</span>
                    <span className="tabular-nums">
                      {Math.round(ambilightConfig.smoothing * 100)}%
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0.1}
                    max={0.85}
                    step={0.05}
                    value={ambilightConfig.smoothing}
                    onChange={(e) =>
                      onUpdateAmbilightConfig({
                        ...ambilightConfig,
                        smoothing: Number(e.target.value),
                      })
                    }
                    className="win-slider w-full"
                  />
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

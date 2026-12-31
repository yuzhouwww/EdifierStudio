import React, { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api/tauri";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { DashboardPanel } from "./components/DashboardPanel";
import { EqPanel } from "./components/EqPanel";
import { LightingPanel } from "./components/LightingPanel";
import { DspPanel } from "./components/DspPanel";
import { AutomationPanel } from "./components/AutomationPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import type {
  AmbilightConfig,
  AmbilightTelemetry,
  ApoStatus,
  AppConfig,
  AutoProfileEvent,
  AutoProfileRule,
  DeviceProfile,
  DeviceSnapshot,
  DspConfig,
  EqBand,
  FeatureToggles,
  LoudnessConfig,
  LoudnessTelemetry,
  MediaColorConfig,
  MediaColorTelemetry,
  MediaSessionInfo,
  MusicRhythmConfig,
  NavTab,
  PlatformInfo,
  RhythmTelemetry,
  SavedEqPreset,
  ServiceRuntimeStatus,
} from "./types/edifier";
import { DEFAULT_PLATFORM_INFO } from "./types/edifier";

const EMPTY_RUNTIME: ServiceRuntimeStatus = {
  connection_guard_running: false,
  music_rhythm_running: false,
  ambilight_running: false,
  media_color_running: false,
  dynamic_loudness_running: false,
  auto_profile_running: false,
};

export default function App() {
  const [activeTab, setActiveTab] = useState<NavTab>("dashboard");
  const [platform, setPlatform] = useState<PlatformInfo>(DEFAULT_PLATFORM_INFO);
  const [windowMaximized, setWindowMaximized] = useState(false);
  const [snapshot, setSnapshot] = useState<DeviceSnapshot | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [resettingUsb, setResettingUsb] = useState(false);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [runtime, setRuntime] = useState<ServiceRuntimeStatus>(EMPTY_RUNTIME);
  const [profiles, setProfiles] = useState<DeviceProfile[]>([]);
  const [customProfilesDir, setCustomProfilesDir] = useState("");
  const [apoStatus, setApoStatus] = useState<ApoStatus | null>(null);
  const [dspPreview, setDspPreview] = useState("");
  const [toast, setToast] = useState<{ text: string; kind: "ok" | "err" } | null>(null);

  const [rhythmTelemetry, setRhythmTelemetry] = useState<RhythmTelemetry | null>(null);
  const [ambilightTelemetry, setAmbilightTelemetry] = useState<AmbilightTelemetry | null>(null);
  const [mediaColorTelemetry, setMediaColorTelemetry] = useState<MediaColorTelemetry | null>(null);
  const [mediaSessions, setMediaSessions] = useState<MediaSessionInfo[]>([]);
  const [loudnessTelemetry, setLoudnessTelemetry] = useState<LoudnessTelemetry | null>(null);
  const [autoEvent, setAutoEvent] = useState<AutoProfileEvent | null>(null);

  // Coalesced trailing-edge timers so rapid slider drags never flood the R20 HID endpoint.
  const volTimerRef = useRef<number | null>(null);
  const eqTimersRef = useRef<Record<number, number>>({});
  const lightTimerRef = useRef<number | null>(null);

  const notify = useCallback((text: string, kind: "ok" | "err" = "ok") => {
    setToast({ text, kind });
    window.setTimeout(() => {
      setToast((prev) => (prev?.text === text ? null : prev));
    }, 3200);
  }, []);

  const connect = useCallback(
    async (profileId?: string) => {
      setConnecting(true);
      try {
        const snap = await api.connectDevice(profileId);
        setSnapshot(snap);
        notify(`已连接 ${snap.device_name}`);
      } catch (err) {
        notify(String(err), "err");
      } finally {
        setConnecting(false);
      }
    },
    [notify]
  );

  const refreshApo = useCallback(async () => {
    try {
      const st = await api.getApoStatus();
      setApoStatus(st);
    } catch {
      // ignore outside Tauri
    }
  }, []);

  const refreshMediaSessions = useCallback(async () => {
    try {
      const list = await api.listMediaSessions();
      setMediaSessions(list);
    } catch {
      // ignore outside Tauri
    }
  }, []);

  useEffect(() => {
    let mounted = true;
    const unlisteners: (() => void)[] = [];

    (async () => {
      try {
        const [cfg, rt, profs, dir, apo, plat] = await Promise.all([
          api.getAppConfig(),
          api.getServiceStatus(),
          api.listProfiles(),
          api.getCustomProfilesDir(),
          api.getApoStatus(),
          api.getPlatformInfo(),
        ]);
        if (!mounted) return;
        setConfig(cfg);
        setRuntime(rt);
        setProfiles(profs);
        setCustomProfilesDir(dir);
        setApoStatus(apo);
        setPlatform(plat);
        const preview = await api.previewDspConfig(cfg.dsp);
        if (mounted) setDspPreview(preview);

        // Reuse startup handshake snapshot first to avoid duplicate HID bursts on launch.
        const cached = await api.getDeviceSnapshot();
        if (mounted && cached && cached.connected) {
          setSnapshot(cached);
        } else {
          try {
            const snap = await api.connectDevice();
            if (mounted) setSnapshot(snap);
          } catch (err) {
            if (mounted) notify(String(err), "err");
          }
        }

        unlisteners.push(await api.onServiceStatus((s) => mounted && setRuntime(s)));
        unlisteners.push(
          await api.onDeviceStateChanged((snap) => {
            if (!mounted) return;
            setSnapshot(snap);
            if (snap?.connected) {
              notify(`已重新连接 ${snap.device_name}`);
            } else {
              notify("音箱连接已断开", "err");
            }
          })
        );
        unlisteners.push(await api.onRhythmTelemetry((t) => mounted && setRhythmTelemetry(t)));
        unlisteners.push(await api.onAmbilightTelemetry((t) => mounted && setAmbilightTelemetry(t)));
        unlisteners.push(
          await api.onMediaColorTelemetry((t) => mounted && setMediaColorTelemetry(t))
        );
        unlisteners.push(await api.onLoudnessTelemetry((t) => mounted && setLoudnessTelemetry(t)));
        unlisteners.push(await api.onAutoProfileSwitched((e) => mounted && setAutoEvent(e)));
        try {
          const sessions = await api.listMediaSessions();
          if (mounted) setMediaSessions(sessions);
        } catch {
          // ignore
        }
      } catch (err) {
        console.error("Bootstrap error:", err);
      }
    })();

    return () => {
      mounted = false;
      for (const u of unlisteners) u();
    };
  }, []);

  const handleToggleFeature = async (patch: Partial<FeatureToggles>) => {
    if (!config) return;
    const prevDspOn = config.toggles.pc_dsp_enabled;
    const nextToggles: FeatureToggles = { ...config.toggles, ...patch };
    try {
      const [saved, rt] = await api.updateFeatureToggles(nextToggles);
      setConfig({ ...config, toggles: saved });
      setRuntime(rt);
      const preview = await api.previewDspConfig(config.dsp);
      setDspPreview(preview);
      await refreshApo();
      if (!prevDspOn && saved.pc_dsp_enabled && saved.auto_flat_eq_on_dsp) {
        const updatedSnap = await api.getDeviceSnapshot();
        if (updatedSnap) {
          setSnapshot(updatedSnap);
          notify("已开启电脑音效，并将音箱均衡器归零平直");
        }
      }
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetVolume = (level: number) => {
    if (!snapshot) return;
    setSnapshot({ ...snapshot, volume: level });
    if (volTimerRef.current !== null) {
      window.clearTimeout(volTimerRef.current);
    }
    volTimerRef.current = window.setTimeout(async () => {
      volTimerRef.current = null;
      try {
        const actual = await api.setVolume(level);
        setSnapshot((prev) => (prev ? { ...prev, volume: actual } : prev));
      } catch (err) {
        notify(String(err), "err");
      }
    }, 70);
  };

  const handleSetInput = async (sourceId: number) => {
    if (!snapshot) return;
    try {
      await api.setInputSource(sourceId);
      setSnapshot({ ...snapshot, input_source: sourceId });
      notify("输入源已切换");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetChannel = async (optionId: number) => {
    if (!snapshot) return;
    try {
      await api.setChannelSwap(optionId);
      setSnapshot({ ...snapshot, channel_mode: optionId });
      notify("左右声道已更新");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetPromptTone = async (enabled: boolean) => {
    if (!snapshot) return;
    try {
      await api.setPromptTone(enabled);
      setSnapshot({ ...snapshot, prompt_tone_enabled: enabled });
      notify(enabled ? "已开启提示音" : "已关闭提示音");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetTimedShutdown = async (minutes: number) => {
    if (!snapshot) return;
    try {
      await api.setTimedShutdown(minutes);
      setSnapshot({ ...snapshot, timed_shutdown_raw: minutes });
      notify(minutes === 0 ? "已关闭定时关机" : `将在 ${minutes} 分钟后自动待机`);
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetEqMode = async (modeId: number) => {
    if (!snapshot) return;
    try {
      await api.setEqMode(modeId);
      setSnapshot({ ...snapshot, eq_mode: modeId });
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetEqBand = (index: number, freqHz: number, gainDb: number) => {
    if (!snapshot) return;
    const needSwitchToDiy = snapshot.eq_mode !== 3;
    const nextBands = snapshot.eq_bands.map((b) =>
      b.index === index ? { ...b, freq_hz: freqHz, gain_db: gainDb } : b
    );
    setSnapshot({ ...snapshot, eq_mode: 3, eq_bands: nextBands });
    const existing = eqTimersRef.current[index];
    if (existing !== undefined) {
      window.clearTimeout(existing);
    }
    eqTimersRef.current[index] = window.setTimeout(async () => {
      delete eqTimersRef.current[index];
      try {
        if (needSwitchToDiy) {
          await api.setEqMode(3);
        }
        await api.setEqBand(index, freqHz, gainDb);
      } catch (err) {
        notify(String(err), "err");
      }
    }, 110);
  };

  const handleApplyEqPreset = async (bands: EqBand[]) => {
    if (!snapshot) return;
    setSnapshot({ ...snapshot, eq_mode: 3, eq_bands: bands });
    try {
      await api.applyEqBands(bands);
      notify("均衡器已应用至音箱");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleFlattenHardwareEq = async () => {
    if (!snapshot) return;
    const defaultFreqs = snapshot.profile.capabilities.eq.default_freqs_hz;
    const freqs = defaultFreqs.length > 0 ? defaultFreqs : [62, 250, 1000, 4000, 8000, 16000];
    const flat: EqBand[] = freqs.map((freq_hz, index) => ({ index, freq_hz, gain_db: 0 }));
    await handleApplyEqPreset(flat);
  };

  const handleSavePresets = async (presets: SavedEqPreset[]) => {
    if (!config) return;
    try {
      const saved = await api.saveEqPresets(presets);
      setConfig({ ...config, eq_presets: saved });
      notify("预设已保存");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSetLighting = (
    mode: number,
    r: number,
    g: number,
    b: number,
    brightness: number,
    speed: number
  ) => {
    if (
      config &&
      (config.toggles.music_rhythm || config.toggles.ambilight || config.toggles.media_color)
    ) {
      setConfig({
        ...config,
        toggles: {
          ...config.toggles,
          music_rhythm: false,
          ambilight: false,
          media_color: false,
        },
      });
    }
    setSnapshot((prev) =>
      prev
        ? {
            ...prev,
            lighting: {
              active_mode: mode,
              modes: prev.lighting.modes.map((m) =>
                m.mode_id === mode ? { ...m, rgb: [r, g, b], brightness, speed } : m
              ),
            },
          }
        : prev
    );
    if (lightTimerRef.current !== null) {
      window.clearTimeout(lightTimerRef.current);
    }
    lightTimerRef.current = window.setTimeout(async () => {
      lightTimerRef.current = null;
      try {
        await api.setLighting(mode, r, g, b, brightness, speed);
      } catch (err) {
        notify(String(err), "err");
      }
    }, 80);
  };

  const handleUpdateDsp = async (next: DspConfig) => {
    if (!config) return;
    setConfig({ ...config, dsp: next });
    try {
      const rendered = await api.updateDspConfig(next);
      setDspPreview(rendered);
      await refreshApo();
    } catch (err) {
      const preview = await api.previewDspConfig(next);
      setDspPreview(preview);
      notify(String(err), "err");
    }
  };

  const handleHookApo = async () => {
    try {
      const st = await api.hookApo();
      setApoStatus(st);
      if (config) {
        const rendered = await api.updateDspConfig(config.dsp);
        setDspPreview(rendered);
      }
      notify("Equalizer APO 已关联就绪");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleUpdateRhythm = async (next: MusicRhythmConfig) => {
    if (!config) return;
    setConfig({ ...config, music_rhythm: next });
    await api.updateMusicRhythmConfig(next);
  };

  const handleUpdateAmbilight = async (next: AmbilightConfig) => {
    if (!config) return;
    setConfig({ ...config, ambilight: next });
    await api.updateAmbilightConfig(next);
  };

  const handleUpdateMediaColor = async (next: MediaColorConfig) => {
    if (!config) return;
    setConfig({ ...config, media_color: next });
    await api.updateMediaColorConfig(next);
  };

  const handleUpdateLoudness = async (next: LoudnessConfig) => {
    if (!config) return;
    setConfig({ ...config, loudness: next });
    await api.updateLoudnessConfig(next);
  };

  const handleSaveRules = async (rules: AutoProfileRule[]) => {
    if (!config) return;
    try {
      const saved = await api.saveAutoRules(rules);
      setConfig({ ...config, auto_rules: saved });
      notify("规则已保存");
    } catch (err) {
      notify(String(err), "err");
    }
  };

  const handleSoftResetUsb = async () => {
    setResettingUsb(true);
    try {
      const snap = await api.softResetUsbDevice();
      setSnapshot(snap);
      notify(`已重置 USB 并重新连接 ${snap.device_name}`);
    } catch (err) {
      notify(String(err), "err");
    } finally {
      setResettingUsb(false);
    }
  };

  const toggles: FeatureToggles = config?.toggles ?? {
    auto_reconnect: false,
    keep_alive_heartbeat: false,
    auto_flat_eq_on_dsp: false,
    pc_dsp_enabled: false,
    dynamic_loudness: false,
    music_rhythm: false,
    ambilight: false,
    media_color: false,
    auto_profile: false,
    minimize_to_tray: false,
    autostart: false,
    global_shortcuts: false,
  };

  const defaultDsp: DspConfig = config?.dsp ?? {
    target_endpoint: "EDIFIER R20",
    preamp_db: 0,
    auto_preamp: true,
    desktop_correction: {
      enabled: true,
      wall_distance: "close",
      desk_placement: "flat_desk",
      desk_material: "wood",
      highpass_protection: true,
      highpass_hz: 70,
    },
    virtual_bass: false,
    virtual_bass_amount: 0.45,
    stereo_widener: false,
    stereo_width: 0.35,
    vocal_clarity: false,
    late_night_mode: false,
    peq_enabled: false,
    peq_bands: [],
  };

  const hardwareEqIsFlat = Boolean(
    snapshot && snapshot.eq_mode === 3 && snapshot.eq_bands.every((b) => b.gain_db === 0)
  );

  const isMac = platform.os === "macos";

  return (
    <div
      className={`h-screen w-screen flex flex-col bg-[#202020] text-white overflow-hidden ${
        windowMaximized || isMac ? "" : "border border-white/[0.08]"
      }`}
    >
      <TitleBar platform={platform} onMaximizedChange={setWindowMaximized} />

      <div className="flex-1 flex min-h-0 overflow-hidden">
        <Sidebar
          activeTab={activeTab}
          onSelectTab={setActiveTab}
          snapshot={snapshot}
          connecting={connecting}
          onReconnect={() => connect()}
        />

        <main className="flex-1 bg-[#272727] rounded-tl-[8px] border-t border-l border-white/[0.06] overflow-y-auto px-8 py-6 relative">
        <div className="max-w-[920px] mx-auto pb-10">
          {activeTab === "dashboard" && (
            <DashboardPanel
              snapshot={snapshot}
              connecting={connecting}
              resettingUsb={resettingUsb}
              toggles={toggles}
              dsp={defaultDsp}
              hardwareEqIsFlat={hardwareEqIsFlat}
              onConnect={() => connect()}
              onSoftResetUsb={handleSoftResetUsb}
              onRefresh={async () => {
                try {
                  const snap = await api.refreshDevice();
                  setSnapshot(snap);
                  notify("状态已刷新");
                } catch (err) {
                  notify(String(err), "err");
                }
              }}
              onSetVolume={handleSetVolume}
              onSetInput={handleSetInput}
              onSetChannel={handleSetChannel}
              onSetPromptTone={handleSetPromptTone}
              onSetTimedShutdown={handleSetTimedShutdown}
              onFlattenHardwareEq={handleFlattenHardwareEq}
              onNavigate={setActiveTab}
            />
          )}

          {activeTab === "eq" && (
            <EqPanel
              snapshot={snapshot}
              presets={config?.eq_presets ?? []}
              pcDspEnabled={toggles.pc_dsp_enabled}
              hardwareEqIsFlat={hardwareEqIsFlat}
              onSetEqMode={handleSetEqMode}
              onSetEqBand={handleSetEqBand}
              onApplyPreset={handleApplyEqPreset}
              onSavePresets={handleSavePresets}
              onFlattenHardwareEq={handleFlattenHardwareEq}
            />
          )}

          {activeTab === "lighting" && config && (
            <LightingPanel
              platform={platform}
              snapshot={snapshot}
              toggles={toggles}
              runtime={runtime}
              rhythmConfig={config.music_rhythm}
              ambilightConfig={config.ambilight}
              mediaColorConfig={
                config.media_color ?? {
                  target_app: "",
                  saturation_boost: 1.35,
                  brightness: 90,
                }
              }
              swatches={config.custom_swatches}
              rhythmTelemetry={rhythmTelemetry}
              ambilightTelemetry={ambilightTelemetry}
              mediaColorTelemetry={mediaColorTelemetry}
              mediaSessions={mediaSessions}
              onSetLighting={handleSetLighting}
              onToggleFeature={handleToggleFeature}
              onUpdateRhythmConfig={handleUpdateRhythm}
              onUpdateAmbilightConfig={handleUpdateAmbilight}
              onUpdateMediaColorConfig={handleUpdateMediaColor}
              onRefreshMediaSessions={refreshMediaSessions}
            />
          )}

          {activeTab === "dsp" && config && (
            <DspPanel
              platform={platform}
              toggles={toggles}
              runtime={runtime}
              apoStatus={apoStatus}
              dsp={config.dsp}
              loudness={config.loudness}
              loudnessTelemetry={loudnessTelemetry}
              renderedPreview={dspPreview}
              hardwareEqIsFlat={hardwareEqIsFlat}
              onToggleFeature={handleToggleFeature}
              onRefreshApo={refreshApo}
              onHookApo={handleHookApo}
              onDownloadApo={() => api.openApoDownload().catch((e) => notify(String(e), "err"))}
              onUpdateDsp={handleUpdateDsp}
              onUpdateLoudness={handleUpdateLoudness}
              onFlattenHardwareEq={handleFlattenHardwareEq}
            />
          )}

          {activeTab === "automation" && config && (
            <AutomationPanel
              platform={platform}
              toggles={toggles}
              runtime={runtime}
              rules={config.auto_rules}
              presets={config.eq_presets}
              lastEvent={autoEvent}
              onToggleFeature={handleToggleFeature}
              onSaveRules={handleSaveRules}
            />
          )}

          {activeTab === "settings" && (
            <SettingsPanel
              platform={platform}
              toggles={toggles}
              runtime={runtime}
              profiles={profiles}
              customProfilesDir={customProfilesDir}
              onToggleFeature={handleToggleFeature}
              onConnectProfile={(id) => connect(id)}
            />
          )}
        </div>

        {/* Native WinUI 3 Flyout Toast */}
        {toast && (
          <div
            className={`fixed bottom-5 right-6 px-4 py-2.5 rounded-[6px] text-[13px] border shadow-xl transition ${
              toast.kind === "err"
                ? "bg-[#442726] border-[#ff99a4]/35 text-white"
                : "bg-[#2c2c2c] border-white/15 text-white/95"
            }`}
          >
            {toast.text}
          </div>
        )}
        </main>
      </div>
    </div>
  );
}

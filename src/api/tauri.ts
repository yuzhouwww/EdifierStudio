import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AmbilightConfig,
  AmbilightTelemetry,
  ApoStatus,
  AppConfig,
  AutoProfileEvent,
  AutoProfileRule,
  DeviceProfile,
  DeviceSnapshot,
  DiscoveredDevice,
  DspConfig,
  EqBand,
  FeatureToggles,
  LoudnessConfig,
  LoudnessTelemetry,
  MediaColorConfig,
  MediaColorTelemetry,
  MediaSessionInfo,
  MusicRhythmConfig,
  PlatformInfo,
  RhythmTelemetry,
  SavedEqPreset,
  ServiceRuntimeStatus,
} from "../types/edifier";

export const api = {
  listProfiles: () => invoke<DeviceProfile[]>("list_profiles"),
  getPlatformInfo: () => invoke<PlatformInfo>("get_platform_info"),
  getCustomProfilesDir: () => invoke<string>("get_custom_profiles_dir"),
  scanDevices: () => invoke<DiscoveredDevice[]>("scan_devices"),
  connectDevice: (profileId?: string) =>
    invoke<DeviceSnapshot>("connect_device", { profileId: profileId ?? null }),
  disconnectDevice: () => invoke<void>("disconnect_device"),
  getDeviceSnapshot: () => invoke<DeviceSnapshot | null>("get_device_snapshot"),
  refreshDevice: () => invoke<DeviceSnapshot>("refresh_device"),
  softResetUsbDevice: () => invoke<DeviceSnapshot>("soft_reset_usb_device"),

  setVolume: (level: number) => invoke<number>("set_volume", { level }),
  setInputSource: (sourceId: number) => invoke<void>("set_input_source", { sourceId }),
  setEqMode: (modeId: number) => invoke<void>("set_eq_mode", { modeId }),
  setEqBand: (bandIndex: number, freqHz: number, gainDb: number) =>
    invoke<void>("set_eq_band", { bandIndex, freqHz, gainDb }),
  applyEqBands: (bands: EqBand[]) => invoke<void>("apply_eq_bands", { bands }),
  setLighting: (
    mode: number,
    r: number,
    g: number,
    b: number,
    brightness: number,
    speed: number
  ) => invoke<void>("set_lighting", { mode, r, g, b, brightness, speed }),
  setChannelSwap: (optionId: number) => invoke<void>("set_channel_swap", { optionId }),
  setPromptTone: (enabled: boolean) => invoke<void>("set_prompt_tone", { enabled }),
  setTimedShutdown: (minutes: number) => invoke<void>("set_timed_shutdown", { minutes }),

  getAppConfig: () => invoke<AppConfig>("get_app_config"),
  getServiceStatus: () => invoke<ServiceRuntimeStatus>("get_service_status"),
  updateFeatureToggles: (toggles: FeatureToggles) =>
    invoke<[FeatureToggles, ServiceRuntimeStatus]>("update_feature_toggles", { toggles }),
  saveEqPresets: (presets: SavedEqPreset[]) =>
    invoke<SavedEqPreset[]>("save_eq_presets", { presets }),
  updateMusicRhythmConfig: (rhythm: MusicRhythmConfig) =>
    invoke<void>("update_music_rhythm_config", { rhythm }),
  updateAmbilightConfig: (ambilight: AmbilightConfig) =>
    invoke<void>("update_ambilight_config", { ambilight }),
  updateMediaColorConfig: (mediaColor: MediaColorConfig) =>
    invoke<void>("update_media_color_config", { mediaColor }),
  listMediaSessions: () => invoke<MediaSessionInfo[]>("list_media_sessions"),
  updateLoudnessConfig: (loudness: LoudnessConfig) =>
    invoke<void>("update_loudness_config", { loudness }),
  saveAutoRules: (rules: AutoProfileRule[]) =>
    invoke<AutoProfileRule[]>("save_auto_rules", { rules }),

  getApoStatus: () => invoke<ApoStatus>("get_apo_status"),
  hookApo: () => invoke<ApoStatus>("hook_apo"),
  openApoDownload: () => invoke<void>("open_apo_download"),
  updateDspConfig: (dsp: DspConfig) => invoke<string>("update_dsp_config", { dsp }),
  previewDspConfig: (dsp: DspConfig) => invoke<string>("preview_dsp_config", { dsp }),

  onServiceStatus: (cb: (status: ServiceRuntimeStatus) => void): Promise<UnlistenFn> =>
    listen<ServiceRuntimeStatus>("service-status", (e) => cb(e.payload)),
  onDeviceStateChanged: (cb: (snap: DeviceSnapshot | null) => void): Promise<UnlistenFn> =>
    listen<DeviceSnapshot | null>("device-state-changed", (e) => cb(e.payload)),
  onRhythmTelemetry: (cb: (t: RhythmTelemetry) => void): Promise<UnlistenFn> =>
    listen<RhythmTelemetry>("rhythm-telemetry", (e) => cb(e.payload)),
  onAmbilightTelemetry: (cb: (t: AmbilightTelemetry) => void): Promise<UnlistenFn> =>
    listen<AmbilightTelemetry>("ambilight-telemetry", (e) => cb(e.payload)),
  onMediaColorTelemetry: (cb: (t: MediaColorTelemetry) => void): Promise<UnlistenFn> =>
    listen<MediaColorTelemetry>("media-color-telemetry", (e) => cb(e.payload)),
  onLoudnessTelemetry: (cb: (t: LoudnessTelemetry) => void): Promise<UnlistenFn> =>
    listen<LoudnessTelemetry>("loudness-telemetry", (e) => cb(e.payload)),
  onAutoProfileSwitched: (cb: (ev: AutoProfileEvent) => void): Promise<UnlistenFn> =>
    listen<AutoProfileEvent>("auto-profile-switched", (e) => cb(e.payload)),
};

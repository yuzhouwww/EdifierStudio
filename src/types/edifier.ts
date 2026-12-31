export interface InputOption {
  id: number;
  key: string;
  label: string;
  description: string;
}

export interface EqPresetOption {
  id: number;
  key: string;
  label: string;
  description: string;
}

export interface LightModeOption {
  id: number;
  key: string;
  label: string;
  supports_color: boolean;
  supports_brightness: boolean;
  supports_speed: boolean;
  default_rgb: [number, number, number];
}

export interface ChannelOption {
  id: number;
  label: string;
}

export interface DeviceCapabilities {
  volume: { supported: boolean; max: number; query_cmd: number; set_cmd: number };
  input_sources: { supported: boolean; table_id: number; options: InputOption[] };
  eq: {
    supported: boolean;
    presets: EqPresetOption[];
    band_count: number;
    custom_frequency: boolean;
    min_freq_hz: number;
    max_freq_hz: number;
    min_gain_db: number;
    max_gain_db: number;
    gain_offset: number;
    default_freqs_hz: number[];
  };
  lighting: {
    supported: boolean;
    profile_id: number;
    realtime_rgb_mode: number;
    max_brightness: number;
    min_speed: number;
    max_speed: number;
    modes: LightModeOption[];
  };
  channel_swap: { supported: boolean; options: ChannelOption[] };
  prompt_tone: { supported: boolean; label: string };
  timed_shutdown: { supported: boolean };
  auto_power_off: { supported: boolean };
  sub_out: boolean;
  pixel_screen: boolean;
}

export interface AcousticProfile {
  driver_size_inch: number;
  rated_power_rms_w: number;
  low_freq_limit_hz: number;
  recommended_highpass_hz: number;
  desk_bounce_freq_hz: number;
  wall_boundary_freq_hz: number;
  vocal_clarity_freq_hz: number;
  air_shelf_freq_hz: number;
  windows_endpoint_hint: string;
}

export interface DeviceProfile {
  id: string;
  name: string;
  series: string;
  verified: boolean;
  transport: {
    kind: "usb_hid" | "ble_gatt";
    vid?: number;
    pid?: number;
    usage_page?: number;
    ble_service_uuid?: string;
  };
  capabilities: DeviceCapabilities;
  acoustic_profile: AcousticProfile;
}

export interface DiscoveredDevice {
  profile_id: string;
  name: string;
  series: string;
  transport_kind: string;
  path: string;
  vid?: number;
  pid?: number;
  verified: boolean;
}

export interface EqBand {
  index: number;
  freq_hz: number;
  gain_db: number;
}

export interface LightModeState {
  mode_id: number;
  rgb: [number, number, number];
  brightness: number;
  speed: number;
}

export interface LightingState {
  active_mode: number;
  modes: LightModeState[];
}

export interface DeviceSnapshot {
  connected: boolean;
  profile: DeviceProfile;
  transport_name: string;
  device_name: string;
  firmware_version: string;
  mac_address: string;
  volume: number;
  volume_max: number;
  input_source: number;
  eq_mode: number;
  eq_bands: EqBand[];
  eq_diy_name: string;
  lighting: LightingState;
  channel_mode: number;
  prompt_tone_enabled: boolean;
  timed_shutdown_raw: number;
  auto_power_off_raw: number;
}

export interface FeatureToggles {
  auto_reconnect: boolean;
  keep_alive_heartbeat: boolean;
  auto_flat_eq_on_dsp: boolean;
  pc_dsp_enabled: boolean;
  dynamic_loudness: boolean;
  music_rhythm: boolean;
  ambilight: boolean;
  media_color: boolean;
  auto_profile: boolean;
  minimize_to_tray: boolean;
  autostart: boolean;
  global_shortcuts: boolean;
}

export interface ServiceRuntimeStatus {
  connection_guard_running: boolean;
  music_rhythm_running: boolean;
  ambilight_running: boolean;
  media_color_running: boolean;
  dynamic_loudness_running: boolean;
  auto_profile_running: boolean;
}

export interface SavedEqPreset {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  bands: EqBand[];
}

export interface PeqFilter {
  id: string;
  enabled: boolean;
  filter_type: "PK" | "LSC" | "HSC" | "HPQ" | "LPQ";
  freq_hz: number;
  gain_db: number;
  q: number;
}

export interface DesktopCorrectionConfig {
  enabled: boolean;
  wall_distance: "close" | "medium" | "far";
  desk_placement: "flat_desk" | "angled_stand" | "isolated_tall";
  desk_material: "wood" | "glass_metal" | "desk_mat";
  highpass_protection: boolean;
  highpass_hz: number;
}

export interface DspConfig {
  target_endpoint: string;
  preamp_db: number;
  auto_preamp: boolean;
  desktop_correction: DesktopCorrectionConfig;
  virtual_bass: boolean;
  virtual_bass_amount: number;
  stereo_widener: boolean;
  stereo_width: number;
  vocal_clarity: boolean;
  late_night_mode: boolean;
  peq_enabled: boolean;
  peq_bands: PeqFilter[];
}

export interface MusicRhythmConfig {
  palette: "cyber" | "vinyl" | "aurora" | "ember";
  sensitivity: number;
  brightness: number;
  fps: number;
}

export interface AmbilightConfig {
  region: "edges" | "full" | "bottom";
  smoothing: number;
  saturation_boost: number;
  brightness: number;
  fps: number;
}

export interface MediaColorConfig {
  target_app: string;
  saturation_boost: number;
  brightness: number;
}

export interface MediaSessionInfo {
  app_id: string;
  display_name: string;
  status: string;
  title: string;
  artist: string;
  has_thumbnail: boolean;
}

export interface LoudnessConfig {
  strength: number;
  reference_volume: number;
}

export interface AutoProfileRule {
  id: string;
  label: string;
  process_name: string;
  enabled: boolean;
  eq_preset_id: string | null;
  eq_mode_id: number | null;
  light_mode: number | null;
  light_rgb: [number, number, number] | null;
}

export interface AppConfig {
  toggles: FeatureToggles;
  eq_presets: SavedEqPreset[];
  dsp: DspConfig;
  music_rhythm: MusicRhythmConfig;
  ambilight: AmbilightConfig;
  media_color: MediaColorConfig;
  loudness: LoudnessConfig;
  auto_rules: AutoProfileRule[];
  custom_swatches: [number, number, number][];
}

export interface ApoStatus {
  installed: boolean;
  config_dir: string | null;
  hooked: boolean;
  writable: boolean;
  active_filter_count: number;
  message: string;
}

export interface RhythmTelemetry {
  rgb: [number, number, number];
  energy: number;
  bands: number[];
  status?: string;
  color_source?: string;
}

export interface AmbilightTelemetry {
  rgb: [number, number, number];
  active?: boolean;
  /** Platform hint, e.g. macOS Screen Recording permission missing */
  status?: string | null;
}

export interface PlatformInfo {
  os: string;
  supports_pc_dsp: boolean;
  supports_music_rhythm: boolean;
  supports_ambilight: boolean;
  supports_media_color: boolean;
  supports_usb_restart: boolean;
}

export const DEFAULT_PLATFORM_INFO: PlatformInfo = {
  os: "windows",
  supports_pc_dsp: true,
  supports_music_rhythm: true,
  supports_ambilight: true,
  supports_media_color: true,
  supports_usb_restart: true,
};

/** True on macOS (used for immediate title bar layout before the backend platform info arrives). */
export const IS_MAC_UA =
  typeof navigator !== "undefined" && /Mac/i.test(navigator.userAgent);

export interface MediaColorTelemetry {
  primary_rgb: [number, number, number];
  accent_rgb: [number, number, number];
  has_color: boolean;
  playing: boolean;
  app_id: string;
  title: string;
  artist: string;
  status: string;
}

export interface LoudnessTelemetry {
  volume_percent: number;
  bass_boost_db: number;
  treble_boost_db: number;
}

export interface AutoProfileEvent {
  process_name: string;
  matched_rule_id: string | null;
  matched_rule_label: string | null;
}

export type NavTab = "dashboard" | "eq" | "lighting" | "dsp" | "automation" | "settings";

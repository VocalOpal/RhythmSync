//! On-demand local hardware & Windows latency-stack inspection, plus explicit-Apply
//! `quaver.cfg` updates (always saving a timestamped backup first). Makes zero internet requests.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckItem {
    pub category: String,
    pub status: String, // "good" | "warn" | "info"
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuaverConfigSummary {
    pub global_audio_offset: Option<i64>,
    pub visual_offset: Option<i64>,
    pub scroll_speed_4k: Option<i64>,
    pub scroll_speed_7k: Option<i64>,
    pub skin: Option<String>,
    pub background_brightness: Option<i64>,
    pub volume_effect: Option<i64>,
    pub volume_global: Option<i64>,
    pub fps_limiter_type: Option<String>,
    pub custom_fps_limit: Option<i64>,
    pub smooth_audio_timing: Option<bool>,
    pub fullscreen: Option<bool>,
    pub device_period_ms: Option<i64>,
    pub device_buffer_mult: Option<i64>,
    pub audio_output_device: Option<String>,
    pub keys_4k: Vec<String>,
    pub keys_7k: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    pub cpu: String,
    pub gpu: String,
    pub power_plan: String,
    pub usb_selective_suspend: Option<bool>,
    pub monitor_name: String,
    pub resolution: String,
    pub refresh_hz: Option<i64>,
    pub max_refresh_hz: Option<i64>,
    pub display_connection: String,
    pub game_mode: Option<bool>,
    pub hags_enabled: Option<bool>,
    pub game_dvr_enabled: Option<bool>,
    pub windowed_optimizations: Option<bool>,
    pub default_audio_output: String,
    pub audio_sample_rate_hz: Option<i64>,
    pub audio_bits: Option<i64>,
    pub audio_enhancements_off: Option<bool>,
    pub default_audio_input: String,
    pub keyboard_name: String,
    pub keyboard_polling_hint_hz: Option<i64>,
    pub filter_keys_on: Option<bool>,
    pub keyboard_delay: Option<i64>,
    pub quaver: Option<QuaverConfigSummary>,
    pub checks: Vec<CheckItem>,
}

pub fn read_quaver_config(dir: &Path) -> Option<QuaverConfigSummary> {
    let cfg = std::fs::read_to_string(dir.join("quaver.cfg")).ok()?;
    let get = |k: &str| -> Option<String> {
        cfg.lines().find_map(|l| {
            let (a, b) = l.split_once('=')?;
            (a.trim() == k).then(|| b.trim().to_string())
        })
    };
    let get_i = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok()).map(|v| v.round() as i64);
    let get_b = |k: &str| get(k).map(|v| v.eq_ignore_ascii_case("true"));
    let keys = |prefix: &str, count: usize| -> Vec<String> {
        (1..=count).filter_map(|i| get(&format!("{prefix}{i}")).filter(|s| !s.is_empty() && s != "None")).collect()
    };
    Some(QuaverConfigSummary {
        global_audio_offset: get_i("GlobalAudioOffset"),
        visual_offset: get_i("VisualOffset"),
        scroll_speed_4k: get_i("ScrollSpeed4K"),
        scroll_speed_7k: get_i("ScrollSpeed7K"),
        skin: get("Skin").filter(|s| !s.is_empty()),
        background_brightness: get_i("BackgroundBrightness"),
        volume_effect: get_i("VolumeEffect"),
        volume_global: get_i("VolumeGlobal"),
        fps_limiter_type: get("FpsLimiterType"),
        custom_fps_limit: get_i("CustomFpsLimit"),
        smooth_audio_timing: get_b("SmoothAudioTimingGameplay"),
        fullscreen: get_b("WindowFullScreen"),
        device_period_ms: get_i("DevicePeriod"),
        device_buffer_mult: get_i("DeviceBufferLengthMultiplier"),
        audio_output_device: get("AudioOutputDevice").filter(|s| !s.is_empty()),
        keys_4k: keys("KeyMania4K", 4),
        keys_7k: keys("KeyMania7K", 7),
    })
}

/// Safely update specific keys in `quaver.cfg`, saving a timestamped backup first.
pub fn write_quaver_cfg_keys(dir: &Path, backup_dir: &Path, updates: &[(&str, String)]) -> Result<String, String> {
    let cfg_path = dir.join("quaver.cfg");
    let raw = std::fs::read_to_string(&cfg_path).map_err(|e| format!("Could not read quaver.cfg: {e}"))?;
    std::fs::create_dir_all(backup_dir).map_err(|e| format!("Could not create backup folder: {e}"))?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let backup_path = backup_dir.join(format!("quaver-{ts}.cfg"));
    std::fs::write(&backup_path, &raw).map_err(|e| format!("Could not write backup: {e}"))?;

    let crlf = raw.contains("\r\n");
    let sep = if crlf { "\r\n" } else { "\n" };
    let mut seen = vec![false; updates.len()];
    let mut lines: Vec<String> = raw
        .lines()
        .map(|line| {
            if let Some((k, _)) = line.split_once('=') {
                let kt = k.trim();
                for (i, (uk, uv)) in updates.iter().enumerate() {
                    if kt == *uk {
                        seen[i] = true;
                        return format!("{uk} = {uv}");
                    }
                }
            }
            line.to_string()
        })
        .collect();
    for (i, (uk, uv)) in updates.iter().enumerate() {
        if !seen[i] {
            lines.push(format!("{uk} = {uv}"));
        }
    }
    let mut out = lines.join(sep);
    if raw.ends_with('\n') {
        out.push_str(sep);
    }
    // Write to a sibling temp file first and swap so a partial write can never corrupt quaver.cfg.
    let tmp_path = dir.join(format!("quaver.cfg.rhythmsync-{ts}.tmp"));
    std::fs::write(&tmp_path, out).map_err(|e| format!("Could not write temporary quaver.cfg: {e}"))?;
    if let Err(rename_err) = std::fs::rename(&tmp_path, &cfg_path) {
        // Windows `rename` can fail if destination exists in some environments; fall back to copy + remove.
        std::fs::copy(&tmp_path, &cfg_path)
            .map_err(|e| format!("Could not update quaver.cfg ({rename_err}; fallback: {e})"))?;
        let _ = std::fs::remove_file(&tmp_path);
    }
    Ok(backup_path.to_string_lossy().into())
}

/// Short readable key label (e.g. `NumPad2` -> `Num2`).
pub fn short_key_label(k: &str) -> String {
    match k.trim() {
        s if s.starts_with("NumPad") => format!("Num{}", &s[6..]),
        "OemComma" => ",".into(),
        "OemPeriod" => ".".into(),
        "OemSemicolon" => ";".into(),
        "OemQuotes" => "'".into(),
        "Space" => "Spc".into(),
        s => s.to_string(),
    }
}

/// Parse a user-entered `key_layout` string (e.g. `4K: Z X NumPad2 NumPad3` or `D F J K`).
pub fn parse_key_layout(layout: &str, key_count: usize) -> Option<Vec<String>> {
    let cleaned = layout
        .split(['|', '\n'])
        .find(|part| part.to_ascii_lowercase().contains(&format!("{key_count}k")))
        .unwrap_or(layout);
    let after_colon = cleaned.split_once(':').map(|(_, r)| r).unwrap_or(cleaned);
    let tokens: Vec<String> = after_colon
        .split(|c: char| c.is_whitespace() || c == ',' || c == '/')
        .filter(|s| !s.is_empty())
        .map(short_key_label)
        .collect();
    (tokens.len() == key_count).then_some(tokens)
}

#[cfg(windows)]
fn probe_windows_json() -> Option<serde_json::Value> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$gpuObj = Get-CimInstance Win32_VideoController | Select-Object -First 1
$gpu = $gpuObj.Name
$res = if ($gpuObj.CurrentHorizontalResolution) { "$($gpuObj.CurrentHorizontalResolution)x$($gpuObj.CurrentVerticalResolution)" } else { "" }
$hz = $gpuObj.CurrentRefreshRate
$maxHz = $gpuObj.MaxRefreshRate
$mon = Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorID | Select-Object -First 1
$monName = if ($mon) { (($mon.UserFriendlyName | Where-Object { $_ -ne 0 } | ForEach-Object { [char]$_ }) -join '').Trim() } else { "" }
$conn = (Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorConnectionParams | Select-Object -First 1).VideoOutputTechnology
$connName = switch ($conn) { 5 { 'HDMI' } 10 { 'DisplayPort' } 11 { 'Embedded DisplayPort' } 4 { 'DVI' } default { 'Unknown' } }
$schemeLine = (powercfg /getactivescheme) -join ' '
$powerPlan = if ($schemeLine -match '\(([^)]+)\)') { $Matches[1] } else { '' }
$usbOut = (powercfg /query SCHEME_CURRENT 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226) -join "`n"
$usbSuspend = if ($usbOut -match 'Current AC Power Setting Index:\s*0x([0-9a-fA-F]+)') { [Convert]::ToInt32($Matches[1], 16) -ne 0 } else { $null }
$gm = (Get-ItemProperty 'HKCU:\Software\Microsoft\GameBar').AutoGameModeEnabled
$gmOn = if ($null -ne $gm) { $gm -eq 1 } else { $true }
$hags = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\GraphicsDrivers').HwSchMode
$hagsOn = if ($null -ne $hags) { $hags -eq 2 } else { $null }
$dvr = (Get-ItemProperty 'HKCU:\System\GameConfigStore').GameDVR_Enabled
$dvrOn = if ($null -ne $dvr) { $dvr -eq 1 } else { $null }
$dx = (Get-ItemProperty 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences').DirectXUserGlobalSettings
$winOpt = if ($dx -match 'SwapEffectUpgradeEnable=1') { $true } elseif ($dx -match 'SwapEffectUpgradeEnable=0') { $false } else { $null }
$kbdDelay = (Get-ItemProperty 'HKCU:\Control Panel\Keyboard').KeyboardDelay
$fkFlags = (Get-ItemProperty 'HKCU:\Control Panel\Accessibility\Keyboard Response').Flags
$fkOn = if ($null -ne $fkFlags) { ([int]$fkFlags -band 1) -ne 0 } else { $false }
$kbds = @(Get-CimInstance Win32_Keyboard | Select-Object -ExpandProperty PNPDeviceID)
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice { int A(ref Guid g, int c, IntPtr p, out IntPtr i); int B(int a, out IntPtr s); int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id); int D(out int st); }
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator { int A(int d, int s, out IntPtr p); int GetDefaultAudioEndpoint(int d, int r, out IMMDevice e); }
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
public class RsAudioProbe {
  public static string[] DefaultIds() {
    var en = (IMMDeviceEnumerator)new MMDeviceEnumerator();
    string rId = "", cId = ""; IMMDevice d;
    if (en.GetDefaultAudioEndpoint(0, 0, out d) == 0) d.GetId(out rId);
    if (en.GetDefaultAudioEndpoint(1, 0, out d) == 0) d.GetId(out cId);
    return new string[] { rId, cId };
  }
}
"@
$ids = [RsAudioProbe]::DefaultIds()
$rGuid = if ($ids[0] -match '(\{[0-9a-fA-F-]+\})$') { $Matches[1] } else { '' }
$cGuid = if ($ids[1] -match '(\{[0-9a-fA-F-]+\})$') { $Matches[1] } else { '' }
$rProps = if ($rGuid) { Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\$rGuid\Properties" } else { $null }
$rFx = if ($rGuid) { Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\$rGuid\FxProperties" } else { $null }
$cProps = if ($cGuid) { Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture\$cGuid\Properties" } else { $null }
$audioOut = if ($rProps) { "$($rProps.'{a45c254e-df1c-4efd-8020-67d146a850e0},2') ($($rProps.'{b3f8fa53-0004-438e-9003-51a46e139bfc},6'))" } else { "" }
$audioIn = if ($cProps) { "$($cProps.'{a45c254e-df1c-4efd-8020-67d146a850e0},2') ($($cProps.'{b3f8fa53-0004-438e-9003-51a46e139bfc},6'))" } else { "" }
$fmt = $rProps.'{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0'
$sr = if ($fmt -and $fmt.Length -ge 16) { [BitConverter]::ToInt32($fmt, 12) } else { $null }
$bits = if ($fmt -and $fmt.Length -ge 24) { [BitConverter]::ToInt16($fmt, 22) } else { $null }
$disFx = if ($rFx) { $rFx.'{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5' } else { $null }
$fxOff = if ($null -ne $disFx) { [int]$disFx -ne 0 } else { $null }
[pscustomobject]@{
  cpu=$cpu; gpu=$gpu; power_plan=$powerPlan; usb_selective_suspend=$usbSuspend;
  monitor_name=$monName; resolution=$res; refresh_hz=$hz; max_refresh_hz=$maxHz; display_connection=$connName;
  game_mode=$gmOn; hags_enabled=$hagsOn; game_dvr_enabled=$dvrOn; windowed_optimizations=$winOpt;
  default_audio_output=$audioOut; audio_sample_rate_hz=$sr; audio_bits=$bits; audio_enhancements_off=$fxOff;
  default_audio_input=$audioIn; keyboard_ids=$kbds; filter_keys_on=$fkOn; keyboard_delay=if($null -ne $kbdDelay){[int]$kbdDelay}else{$null}
} | ConvertTo-Json -Compress
"#;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().rev().find(|l| l.trim_start().starts_with('{'))?;
    serde_json::from_str(line).ok()
}

#[cfg(not(windows))]
fn probe_windows_json() -> Option<serde_json::Value> {
    None
}

/// Identify keyboard vendor from USB VID (polling rate cannot be read reliably via WMI, so it is left unset).
fn identify_keyboard(ids: &[String]) -> (String, Option<i64>) {
    for id in ids {
        let u = id.to_ascii_uppercase();
        if u.contains("VID_31E3") {
            return ("Wooting Hall-Effect Keyboard".into(), None);
        }
        if u.contains("VID_1B1C") {
            return ("Corsair USB Keyboard".into(), None);
        }
        if u.contains("VID_1532") {
            return ("Razer USB Keyboard".into(), None);
        }
        if u.contains("VID_1038") {
            return ("SteelSeries USB Keyboard".into(), None);
        }
        if u.contains("VID_046D") {
            return ("Logitech USB Keyboard".into(), None);
        }
    }
    if ids.is_empty() {
        ("Unknown keyboard".into(), None)
    } else {
        ("HID USB Keyboard".into(), None)
    }
}

/// Evaluate Quaver's `FpsLimiterType` and `CustomFpsLimit` against Quaver's real semantics:
/// `Limited` caps at 240 FPS, `Vsync`/`WaylandVsync` tie frames to monitor refresh, `Custom` uses `CustomFpsLimit`.
pub fn evaluate_quaver_fps_check(fps_limiter_type: Option<&str>, custom_fps_limit: Option<i64>) -> Option<CheckItem> {
    match (fps_limiter_type, custom_fps_limit) {
        (Some("Unlimited"), _) => Some(CheckItem {
            category: "Quaver".into(),
            status: "good".into(),
            title: "Quaver FPS limiter: Unlimited".into(),
            detail: "Uncapped frame rate keeps input-to-judgement polling tight.".into(),
        }),
        (Some("Limited"), _) => Some(CheckItem {
            category: "Quaver".into(),
            status: "warn".into(),
            title: "Quaver FPS limiter is set to Limited (240 FPS · ~4.2 ms step)".into(),
            detail: "Quaver's Limited mode caps gameplay at 240 FPS. Switching to Custom 1000 FPS (or Unlimited) lowers input-to-judgement quantization.".into(),
        }),
        (Some("Vsync") | Some("WaylandVsync"), _) => Some(CheckItem {
            category: "Quaver".into(),
            status: "warn".into(),
            title: "Quaver FPS limiter is set to V-Sync".into(),
            detail: "V-Sync synchronises frames to your display refresh rate and typically adds 1–2 frames of input buffering. Switch to Custom 1000 FPS or Unlimited for rhythm play.".into(),
        }),
        (Some("Custom"), Some(fps)) if fps >= 500 => Some(CheckItem {
            category: "Quaver".into(),
            status: "good".into(),
            title: format!("Quaver FPS limit: {fps} FPS ({:.2} ms frame step)", 1000.0 / fps as f64),
            detail: "Matches high-rate USB keyboard polling without unnecessary GPU saturation.".into(),
        }),
        (Some("Custom"), Some(fps)) if fps > 300 => Some(CheckItem {
            category: "Quaver".into(),
            status: "info".into(),
            title: format!("Quaver FPS limit: {fps} FPS ({:.2} ms frame step)", 1000.0 / fps as f64),
            detail: "Reasonably responsive; raising to Custom 1000 FPS (or Unlimited) further reduces frame quantization.".into(),
        }),
        (Some("Custom"), Some(fps)) if fps > 0 => Some(CheckItem {
            category: "Quaver".into(),
            status: "warn".into(),
            title: format!("Quaver FPS limit is {fps} FPS (~{:.1} ms frame step)", 1000.0 / fps as f64),
            detail: "Raising Quaver's FPS limiter to Custom 1000 FPS (or Unlimited) matches a 1000 Hz keyboard's 1 ms polling rate and cuts input-to-judgement quantization.".into(),
        }),
        _ => None,
    }
}

pub fn inspect_system(quaver_dir: Option<&Path>) -> SystemSnapshot {
    let q = quaver_dir.and_then(read_quaver_config);
    let raw = probe_windows_json().unwrap_or(serde_json::Value::Null);
    let s = |k: &str| raw[k].as_str().unwrap_or("").trim().to_string();
    let b = |k: &str| raw[k].as_bool();
    let i = |k: &str| raw[k].as_i64();
    let kbd_ids: Vec<String> = raw["keyboard_ids"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let (keyboard_name, keyboard_polling_hint_hz) = identify_keyboard(&kbd_ids);

    let monitor_name = s("monitor_name");
    let display_connection = s("display_connection");
    let refresh_hz = i("refresh_hz");
    let max_refresh_hz = i("max_refresh_hz");
    let audio_enhancements_off = b("audio_enhancements_off");
    let usb_selective_suspend = b("usb_selective_suspend");
    let game_mode = b("game_mode");
    let game_dvr_enabled = b("game_dvr_enabled");
    let windowed_optimizations = b("windowed_optimizations");
    let filter_keys_on = b("filter_keys_on");

    let mut checks = Vec::new();

    if let (Some(hz), Some(max_hz)) = (refresh_hz, max_refresh_hz) {
        if max_hz > hz + 5 {
            checks.push(CheckItem {
                category: "Monitor".into(),
                status: "warn".into(),
                title: format!(
                    "{} running at {hz} Hz (panel supports {max_hz} Hz)",
                    if monitor_name.is_empty() { "Display" } else { &monitor_name }
                ),
                detail: if display_connection == "HDMI" {
                    format!("Currently connected over HDMI at {hz} Hz. Switch to DisplayPort (or check Windows Display → Advanced display) to unlock {max_hz} Hz and lower visual frame jitter.")
                } else {
                    format!("Open Windows Settings → System → Display → Advanced display and raise the refresh rate to {max_hz} Hz for cleaner note motion.")
                },
            });
        } else {
            checks.push(CheckItem {
                category: "Monitor".into(),
                status: if hz >= 144 { "good".into() } else { "info".into() },
                title: format!("Running at {hz} Hz ({display_connection})"),
                detail: if hz >= 144 {
                    "High refresh rate lowers visual frame-time jitter and motion blur on fast scroll speeds.".into()
                } else {
                    "Standard refresh rate; if your panel supports higher Hz, check Windows Advanced Display settings.".into()
                },
            });
        }
    } else if let Some(hz) = refresh_hz {
        checks.push(CheckItem {
            category: "Monitor".into(),
            status: if hz >= 144 { "good".into() } else { "info".into() },
            title: format!("Running at {hz} Hz ({display_connection})"),
            detail: "High refresh rate lowers visual frame-time jitter.".into(),
        });
    }

    if audio_enhancements_off == Some(false) {
        checks.push(CheckItem {
            category: "Audio".into(),
            status: "warn".into(),
            title: "Windows Audio Enhancements are enabled".into(),
            detail: "Audio processing objects (APOs) are enabled on your default playback device. Open Windows Settings → System → Sound → your output device → set Audio enhancements to Off for lower, steadier shared-mode latency.".into(),
        });
    } else if audio_enhancements_off == Some(true) {
        checks.push(CheckItem {
            category: "Audio".into(),
            status: "good".into(),
            title: "Windows Audio Enhancements are Off".into(),
            detail: "Clean playback path with no extra shared-mode DSP buffer.".into(),
        });
    }

    if usb_selective_suspend == Some(true) {
        checks.push(CheckItem {
            category: "Input".into(),
            status: "warn".into(),
            title: "USB Selective Suspend is enabled".into(),
            detail: "Disable USB Selective Suspend in Power Options so your USB keyboard and audio interface never enter brief power-saving wake delays.".into(),
        });
    } else if usb_selective_suspend == Some(false) {
        checks.push(CheckItem {
            category: "Input".into(),
            status: "good".into(),
            title: "USB Selective Suspend is disabled".into(),
            detail: "USB keyboard and audio stay continuously awake.".into(),
        });
    }

    let win_opt_off = windowed_optimizations == Some(false);
    let any_win_warn = game_mode == Some(false) || game_dvr_enabled == Some(true) || win_opt_off;
    if any_win_warn {
        checks.push(CheckItem {
            category: "Windows".into(),
            status: "warn".into(),
            title: "Windows gaming responsiveness settings can be tightened".into(),
            detail: format!(
                "Game Mode: {}, GameDVR: {}, Windowed Optimizations: {}.",
                match game_mode { Some(true) => "ON", Some(false) => "OFF", None => "Default" },
                match game_dvr_enabled { Some(true) => "ON", Some(false) => "OFF", None => "Default" },
                match windowed_optimizations { Some(true) => "ON", Some(false) => "OFF", None => "Default" },
            ),
        });
    } else if game_mode == Some(true) && (game_dvr_enabled == Some(false) || game_dvr_enabled.is_none()) {
        checks.push(CheckItem {
            category: "Windows".into(),
            status: "good".into(),
            title: "Low-latency Windows gaming pipeline active".into(),
            detail: "Game Mode ON and GameDVR OFF.".into(),
        });
    }

    if filter_keys_on == Some(true) {
        checks.push(CheckItem {
            category: "Keyboard".into(),
            status: "warn".into(),
            title: "Windows Filter Keys is ON".into(),
            detail: "Turn Filter Keys off in Accessibility → Keyboard — it adds deliberate debounce delay to rapid keystrokes.".into(),
        });
    }

    if let Some(ref qc) = q {
        if let Some(fps_check) = evaluate_quaver_fps_check(qc.fps_limiter_type.as_deref(), qc.custom_fps_limit) {
            checks.push(fps_check);
        }
        let high_fps = qc.fps_limiter_type.as_deref() == Some("Unlimited")
            || (qc.fps_limiter_type.as_deref() == Some("Custom") && qc.custom_fps_limit.is_some_and(|f| f >= 500));
        let buf_desc = match (qc.device_period_ms, qc.device_buffer_mult) {
            (Some(p), Some(m)) => format!("~{} ms", p * m),
            _ => "5–10 ms".into(),
        };
        if qc.smooth_audio_timing == Some(true) {
            checks.push(CheckItem {
                category: "Quaver".into(),
                status: "good".into(),
                title: "Quaver Smooth Audio/Frame Timing is ON".into(),
                detail: "Gameplay timing advances every rendered frame (with periodic BASS resync) instead of waiting on discrete BASS audio buffer steps.".into(),
            });
        } else {
            checks.push(CheckItem {
                category: "Quaver".into(),
                status: if high_fps { "warn".into() } else { "info".into() },
                title: "Quaver Smooth Audio/Frame Timing is OFF (BASS audio-clock stepping)".into(),
                detail: format!(
                    "Quaver defaults SmoothAudioTimingGameplay to False: GameplayAudioTiming reads BASS's ChannelGetPosition directly, which steps in discrete audio buffer chunks ({buf_desc}) even at 1000 FPS. Turn on Settings → Advanced → Audio → Use Smooth Audio/Frame Timing During Gameplay to timestamp hits per frame."
                ),
            });
        }
        if let (Some(p), Some(m)) = (qc.device_period_ms, qc.device_buffer_mult) {
            let buf_ms = p * m;
            checks.push(CheckItem {
                category: "Quaver".into(),
                status: if buf_ms <= 10 { "good".into() } else { "info".into() },
                title: format!("Quaver audio buffer: {buf_ms} ms ({p} ms × {m})"),
                detail: if buf_ms <= 10 {
                    "Tight BASS audio buffer; keep here unless you hear crackling.".into()
                } else {
                    "Consider lowering DevicePeriod / DeviceBufferLengthMultiplier if your CPU stays crackle-free.".into()
                },
            });
        }
    }

    SystemSnapshot {
        cpu: s("cpu"),
        gpu: s("gpu"),
        power_plan: s("power_plan"),
        usb_selective_suspend,
        monitor_name,
        resolution: s("resolution"),
        refresh_hz,
        max_refresh_hz,
        display_connection,
        game_mode,
        hags_enabled: b("hags_enabled"),
        game_dvr_enabled,
        windowed_optimizations,
        default_audio_output: s("default_audio_output"),
        audio_sample_rate_hz: i("audio_sample_rate_hz"),
        audio_bits: i("audio_bits"),
        audio_enhancements_off,
        default_audio_input: s("default_audio_input"),
        keyboard_name,
        keyboard_polling_hint_hz,
        filter_keys_on,
        keyboard_delay: i("keyboard_delay"),
        quaver: q,
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quaver_and_profile_key_layouts() {
        assert_eq!(parse_key_layout("4K: Z X NumPad2 NumPad3", 4).unwrap(), vec!["Z", "X", "Num2", "Num3"]);
        assert_eq!(parse_key_layout("4K: Z X NumPad2 NumPad3 | 7K: A S D Space NumPad4 NumPad5 NumPad6", 7).unwrap(), vec!["A", "S", "D", "Spc", "Num4", "Num5", "Num6"]);
        assert_eq!(parse_key_layout("D F J K", 4).unwrap(), vec!["D", "F", "J", "K"]);
        assert!(parse_key_layout("D F J", 4).is_none());
    }

    #[test]
    fn write_quaver_cfg_keys_creates_backup_and_preserves_lines() {
        let dir = std::env::temp_dir().join(format!("rhythmsync-cfg-test-{}", std::process::id()));
        let bak = dir.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        let orig = "GlobalAudioOffset = 41\r\nFpsLimiterType = Custom\r\nCustomFpsLimit = 179\r\nScrollSpeed4K = 293\r\n";
        std::fs::write(dir.join("quaver.cfg"), orig).unwrap();
        let bp = write_quaver_cfg_keys(&dir, &bak, &[("CustomFpsLimit", "1000".into()), ("GlobalAudioOffset", "35".into())]).unwrap();
        assert!(std::path::Path::new(&bp).is_file());
        assert_eq!(std::fs::read_to_string(&bp).unwrap(), orig);
        let updated = std::fs::read_to_string(dir.join("quaver.cfg")).unwrap();
        assert!(updated.contains("GlobalAudioOffset = 35\r\n"));
        assert!(updated.contains("CustomFpsLimit = 1000\r\n"));
        assert!(updated.contains("ScrollSpeed4K = 293\r\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evaluates_all_quaver_fps_limiter_modes() {
        assert_eq!(evaluate_quaver_fps_check(Some("Unlimited"), Some(120)).unwrap().status, "good");
        assert_eq!(evaluate_quaver_fps_check(Some("Limited"), Some(1000)).unwrap().status, "warn");
        assert_eq!(evaluate_quaver_fps_check(Some("Vsync"), Some(1000)).unwrap().status, "warn");
        assert_eq!(evaluate_quaver_fps_check(Some("Custom"), Some(360)).unwrap().status, "info");
        assert_eq!(evaluate_quaver_fps_check(Some("Custom"), Some(1000)).unwrap().status, "good");
        assert_eq!(evaluate_quaver_fps_check(Some("Custom"), Some(180)).unwrap().status, "warn");
    }
}

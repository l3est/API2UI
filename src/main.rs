#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use reqwest::header::{HeaderName, HeaderValue, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use unicode_bidi::BidiInfo;

const MAIN_WINDOW_TITLE: &str = "API2UI_Widget_Main";

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ============================================================================
// Configuration & Data Models
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum LayoutMode {
    Row,
    Column,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ItemStyle {
    Inline,
    Stacked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum TaskbarDockMode {
    Off,
    /// Pins onto the Windows 10/11 taskbar with automatic Z-order sync and fullscreen hiding.
    #[serde(alias = "Embedded", alias = "Overlay")]
    Taskbar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum TaskbarAnchor {
    BeforeTray,
    LeftEdge,
    CustomX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
enum HttpMethod {
    #[default]
    Get,
    Post,
}

impl HttpMethod {
    fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
enum AuthType {
    #[default]
    None,
    Bearer,
    Basic,
    ApiKeyHeader,
    ApiKeyQuery,
}

impl AuthType {
    fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Bearer => "Bearer Token",
            Self::Basic => "Basic Auth",
            Self::ApiKeyHeader => "API Key (Header)",
            Self::ApiKeyQuery => "API Key (Query Param)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
enum BodyContentType {
    #[default]
    Json,
    FormUrlEncoded,
    PlainText,
}

impl BodyContentType {
    fn label(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::FormUrlEncoded => "application/x-www-form-urlencoded",
            Self::PlainText => "text/plain",
        }
    }

    fn header_value(self) -> &'static str {
        match self {
            Self::Json => "application/json; charset=utf-8",
            Self::FormUrlEncoded => "application/x-www-form-urlencoded; charset=utf-8",
            Self::PlainText => "text/plain; charset=utf-8",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
struct ApiRequestSpec {
    url: String,
    method: HttpMethod,
    auth_type: AuthType,
    auth_key: String,
    auth_secret: String,
    body_type: BodyContentType,
    body: String,
    extra_headers: String,
}

impl Default for ApiRequestSpec {
    fn default() -> Self {
        Self {
            url: String::new(),
            method: HttpMethod::Get,
            auth_type: AuthType::None,
            auth_key: "X-API-Key".to_string(),
            auth_secret: String::new(),
            body_type: BodyContentType::Json,
            body: String::new(),
            extra_headers: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ApiField {
    id: u64,
    #[serde(flatten)]
    req: ApiRequestSpec,
    json_path: String,
    label: String,
    interval_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct AppConfig {
    fields: Vec<ApiField>,
    next_field_id: u64,

    // Layout & fit-content options
    layout_mode: LayoutMode,
    grid_columns: usize,
    item_style: ItemStyle,
    font_size: f32,
    custom_font_path: String,
    pad_x: f32,
    pad_y: f32,
    item_spacing: f32,
    rounding: f32,

    // Colors (unmultiplied sRGBA)
    bg_color: [u8; 4],
    border_color: [u8; 4],
    label_color: [u8; 4],
    text_color: [u8; 4],

    // Window behavior & persistence
    always_on_top: bool,
    pos_x: f32,
    pos_y: f32,
    run_at_startup: bool,

    // Windows 10/11 taskbar integration
    taskbar_mode: TaskbarDockMode,
    taskbar_anchor: TaskbarAnchor,
    taskbar_offset_x: i32,
    taskbar_offset_y: i32,
    taskbar_hide_fullscreen: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            fields: Vec::new(),
            next_field_id: 1,
            layout_mode: LayoutMode::Row,
            grid_columns: 2,
            item_style: ItemStyle::Inline,
            font_size: 13.0,
            custom_font_path: String::new(),
            pad_x: 10.0,
            pad_y: 6.0,
            item_spacing: 12.0,
            rounding: 8.0,
            bg_color: [22, 24, 30, 225],
            border_color: [70, 76, 92, 160],
            label_color: [155, 165, 185, 255],
            text_color: [240, 244, 252, 255],
            always_on_top: true,
            pos_x: 120.0,
            pos_y: 120.0,
            run_at_startup: false,
            taskbar_mode: TaskbarDockMode::Off,
            taskbar_anchor: TaskbarAnchor::BeforeTray,
            taskbar_offset_x: 0,
            taskbar_offset_y: 0,
            taskbar_hide_fullscreen: true,
        }
    }
}

impl AppConfig {
    fn config_path() -> PathBuf {
        if let Some(proj) = directories::ProjectDirs::from("com", "API2UI", "API2UI") {
            let dir = proj.config_dir();
            let _ = fs::create_dir_all(dir);
            return dir.join("config.json");
        }
        PathBuf::from("api2ui_config.json")
    }

    fn load() -> Self {
        let path = Self::config_path();
        let mut cfg = if let Ok(raw) = fs::read_to_string(&path) {
            serde_json::from_str::<Self>(&raw).unwrap_or_default()
        } else {
            Self::default()
        };
        let (x, y) = platform::clamp_to_virtual_screen(cfg.pos_x, cfg.pos_y);
        cfg.pos_x = x;
        cfg.pos_y = y;
        cfg
    }

    fn save(&self) {
        let path = Self::config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

// ============================================================================
// Unicode Fonts, UTF-8 Helpers & Arabic/Persian BiDi Shaping
// ============================================================================

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

fn configure_unicode_fonts(ctx: &egui::Context, custom_font_path: &str) -> Option<String> {
    let mut fonts = egui::FontDefinitions::default();
    let mut status_msg = None;

    let trimmed_custom = custom_font_path.trim();
    if !trimmed_custom.is_empty() {
        match fs::read(trimmed_custom) {
            Ok(bytes) => {
                let name = "user_custom_font".to_string();
                fonts
                    .font_data
                    .insert(name.clone(), egui::FontData::from_owned(bytes));
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .insert(0, name.clone());
                fonts
                    .families
                    .entry(egui::FontFamily::Monospace)
                    .or_default()
                    .insert(0, name);
                status_msg = Some(format!("Loaded custom font: {trimmed_custom}"));
            }
            Err(e) => {
                status_msg = Some(format!("Failed to load custom font: {e}"));
            }
        }
    }

    let candidates: &[(&str, &str)] = {
        #[cfg(target_os = "windows")]
        {
            &[
                ("sys_tahoma", r"C:\Windows\Fonts\tahoma.ttf"),
                ("sys_arial", r"C:\Windows\Fonts\arial.ttf"),
                ("sys_segoeui", r"C:\Windows\Fonts\segoeui.ttf"),
                ("sys_nirmala", r"C:\Windows\Fonts\Nirmala.ttf"),
                ("sys_malgun", r"C:\Windows\Fonts\malgun.ttf"),
                ("sys_leelaw", r"C:\Windows\Fonts\LeelawUI.ttf"),
                ("sys_seguisym", r"C:\Windows\Fonts\seguisym.ttf"),
                ("sys_seguiemj", r"C:\Windows\Fonts\seguiemj.ttf"),
            ]
        }
        #[cfg(target_os = "macos")]
        {
            &[
                ("sys_arial_uni", "/Library/Fonts/Arial Unicode.ttf"),
                ("sys_tahoma", "/System/Library/Fonts/Supplemental/Tahoma.ttf"),
                ("sys_arial", "/System/Library/Fonts/Supplemental/Arial.ttf"),
            ]
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            &[
                ("sys_dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
                ("sys_noto", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
                ("sys_noto_ar", "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf"),
                ("sys_free", "/usr/share/fonts/truetype/freefont/FreeSans.ttf"),
            ]
        }
    };

    for (name, path) in candidates {
        if Path::new(path).exists() {
            if let Ok(bytes) = fs::read(path) {
                fonts
                    .font_data
                    .insert((*name).to_string(), egui::FontData::from_owned(bytes));
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .push((*name).to_string());
                fonts
                    .families
                    .entry(egui::FontFamily::Monospace)
                    .or_default()
                    .push((*name).to_string());
            }
        }
    }

    ctx.set_fonts(fonts);
    status_msg
}

#[derive(Clone, Copy)]
struct ArabicForms {
    isolated: char,
    final_f: char,
    initial: Option<char>,
    medial: Option<char>,
}

fn arabic_forms(c: char) -> Option<ArabicForms> {
    let f = |iso, fin, ini, med| ArabicForms {
        isolated: iso,
        final_f: fin,
        initial: Some(ini),
        medial: Some(med),
    };
    let r = |iso, fin| ArabicForms {
        isolated: iso,
        final_f: fin,
        initial: None,
        medial: None,
    };

    match c {
        '\u{0621}' => Some(ArabicForms {
            isolated: '\u{FE80}',
            final_f: '\u{FE80}',
            initial: None,
            medial: None,
        }),
        '\u{0622}' => Some(r('\u{FE81}', '\u{FE82}')),
        '\u{0623}' => Some(r('\u{FE83}', '\u{FE84}')),
        '\u{0624}' => Some(r('\u{FE85}', '\u{FE86}')),
        '\u{0625}' => Some(r('\u{FE87}', '\u{FE88}')),
        '\u{0626}' => Some(f('\u{FE89}', '\u{FE8A}', '\u{FE8B}', '\u{FE8C}')),
        '\u{0627}' => Some(r('\u{FE8D}', '\u{FE8E}')),
        '\u{0628}' => Some(f('\u{FE8F}', '\u{FE90}', '\u{FE91}', '\u{FE92}')),
        '\u{0629}' => Some(r('\u{FE93}', '\u{FE94}')),
        '\u{062A}' => Some(f('\u{FE95}', '\u{FE96}', '\u{FE97}', '\u{FE98}')),
        '\u{062B}' => Some(f('\u{FE99}', '\u{FE9A}', '\u{FE9B}', '\u{FE9C}')),
        '\u{062C}' => Some(f('\u{FE9D}', '\u{FE9E}', '\u{FE9F}', '\u{FEA0}')),
        '\u{062D}' => Some(f('\u{FEA1}', '\u{FEA2}', '\u{FEA3}', '\u{FEA4}')),
        '\u{062E}' => Some(f('\u{FEA5}', '\u{FEA6}', '\u{FEA7}', '\u{FEA8}')),
        '\u{062F}' => Some(r('\u{FEA9}', '\u{FEAA}')),
        '\u{0630}' => Some(r('\u{FEAB}', '\u{FEAC}')),
        '\u{0631}' => Some(r('\u{FEAD}', '\u{FEAE}')),
        '\u{0632}' => Some(r('\u{FEAF}', '\u{FEB0}')),
        '\u{0633}' => Some(f('\u{FEB1}', '\u{FEB2}', '\u{FEB3}', '\u{FEB4}')),
        '\u{0634}' => Some(f('\u{FEB5}', '\u{FEB6}', '\u{FEB7}', '\u{FEB8}')),
        '\u{0635}' => Some(f('\u{FEB9}', '\u{FEBA}', '\u{FEBB}', '\u{FEBC}')),
        '\u{0636}' => Some(f('\u{FEBD}', '\u{FEBE}', '\u{FEBF}', '\u{FEC0}')),
        '\u{0637}' => Some(f('\u{FEC1}', '\u{FEC2}', '\u{FEC3}', '\u{FEC4}')),
        '\u{0638}' => Some(f('\u{FEC5}', '\u{FEC6}', '\u{FEC7}', '\u{FEC8}')),
        '\u{0639}' => Some(f('\u{FEC9}', '\u{FECA}', '\u{FECB}', '\u{FECC}')),
        '\u{063A}' => Some(f('\u{FECD}', '\u{FECE}', '\u{FECF}', '\u{FED0}')),
        '\u{0640}' => Some(f('\u{0640}', '\u{0640}', '\u{0640}', '\u{0640}')),
        '\u{0641}' => Some(f('\u{FED1}', '\u{FED2}', '\u{FED3}', '\u{FED4}')),
        '\u{0642}' => Some(f('\u{FED5}', '\u{FED6}', '\u{FED7}', '\u{FED8}')),
        '\u{0643}' => Some(f('\u{FED9}', '\u{FEDA}', '\u{FEDB}', '\u{FEDC}')),
        '\u{0644}' => Some(f('\u{FEDD}', '\u{FEDE}', '\u{FEDF}', '\u{FEE0}')),
        '\u{0645}' => Some(f('\u{FEE1}', '\u{FEE2}', '\u{FEE3}', '\u{FEE4}')),
        '\u{0646}' => Some(f('\u{FEE5}', '\u{FEE6}', '\u{FEE7}', '\u{FEE8}')),
        '\u{0647}' => Some(f('\u{FEE9}', '\u{FEEA}', '\u{FEEB}', '\u{FEEC}')),
        '\u{0648}' => Some(r('\u{FEED}', '\u{FEEE}')),
        '\u{0649}' => Some(r('\u{FEEF}', '\u{FEF0}')),
        '\u{064A}' => Some(f('\u{FEF1}', '\u{FEF2}', '\u{FEF3}', '\u{FEF4}')),
        '\u{067E}' => Some(f('\u{FB56}', '\u{FB57}', '\u{FB58}', '\u{FB59}')),
        '\u{0686}' => Some(f('\u{FB7A}', '\u{FB7B}', '\u{FB7C}', '\u{FB7D}')),
        '\u{0698}' => Some(r('\u{FB8A}', '\u{FB8B}')),
        '\u{06A9}' => Some(f('\u{FB8E}', '\u{FB8F}', '\u{FB90}', '\u{FB91}')),
        '\u{06AF}' => Some(f('\u{FB92}', '\u{FB93}', '\u{FB94}', '\u{FB95}')),
        '\u{06CC}' => Some(f('\u{FBFC}', '\u{FBFD}', '\u{FBFE}', '\u{FBFF}')),
        '\u{06C0}' => Some(r('\u{FBA4}', '\u{FBA5}')),
        _ => None,
    }
}

fn is_arabic_diacritic(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06ED}')
}

fn connects_left(c: char) -> bool {
    arabic_forms(c).is_some_and(|f| f.initial.is_some())
}

fn connects_right(c: char) -> bool {
    c != '\u{0621}' && arabic_forms(c).is_some()
}

fn lam_alef_ligature(alef: char, prev_joins: bool) -> Option<char> {
    match (alef, prev_joins) {
        ('\u{0622}', false) => Some('\u{FEF5}'),
        ('\u{0622}', true) => Some('\u{FEF6}'),
        ('\u{0623}', false) => Some('\u{FEF7}'),
        ('\u{0623}', true) => Some('\u{FEF8}'),
        ('\u{0625}', false) => Some('\u{FEF9}'),
        ('\u{0625}', true) => Some('\u{FEFA}'),
        ('\u{0627}', false) => Some('\u{FEFB}'),
        ('\u{0627}', true) => Some('\u{FEFC}'),
        _ => None,
    }
}

fn shape_arabic_persian(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c == '\u{200C}' {
            i += 1;
            continue;
        }

        let Some(forms) = arabic_forms(c) else {
            out.push(c);
            i += 1;
            continue;
        };

        let prev_char = {
            let mut j = i;
            let mut found = None;
            while j > 0 {
                j -= 1;
                if !is_arabic_diacritic(chars[j]) {
                    found = Some(chars[j]);
                    break;
                }
            }
            found
        };

        let next_info = {
            let mut j = i + 1;
            let mut found = None;
            while j < chars.len() {
                if !is_arabic_diacritic(chars[j]) {
                    found = Some((j, chars[j]));
                    break;
                }
                j += 1;
            }
            found
        };

        let prev_joins = prev_char.is_some_and(connects_left) && connects_right(c);

        if c == '\u{0644}' {
            if let Some((next_idx, next_c)) = next_info {
                if let Some(lig) = lam_alef_ligature(next_c, prev_joins) {
                    out.push(lig);
                    i = next_idx + 1;
                    continue;
                }
            }
        }

        let next_joins = forms.initial.is_some()
            && next_info.is_some_and(|(_, nc)| connects_right(nc));

        let shaped = match (prev_joins, next_joins) {
            (true, true) => forms.medial.unwrap_or(forms.final_f),
            (true, false) => forms.final_f,
            (false, true) => forms.initial.unwrap_or(forms.isolated),
            (false, false) => forms.isolated,
        };
        out.push(shaped);
        i += 1;
    }

    out
}

fn prepare_display_text(input: &str) -> String {
    if input.is_ascii() {
        return input.to_string();
    }
    let shaped = shape_arabic_persian(input);
    shaped
        .split('\n')
        .map(|line| {
            let info = BidiInfo::new(line, None);
            if let Some(para) = info.paragraphs.first() {
                info.reorder_line(para, para.range.clone()).into_owned()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ============================================================================
// HTTP Request Execution (GET / POST + Auth + Custom Headers + UTF-8 JSON)
// ============================================================================

fn execute_api_request(
    client: &reqwest::blocking::Client,
    spec: &ApiRequestSpec,
) -> Result<serde_json::Value, String> {
    let url = spec.url.trim();
    if url.is_empty() {
        return Err("API URL is empty.".to_string());
    }

    let mut req = match spec.method {
        HttpMethod::Get => client.get(url),
        HttpMethod::Post => client.post(url),
    };

    match spec.auth_type {
        AuthType::None => {}
        AuthType::Bearer => {
            let token = spec.auth_secret.trim();
            if !token.is_empty() {
                req = req.bearer_auth(token);
            }
        }
        AuthType::Basic => {
            req = req.basic_auth(spec.auth_key.trim(), Some(spec.auth_secret.as_str()));
        }
        AuthType::ApiKeyHeader => {
            let key = spec.auth_key.trim();
            if !key.is_empty() {
                let hname = HeaderName::from_bytes(key.as_bytes())
                    .map_err(|e| format!("Invalid API Key header name '{key}': {e}"))?;
                let hval = HeaderValue::from_bytes(spec.auth_secret.trim().as_bytes())
                    .map_err(|e| format!("Invalid API Key header value: {e}"))?;
                req = req.header(hname, hval);
            }
        }
        AuthType::ApiKeyQuery => {
            let key = spec.auth_key.trim();
            if !key.is_empty() {
                req = req.query(&[(key, spec.auth_secret.trim())]);
            }
        }
    }

    let mut has_custom_content_type = false;
    for raw_line in spec.extra_headers.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name_str, val_str)) = line.split_once(':') else {
            return Err(format!("Invalid header line (expected 'Key: Value'): {line}"));
        };
        let name_str = name_str.trim();
        let val_str = val_str.trim();
        if name_str.eq_ignore_ascii_case("content-type") {
            has_custom_content_type = true;
        }
        let hname = HeaderName::from_bytes(name_str.as_bytes())
            .map_err(|e| format!("Invalid header name '{name_str}': {e}"))?;
        let hval = HeaderValue::from_bytes(val_str.as_bytes())
            .map_err(|e| format!("Invalid header value for '{name_str}': {e}"))?;
        req = req.header(hname, hval);
    }

    if spec.method == HttpMethod::Post {
        if !has_custom_content_type {
            req = req.header(CONTENT_TYPE, spec.body_type.header_value());
        }
        if !spec.body.is_empty() {
            req = req.body(spec.body.clone());
        }
    }

    let resp = req.send().map_err(|e| e.to_string())?;
    let status = resp.status();
    let bytes = resp.bytes().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let cleaned = text.trim_start_matches('\u{feff}');

    if !status.is_success() {
        let snippet = truncate_chars(cleaned.trim(), 120);
        return if snippet.is_empty() {
            Err(format!("HTTP {status}"))
        } else {
            Err(format!("HTTP {status}: {snippet}"))
        };
    }

    serde_json::from_str::<serde_json::Value>(cleaned).map_err(|e| format!("Invalid JSON: {e}"))
}

// ============================================================================
// JSON Flattening & Path Extraction
// ============================================================================

fn format_json_primitive(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn flatten_json(val: &serde_json::Value, prefix: &str, out: &mut Vec<(String, String)>) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_json(v, &next, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for (idx, v) in arr.iter().take(60).enumerate() {
                let next = format!("{prefix}[{idx}]");
                flatten_json(v, &next, out);
            }
        }
        primitive => {
            let key = if prefix.is_empty() {
                "$".to_string()
            } else {
                prefix.to_string()
            };
            out.push((key, format_json_primitive(primitive)));
        }
    }
}

fn extract_json_path(root: &serde_json::Value, path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "$" {
        return Some(format_json_primitive(root));
    }

    let mut cur = root;
    let bytes = trimmed.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'.' {
            i += 1;
            continue;
        }
        if bytes[i] == b'[' {
            let start = i + 1;
            let end = trimmed[start..].find(']')? + start;
            let idx: usize = trimmed[start..end].parse().ok()?;
            cur = cur.get(idx)?;
            i = end + 1;
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                i += 1;
            }
            let key = &trimmed[start..i];
            cur = cur.get(key)?;
        }
    }

    Some(format_json_primitive(cur))
}

fn default_label_for_path(path: &str) -> String {
    let cleaned = path.trim_end_matches(']');
    cleaned
        .rsplit(['.', '['])
        .find(|s| !s.is_empty() && s.chars().any(|c| c.is_alphabetic()))
        .unwrap_or(path)
        .to_string()
}

// ============================================================================
// Tray Icon & Dedicated Background Listener
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayCmd {
    OpenSettings,
    ShowWidget,
    RefreshNow,
    Exit,
}

struct TrayHandles {
    _tray: TrayIcon,
    settings_id: MenuId,
    show_id: MenuId,
    refresh_id: MenuId,
    exit_id: MenuId,
}

fn generate_tray_icon() -> Icon {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();

            if dist <= 14.5 {
                let is_bar = (x >= 7 && x <= 10 && y >= 17 && y <= 23)
                    || (x >= 14 && x <= 17 && y >= 12 && y <= 23)
                    || (x >= 21 && x <= 24 && y >= 8 && y <= 23);
                if is_bar || dist >= 12.8 {
                    rgba[idx] = 88;
                    rgba[idx + 1] = 220;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 24;
                    rgba[idx + 1] = 29;
                    rgba[idx + 2] = 44;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid 32x32 RGBA icon")
}

fn init_tray() -> Option<TrayHandles> {
    let menu = Menu::new();
    let settings_item = MenuItem::new("Settings...", true, None);
    let show_item = MenuItem::new("Show / Bring to Front", true, None);
    let refresh_item = MenuItem::new("Refresh Now", true, None);
    let sep = PredefinedMenuItem::separator();
    let exit_item = MenuItem::new("Exit", true, None);

    let settings_id = settings_item.id().clone();
    let show_id = show_item.id().clone();
    let refresh_id = refresh_item.id().clone();
    let exit_id = exit_item.id().clone();

    menu.append_items(&[&settings_item, &show_item, &refresh_item, &sep, &exit_item])
        .ok()?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("API2UI")
        .with_icon(generate_tray_icon())
        .build()
        .ok()?;

    Some(TrayHandles {
        _tray: tray,
        settings_id,
        show_id,
        refresh_id,
        exit_id,
    })
}

fn spawn_tray_and_watchdog_threads(
    tray: &TrayHandles,
    root_ctx: egui::Context,
    shared_hwnd: Arc<AtomicIsize>,
    tray_queue: Arc<Mutex<Vec<TrayCmd>>>,
    exiting: Arc<AtomicBool>,
    last_update_ms: Arc<AtomicU64>,
) {
    // 1. Blocking listener for Tray Menu clicks (works even if eframe paused rendering)
    {
        let settings_id = tray.settings_id.clone();
        let show_id = tray.show_id.clone();
        let refresh_id = tray.refresh_id.clone();
        let exit_id = tray.exit_id.clone();
        let ctx = root_ctx.clone();
        let hwnd_ref = Arc::clone(&shared_hwnd);
        let queue = Arc::clone(&tray_queue);
        let exit_flag = Arc::clone(&exiting);

        std::thread::spawn(move || {
            while let Ok(event) = MenuEvent::receiver().recv() {
                let cmd = if event.id == settings_id {
                    Some(TrayCmd::OpenSettings)
                } else if event.id == show_id {
                    Some(TrayCmd::ShowWidget)
                } else if event.id == refresh_id {
                    Some(TrayCmd::RefreshNow)
                } else if event.id == exit_id {
                    Some(TrayCmd::Exit)
                } else {
                    None
                };

                if let Some(cmd) = cmd {
                    let is_exit = cmd == TrayCmd::Exit;
                    if let Ok(mut q) = queue.lock() {
                        q.push(cmd);
                    }
                    if is_exit {
                        exit_flag.store(true, Ordering::SeqCst);
                    }
                    platform::wake_window(hwnd_ref.load(Ordering::Relaxed), is_exit);
                    ctx.request_repaint();

                    if is_exit {
                        // Failsafe: if eframe/winit is completely wedged, never leave a zombie process
                        std::thread::spawn(|| {
                            std::thread::sleep(Duration::from_millis(1200));
                            std::process::exit(0);
                        });
                        break;
                    }
                }
            }
        });
    }

    // 2. Blocking listener for Tray Icon double-clicks
    {
        let ctx = root_ctx.clone();
        let hwnd_ref = Arc::clone(&shared_hwnd);
        let queue = Arc::clone(&tray_queue);

        std::thread::spawn(move || {
            while let Ok(event) = TrayIconEvent::receiver().recv() {
                if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                    if let Ok(mut q) = queue.lock() {
                        q.push(TrayCmd::OpenSettings);
                    }
                    platform::wake_window(hwnd_ref.load(Ordering::Relaxed), false);
                    ctx.request_repaint();
                }
            }
        });
    }

    // 3. Lightweight stall-recovery heartbeat (only wakes if update() stalled > 1.5s)
    {
        let ctx = root_ctx;
        let hwnd_ref = shared_hwnd;
        let exit_flag = exiting;

        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(750));
            if exit_flag.load(Ordering::Relaxed) {
                break;
            }
            let last = last_update_ms.load(Ordering::Relaxed);
            if last > 0 && now_epoch_ms().saturating_sub(last) > 1500 {
                platform::wake_window(hwnd_ref.load(Ordering::Relaxed), false);
                ctx.request_repaint();
            }
        });
    }
}

// ============================================================================
// Platform Integration (Windows 10/11 Taskbar, Startup Registry, Native Menu)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextAction {
    OpenSettings,
    RefreshNow,
    ToggleAlwaysOnTop,
    ToggleTaskbarDock,
    Exit,
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{ContextAction, TaskbarAnchor, TaskbarDockMode, MAIN_WINDOW_TITLE};
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, FindWindowExW, FindWindowW, GetClassNameW,
        GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
        PostMessageW, SetForegroundWindow, SetWindowLongW, SetWindowPos, ShowWindowAsync,
        TrackPopupMenu, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, HWND_BOTTOM, HWND_NOTOPMOST,
        HWND_TOPMOST, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOWNOACTIVATE,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CLOSE, WM_NULL, WS_CAPTION,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    use winreg::enums::*;
    use winreg::RegKey;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_on_virtual_screen(x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as f32;
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as f32;
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640) as f32;
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(480) as f32;
            x >= vx - 120.0 && x <= vx + vw - 32.0 && y >= vy - 40.0 && y <= vy + vh - 20.0
        }
    }

    pub fn clamp_to_virtual_screen(x: f32, y: f32) -> (f32, f32) {
        if is_on_virtual_screen(x, y) {
            (x, y)
        } else {
            (120.0, 120.0)
        }
    }

    pub fn wake_window(hwnd_raw: isize, closing: bool) {
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = hwnd_raw as HWND;
        unsafe {
            if IsWindow(hwnd) == 0 {
                return;
            }
            if IsIconic(hwnd) != 0 {
                ShowWindowAsync(hwnd, SW_RESTORE);
            } else if IsWindowVisible(hwnd) == 0 {
                ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
            }
            if closing {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            } else {
                PostMessageW(hwnd, WM_NULL, 0, 0);
            }
        }
    }

    fn window_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }

    fn is_taskbar_above(hwnd: HWND, taskbar_hwnd: HWND) -> bool {
        let mut cur = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
        let mut steps = 0;
        while !cur.is_null() && steps < 96 {
            if cur == taskbar_hwnd {
                return true;
            }
            cur = unsafe { GetWindow(cur, GW_HWNDPREV) };
            steps += 1;
        }
        false
    }

    fn is_fullscreen_covering_monitor(
        our_hwnd: HWND,
        taskbar_hwnd: HWND,
        tb_monitor: HMONITOR,
        mon_rect: &RECT,
    ) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() || fg == our_hwnd || fg == taskbar_hwnd {
            return false;
        }
        if unsafe { IsWindowVisible(fg) } == 0 || unsafe { IsIconic(fg) } != 0 {
            return false;
        }
        // Standard maximized windows with a title bar leave the taskbar visible
        if unsafe { IsZoomed(fg) } != 0 {
            let style = unsafe { GetWindowLongW(fg, GWL_STYLE) } as u32;
            if (style & WS_CAPTION) == WS_CAPTION {
                return false;
            }
        }
        let fg_mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
        if fg_mon != tb_monitor {
            return false;
        }
        let cls = window_class_name(fg);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "XamlExplorerHostIslandWindow"
                | "ControlCenterWindow"
                | "Windows.UI.Core.CoreWindow"
                | "MultitaskingViewFrame"
                | "TaskSwitcherWnd"
                | "ForegroundStaging"
                | "Shell_InputSwitchTopLevelWindow"
        ) {
            return false;
        }
        let mut fg_rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(fg, &mut fg_rect) } == 0 {
            return false;
        }
        fg_rect.left <= mon_rect.left
            && fg_rect.top <= mon_rect.top
            && fg_rect.right >= mon_rect.right
            && fg_rect.bottom >= mon_rect.bottom
    }

    pub struct PlatformState {
        hwnd: HWND,
        shared_hwnd: Arc<AtomicIsize>,
        orig_ex_style: Option<i32>,
        was_docked: bool,
        suppressed: bool,
        last_dock_rect: Option<(i32, i32, i32, i32)>,
    }

    impl PlatformState {
        pub fn new(shared_hwnd: Arc<AtomicIsize>) -> Self {
            Self {
                hwnd: null_mut(),
                shared_hwnd,
                orig_ex_style: None,
                was_docked: false,
                suppressed: false,
                last_dock_rect: None,
            }
        }

        fn ensure_hwnd(&mut self) -> Option<HWND> {
            if !self.hwnd.is_null() {
                if unsafe { IsWindow(self.hwnd) } != 0 {
                    return Some(self.hwnd);
                }
                self.hwnd = null_mut();
                self.shared_hwnd.store(0, Ordering::Relaxed);
            }
            let title = to_wide(MAIN_WINDOW_TITLE);
            let h = unsafe { FindWindowW(null(), title.as_ptr()) };
            if !h.is_null() {
                let mut pid = 0u32;
                unsafe {
                    GetWindowThreadProcessId(h, &mut pid);
                }
                if pid == unsafe { GetCurrentProcessId() } {
                    self.hwnd = h;
                    self.shared_hwnd.store(h as isize, Ordering::Relaxed);
                    unsafe {
                        self.orig_ex_style = Some(GetWindowLongW(h, GWL_EXSTYLE));
                    }
                    return Some(h);
                }
            }
            None
        }

        pub fn is_minimized(&mut self) -> bool {
            self.ensure_hwnd()
                .is_some_and(|h| unsafe { IsIconic(h) != 0 })
        }

        pub fn bring_to_front(&mut self, pos_x: i32, pos_y: i32, always_on_top: bool) {
            let Some(hwnd) = self.ensure_hwnd() else {
                return;
            };
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindowAsync(hwnd, SW_RESTORE);
                } else {
                    ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
                }
                if self.suppressed {
                    let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    SetWindowLongW(hwnd, GWL_EXSTYLE, (cur_ex & !WS_EX_TRANSPARENT) as i32);
                    self.suppressed = false;
                }
                let z = if always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                SetWindowPos(
                    hwnd,
                    z,
                    pos_x,
                    pos_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
            }
            self.last_dock_rect = None;
        }

        pub fn show_context_menu(
            &mut self,
            always_on_top: bool,
            taskbar_active: bool,
        ) -> Option<ContextAction> {
            let hwnd = self.ensure_hwnd()?;
            unsafe {
                let menu = CreatePopupMenu();
                if menu.is_null() {
                    return None;
                }

                let s_settings = to_wide("Settings...");
                let s_refresh = to_wide("Refresh Now");
                let s_aot = to_wide("Always on Top");
                let s_dock = to_wide("Pin to Taskbar");
                let s_exit = to_wide("Exit");

                AppendMenuW(menu, MF_STRING, 1, s_settings.as_ptr());
                AppendMenuW(menu, MF_STRING, 2, s_refresh.as_ptr());
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(
                    menu,
                    MF_STRING | if always_on_top { MF_CHECKED } else { MF_UNCHECKED },
                    3,
                    s_aot.as_ptr(),
                );
                AppendMenuW(
                    menu,
                    MF_STRING | if taskbar_active { MF_CHECKED } else { MF_UNCHECKED },
                    4,
                    s_dock.as_ptr(),
                );
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                AppendMenuW(menu, MF_STRING, 5, s_exit.as_ptr());

                let mut pt = POINT { x: 0, y: 0 };
                GetCursorPos(&mut pt);
                SetForegroundWindow(hwnd);

                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    null(),
                );
                DestroyMenu(menu);

                match cmd {
                    1 => Some(ContextAction::OpenSettings),
                    2 => Some(ContextAction::RefreshNow),
                    3 => Some(ContextAction::ToggleAlwaysOnTop),
                    4 => Some(ContextAction::ToggleTaskbarDock),
                    5 => Some(ContextAction::Exit),
                    _ => None,
                }
            }
        }

        /// Synchronizes Windows 10/11 taskbar docking WITHOUT calling SW_HIDE (so eframe never freezes).
        /// Returns `true` when the widget should render transparent (fullscreen app or hidden taskbar).
        #[allow(clippy::too_many_arguments)]
        pub fn sync_taskbar(
            &mut self,
            mode: TaskbarDockMode,
            anchor: TaskbarAnchor,
            offset_x: i32,
            offset_y: i32,
            hide_fullscreen: bool,
            phys_w: i32,
            phys_h: i32,
            always_on_top: bool,
            floating_pos: (i32, i32),
        ) -> bool {
            let Some(hwnd) = self.ensure_hwnd() else {
                return false;
            };

            if mode == TaskbarDockMode::Off {
                if self.suppressed || self.was_docked {
                    self.restore_floating(floating_pos, phys_w, phys_h, always_on_top);
                }
                return false;
            }

            // If Win+D minimized the docked widget, gently un-minimize it
            if unsafe { IsIconic(hwnd) } != 0 {
                unsafe {
                    ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
                }
            }

            let class_tray = to_wide("Shell_TrayWnd");
            let taskbar_hwnd = unsafe { FindWindowW(class_tray.as_ptr(), null()) };
            if taskbar_hwnd.is_null() {
                return false;
            }

            let mut tb_rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if unsafe { GetWindowRect(taskbar_hwnd, &mut tb_rect) } == 0 {
                return false;
            }

            let tb_mon = unsafe { MonitorFromWindow(taskbar_hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rcWork: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwFlags: 0,
            };
            let has_mon = unsafe { GetMonitorInfoW(tb_mon, &mut mi) } != 0;

            let tb_visible = unsafe { IsWindowVisible(taskbar_hwnd) } != 0;
            let tb_autohidden = has_mon && {
                let inter_w = (tb_rect.right.min(mi.rcMonitor.right)
                    - tb_rect.left.max(mi.rcMonitor.left))
                .max(0);
                let inter_h = (tb_rect.bottom.min(mi.rcMonitor.bottom)
                    - tb_rect.top.max(mi.rcMonitor.top))
                .max(0);
                inter_w < 8 || inter_h < 8
            };

            let fullscreen_active = hide_fullscreen
                && has_mon
                && is_fullscreen_covering_monitor(hwnd, taskbar_hwnd, tb_mon, &mi.rcMonitor);

            if !tb_visible || tb_autohidden || fullscreen_active {
                if !self.suppressed {
                    unsafe {
                        let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                        SetWindowLongW(
                            hwnd,
                            GWL_EXSTYLE,
                            (cur_ex | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT) as i32,
                        );
                        SetWindowPos(
                            hwnd,
                            HWND_BOTTOM,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    }
                    self.suppressed = true;
                    self.last_dock_rect = None;
                }
                return true;
            }

            let just_unsuppressed = if self.suppressed {
                unsafe {
                    let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    SetWindowLongW(
                        hwnd,
                        GWL_EXSTYLE,
                        ((cur_ex & !WS_EX_TRANSPARENT) | WS_EX_TOOLWINDOW) as i32,
                    );
                }
                self.suppressed = false;
                true
            } else {
                false
            };

            let tb_w = (tb_rect.right - tb_rect.left).max(1);
            let tb_h = (tb_rect.bottom - tb_rect.top).max(1);

            let class_notify = to_wide("TrayNotifyWnd");
            let notify_hwnd =
                unsafe { FindWindowExW(taskbar_hwnd, null_mut(), class_notify.as_ptr(), null()) };
            let mut notify_left_local = tb_w - 220;
            if !notify_hwnd.is_null() {
                let mut nr = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if unsafe { GetWindowRect(notify_hwnd, &mut nr) } != 0
                    && nr.right > nr.left
                    && nr.left > tb_rect.left
                    && nr.left < tb_rect.right
                {
                    notify_left_local = nr.left - tb_rect.left;
                }
            }

            let clamped_h = phys_h.min((tb_h - 2).max(16)).max(16);
            let local_x = match anchor {
                TaskbarAnchor::BeforeTray => notify_left_local - phys_w - 10 + offset_x,
                TaskbarAnchor::LeftEdge => 12 + offset_x,
                TaskbarAnchor::CustomX => offset_x,
            }
            .clamp(0, (tb_w - phys_w).max(0));
            let local_y = ((tb_h - clamped_h) / 2 + offset_y).clamp(0, (tb_h - clamped_h).max(0));

            let screen_x = tb_rect.left + local_x;
            let screen_y = tb_rect.top + local_y;
            let target_rect = (screen_x, screen_y, phys_w, clamped_h);

            unsafe {
                let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if (cur_ex & WS_EX_TOOLWINDOW) == 0 || (cur_ex & WS_EX_TRANSPARENT) != 0 {
                    SetWindowLongW(
                        hwnd,
                        GWL_EXSTYLE,
                        ((cur_ex & !WS_EX_TRANSPARENT) | WS_EX_TOOLWINDOW) as i32,
                    );
                }

                let needs_reposition = !self.was_docked
                    || just_unsuppressed
                    || self.last_dock_rect != Some(target_rect)
                    || is_taskbar_above(hwnd, taskbar_hwnd);

                if needs_reposition {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        screen_x,
                        screen_y,
                        phys_w,
                        clamped_h,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                    );
                    self.last_dock_rect = Some(target_rect);
                }
            }
            self.was_docked = true;
            false
        }

        pub fn detach_if_needed(&mut self) {
            if self.suppressed && !self.hwnd.is_null() {
                unsafe {
                    let cur_ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                    SetWindowLongW(
                        self.hwnd,
                        GWL_EXSTYLE,
                        (cur_ex & !WS_EX_TRANSPARENT) as i32,
                    );
                }
                self.suppressed = false;
            }
        }

        fn restore_floating(
            &mut self,
            floating_pos: (i32, i32),
            phys_w: i32,
            phys_h: i32,
            always_on_top: bool,
        ) {
            if self.hwnd.is_null() {
                return;
            }
            unsafe {
                if let Some(ex) = self.orig_ex_style {
                    SetWindowLongW(self.hwnd, GWL_EXSTYLE, ex);
                } else {
                    let cur_ex = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
                    SetWindowLongW(
                        self.hwnd,
                        GWL_EXSTYLE,
                        (cur_ex & !WS_EX_TRANSPARENT) as i32,
                    );
                }
                let z = if always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                SetWindowPos(
                    self.hwnd,
                    z,
                    floating_pos.0,
                    floating_pos.1,
                    phys_w,
                    phys_h,
                    SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
            self.was_docked = false;
            self.suppressed = false;
            self.last_dock_rect = None;
        }
    }

    pub fn set_run_at_startup(enable: bool) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = hkcu
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .map_err(|e| e.to_string())?;
        if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\"", exe.display());
            key.set_value("API2UI", &cmd).map_err(|e| e.to_string())?;
        } else {
            let _ = key.delete_value("API2UI");
        }
        Ok(())
    }

    pub fn is_run_at_startup_enabled() -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .and_then(|k| k.get_value::<String, _>("API2UI"))
            .is_ok()
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::{ContextAction, TaskbarAnchor, TaskbarDockMode};
    use std::sync::atomic::AtomicIsize;
    use std::sync::Arc;

    pub fn is_on_virtual_screen(x: f32, y: f32) -> bool {
        x.is_finite() && y.is_finite() && x > -5000.0 && y > -5000.0
    }

    pub fn clamp_to_virtual_screen(x: f32, y: f32) -> (f32, f32) {
        if is_on_virtual_screen(x, y) {
            (x, y)
        } else {
            (120.0, 120.0)
        }
    }

    pub fn wake_window(_hwnd_raw: isize, _closing: bool) {}

    pub struct PlatformState;

    impl PlatformState {
        pub fn new(_shared_hwnd: Arc<AtomicIsize>) -> Self {
            Self
        }
        pub fn is_minimized(&mut self) -> bool {
            false
        }
        pub fn bring_to_front(&mut self, _pos_x: i32, _pos_y: i32, _always_on_top: bool) {}
        pub fn show_context_menu(&mut self, _aot: bool, _docked: bool) -> Option<ContextAction> {
            None
        }
        #[allow(clippy::too_many_arguments)]
        pub fn sync_taskbar(
            &mut self,
            _mode: TaskbarDockMode,
            _anchor: TaskbarAnchor,
            _offset_x: i32,
            _offset_y: i32,
            _hide_fullscreen: bool,
            _phys_w: i32,
            _phys_h: i32,
            _always_on_top: bool,
            _floating_pos: (i32, i32),
        ) -> bool {
            false
        }
        pub fn detach_if_needed(&mut self) {}
    }

    pub fn set_run_at_startup(_enable: bool) -> Result<(), String> {
        Err("Startup registry toggle is only supported on Windows.".to_string())
    }

    pub fn is_run_at_startup_enabled() -> bool {
        false
    }
}

// ============================================================================
// Worker Messages & Runtime State
// ============================================================================

enum WorkerMsg {
    Discovery {
        spec: ApiRequestSpec,
        result: Result<Vec<(String, String)>, String>,
    },
    FieldValue {
        field_id: u64,
        result: Result<String, String>,
    },
}

#[derive(Default)]
struct FieldRuntime {
    value: String,
    error: Option<String>,
    last_fetch: Option<Instant>,
    in_flight: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    ApiFields,
    Appearance,
    System,
}

struct Api2UiApp {
    config: AppConfig,
    http_client: reqwest::blocking::Client,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,

    field_runtime: HashMap<u64, FieldRuntime>,
    tray: Option<TrayHandles>,
    tray_queue: Arc<Mutex<Vec<TrayCmd>>>,
    exiting: Arc<AtomicBool>,
    last_update_ms: Arc<AtomicU64>,
    platform: platform::PlatformState,

    // Settings UI state
    show_settings: bool,
    settings_tab: SettingsTab,
    draft_req: ApiRequestSpec,
    show_auth_secret: bool,
    discovering: bool,
    discovery_error: Option<String>,
    discovered_spec: Option<ApiRequestSpec>,
    discovered_fields: Vec<(String, String)>,
    field_filter: String,
    startup_status: Option<String>,
    font_status: Option<String>,

    // Window tracking & control flags
    last_window_size: egui::Vec2,
    last_saved_pos: (f32, f32),
    last_pos_save_time: Instant,
    last_taskbar_sync: Instant,
    suppressed_for_fullscreen: bool,
    prev_always_on_top: bool,
    pending_refresh_all: bool,
    pending_exit: bool,
    pending_reset_pos: bool,
    #[cfg(not(target_os = "windows"))]
    show_fallback_menu: bool,
}

impl Api2UiApp {
    fn new(cc: &eframe::CreationContext<'_>, mut config: AppConfig) -> Self {
        let font_status = configure_unicode_fonts(&cc.egui_ctx, &config.custom_font_path);

        #[cfg(target_os = "windows")]
        {
            config.run_at_startup = platform::is_run_at_startup_enabled();
        }

        let (tx, rx) = mpsc::channel();
        let http_client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("API2UI/0.3")
            .build()
            .expect("HTTP client build");

        let shared_hwnd = Arc::new(AtomicIsize::new(0));
        let tray_queue = Arc::new(Mutex::new(Vec::new()));
        let exiting = Arc::new(AtomicBool::new(false));
        let last_update_ms = Arc::new(AtomicU64::new(now_epoch_ms()));

        let tray = init_tray();
        if let Some(t) = &tray {
            spawn_tray_and_watchdog_threads(
                t,
                cc.egui_ctx.clone(),
                Arc::clone(&shared_hwnd),
                Arc::clone(&tray_queue),
                Arc::clone(&exiting),
                Arc::clone(&last_update_ms),
            );
        }

        let prev_always_on_top = config.always_on_top;
        let last_saved_pos = (config.pos_x, config.pos_y);

        Self {
            config,
            http_client,
            tx,
            rx,
            field_runtime: HashMap::new(),
            tray,
            tray_queue,
            exiting,
            last_update_ms,
            platform: platform::PlatformState::new(shared_hwnd),
            show_settings: false,
            settings_tab: SettingsTab::ApiFields,
            draft_req: ApiRequestSpec::default(),
            show_auth_secret: false,
            discovering: false,
            discovery_error: None,
            discovered_spec: None,
            discovered_fields: Vec::new(),
            field_filter: String::new(),
            startup_status: None,
            font_status,
            last_window_size: egui::vec2(220.0, 44.0),
            last_saved_pos,
            last_pos_save_time: Instant::now(),
            last_taskbar_sync: Instant::now() - Duration::from_secs(10),
            suppressed_for_fullscreen: false,
            prev_always_on_top,
            pending_refresh_all: true,
            pending_exit: false,
            pending_reset_pos: false,
            #[cfg(not(target_os = "windows"))]
            show_fallback_menu: false,
        }
    }

    fn start_discovery(&mut self, root_ctx: egui::Context) {
        let mut spec = self.draft_req.clone();
        spec.url = spec.url.trim().to_string();
        if spec.url.is_empty() {
            self.discovery_error = Some("Please enter an API URL.".to_string());
            return;
        }
        self.discovering = true;
        self.discovery_error = None;
        self.discovered_fields.clear();

        let client = self.http_client.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = execute_api_request(&client, &spec).and_then(|val| {
                let mut pairs = Vec::new();
                flatten_json(&val, "", &mut pairs);
                if pairs.is_empty() {
                    Err("No selectable fields found in JSON response.".to_string())
                } else {
                    Ok(pairs)
                }
            });
            let _ = tx.send(WorkerMsg::Discovery { spec, result: res });
            root_ctx.request_repaint();
        });
    }

    fn poll_due_fields(&mut self, root_ctx: &egui::Context, force_all: bool) {
        let now = Instant::now();
        let mut grouped: HashMap<ApiRequestSpec, Vec<(u64, String)>> = HashMap::new();

        for field in &self.config.fields {
            let rt = self.field_runtime.entry(field.id).or_default();
            if rt.in_flight {
                continue;
            }
            let due = force_all
                || rt
                    .last_fetch
                    .map(|t| now.duration_since(t) >= Duration::from_secs(field.interval_secs.max(1)))
                    .unwrap_or(true);

            if due {
                rt.in_flight = true;
                rt.last_fetch = Some(now);
                grouped
                    .entry(field.req.clone())
                    .or_default()
                    .push((field.id, field.json_path.clone()));
            }
        }

        for (spec, targets) in grouped {
            let client = self.http_client.clone();
            let tx = self.tx.clone();
            let ctx = root_ctx.clone();

            std::thread::spawn(move || {
                match execute_api_request(&client, &spec) {
                    Ok(root) => {
                        for (field_id, path) in targets {
                            let res = extract_json_path(&root, &path)
                                .ok_or_else(|| format!("Missing: {path}"));
                            let _ = tx.send(WorkerMsg::FieldValue {
                                field_id,
                                result: res,
                            });
                        }
                    }
                    Err(err) => {
                        for (field_id, _) in targets {
                            let _ = tx.send(WorkerMsg::FieldValue {
                                field_id,
                                result: Err(err.clone()),
                            });
                        }
                    }
                }
                ctx.request_repaint();
            });
        }
    }

    fn drain_worker_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Discovery { spec, result } => {
                    self.discovering = false;
                    match result {
                        Ok(fields) => {
                            self.discovered_spec = Some(spec);
                            self.discovered_fields = fields;
                            self.discovery_error = None;
                        }
                        Err(e) => {
                            self.discovery_error = Some(e);
                        }
                    }
                }
                WorkerMsg::FieldValue { field_id, result } => {
                    let rt = self.field_runtime.entry(field_id).or_default();
                    rt.in_flight = false;
                    match result {
                        Ok(val) => {
                            rt.value = val;
                            rt.error = None;
                        }
                        Err(err) => {
                            rt.error = Some(err);
                        }
                    }
                }
            }
        }
    }

    fn handle_tray_commands(&mut self, ctx: &egui::Context) {
        let cmds: Vec<TrayCmd> = if let Ok(mut q) = self.tray_queue.lock() {
            std::mem::take(&mut *q)
        } else {
            Vec::new()
        };

        for cmd in cmds {
            match cmd {
                TrayCmd::OpenSettings => {
                    self.show_settings = true;
                }
                TrayCmd::ShowWidget => {
                    let (cx, cy) = platform::clamp_to_virtual_screen(self.config.pos_x, self.config.pos_y);
                    self.config.pos_x = cx;
                    self.config.pos_y = cy;
                    self.suppressed_for_fullscreen = false;
                    if self.config.taskbar_mode == TaskbarDockMode::Off {
                        let ppp = ctx.pixels_per_point();
                        self.platform.bring_to_front(
                            (cx * ppp) as i32,
                            (cy * ppp) as i32,
                            self.config.always_on_top,
                        );
                        self.pending_reset_pos = true;
                    } else {
                        self.last_taskbar_sync = Instant::now() - Duration::from_secs(10);
                    }
                }
                TrayCmd::RefreshNow => {
                    self.pending_refresh_all = true;
                }
                TrayCmd::Exit => {
                    self.pending_exit = true;
                }
            }
        }

        if self.exiting.load(Ordering::Relaxed) {
            self.pending_exit = true;
        }
    }

    fn apply_context_action(&mut self, action: ContextAction) {
        match action {
            ContextAction::OpenSettings => {
                self.show_settings = true;
            }
            ContextAction::RefreshNow => {
                self.pending_refresh_all = true;
            }
            ContextAction::ToggleAlwaysOnTop => {
                self.config.always_on_top = !self.config.always_on_top;
                self.config.save();
            }
            ContextAction::ToggleTaskbarDock => {
                self.config.taskbar_mode = if self.config.taskbar_mode == TaskbarDockMode::Off {
                    TaskbarDockMode::Taskbar
                } else {
                    TaskbarDockMode::Off
                };
                self.config.save();
                self.last_taskbar_sync = Instant::now() - Duration::from_secs(10);
            }
            ContextAction::Exit => {
                self.pending_exit = true;
            }
        }
    }

    fn render_field_cell(&self, ui: &mut egui::Ui, field: &ApiField) {
        let label_col = egui::Color32::from_rgba_unmultiplied(
            self.config.label_color[0],
            self.config.label_color[1],
            self.config.label_color[2],
            self.config.label_color[3],
        );
        let text_col = egui::Color32::from_rgba_unmultiplied(
            self.config.text_color[0],
            self.config.text_color[1],
            self.config.text_color[2],
            self.config.text_color[3],
        );

        let raw_val = match self.field_runtime.get(&field.id) {
            Some(rt) if rt.error.is_some() => "Err".to_string(),
            Some(rt) if !rt.value.is_empty() => rt.value.clone(),
            _ => "...".to_string(),
        };
        let display_val = prepare_display_text(&raw_val);

        let val_col = match self.field_runtime.get(&field.id) {
            Some(rt) if rt.error.is_some() => egui::Color32::from_rgb(255, 110, 110),
            _ => text_col,
        };

        let font = egui::FontId::proportional(self.config.font_size);
        let label_font = egui::FontId::proportional((self.config.font_size * 0.88).max(8.0));
        let shaped_label = prepare_display_text(field.label.trim());

        match self.config.item_style {
            ItemStyle::Inline => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if !shaped_label.is_empty() {
                        ui.label(
                            egui::RichText::new(&shaped_label)
                                .font(label_font.clone())
                                .color(label_col),
                        );
                        ui.label(
                            egui::RichText::new(":")
                                .font(label_font.clone())
                                .color(label_col),
                        );
                    }
                    ui.label(
                        egui::RichText::new(display_val)
                            .font(font.clone())
                            .color(val_col)
                            .strong(),
                    );
                });
            }
            ItemStyle::Stacked => {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if !shaped_label.is_empty() {
                        ui.label(
                            egui::RichText::new(&shaped_label)
                                .font(label_font.clone())
                                .color(label_col),
                        );
                    }
                    ui.label(
                        egui::RichText::new(display_val)
                            .font(font.clone())
                            .color(val_col)
                            .strong(),
                    );
                });
            }
        }
    }

    fn render_settings_window(&mut self, settings_ctx: &egui::Context, root_ctx: &egui::Context) {
        if settings_ctx.input(|i| i.viewport().close_requested()) {
            self.show_settings = false;
            self.config.save();
            return;
        }

        let mut config_changed = false;

        egui::TopBottomPanel::top("settings_tabs").show(settings_ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.settings_tab, SettingsTab::ApiFields, "API & Fields");
                ui.selectable_value(&mut self.settings_tab, SettingsTab::Appearance, "Layout & Colors");
                ui.selectable_value(&mut self.settings_tab, SettingsTab::System, "Window & Taskbar");
            });
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("settings_footer").show(settings_ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Refresh All Now").clicked() {
                    self.pending_refresh_all = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Exit API2UI").clicked() {
                        self.pending_exit = true;
                    }
                    if ui.button("Save & Close").clicked() {
                        self.config.save();
                        self.show_settings = false;
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(settings_ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match self.settings_tab {
                SettingsTab::ApiFields => {
                    ui.heading("1. Fetch Fields from an API (GET / POST)");
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("http_method_combo")
                            .width(64.0)
                            .selected_text(self.draft_req.method.as_str())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.draft_req.method, HttpMethod::Get, "GET");
                                ui.selectable_value(&mut self.draft_req.method, HttpMethod::Post, "POST");
                            });

                        let resp = ui.add_sized(
                            [(ui.available_width() - 102.0).max(120.0), 24.0],
                            egui::TextEdit::singleline(&mut self.draft_req.url)
                                .hint_text("https://api.example.com/v1/data"),
                        );
                        let trigger =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui
                            .add_enabled(!self.discovering, egui::Button::new("Fetch Fields"))
                            .clicked()
                            || trigger)
                            && !self.discovering
                        {
                            self.start_discovery(root_ctx.clone());
                        }
                    });

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label("Auth:");
                        egui::ComboBox::from_id_salt("auth_type_combo")
                            .width(165.0)
                            .selected_text(self.draft_req.auth_type.label())
                            .show_ui(ui, |ui| {
                                for variant in [
                                    AuthType::None,
                                    AuthType::Bearer,
                                    AuthType::Basic,
                                    AuthType::ApiKeyHeader,
                                    AuthType::ApiKeyQuery,
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut self.draft_req.auth_type,
                                            variant,
                                            variant.label(),
                                        )
                                        .changed()
                                    {
                                        if variant == AuthType::ApiKeyHeader
                                            && self.draft_req.auth_key.is_empty()
                                        {
                                            self.draft_req.auth_key = "X-API-Key".to_string();
                                        } else if variant == AuthType::ApiKeyQuery
                                            && (self.draft_req.auth_key.is_empty()
                                                || self.draft_req.auth_key == "X-API-Key")
                                        {
                                            self.draft_req.auth_key = "api_key".to_string();
                                        }
                                    }
                                }
                            });

                        if self.draft_req.auth_type != AuthType::None {
                            ui.checkbox(&mut self.show_auth_secret, "Show secret");
                        }
                    });

                    match self.draft_req.auth_type {
                        AuthType::None => {}
                        AuthType::Bearer => {
                            ui.horizontal(|ui| {
                                ui.label("Token:");
                                ui.add_sized(
                                    [ui.available_width().max(160.0), 22.0],
                                    egui::TextEdit::singleline(&mut self.draft_req.auth_secret)
                                        .password(!self.show_auth_secret)
                                        .hint_text("Bearer token"),
                                );
                            });
                        }
                        AuthType::Basic => {
                            ui.horizontal(|ui| {
                                ui.label("User:");
                                ui.add_sized(
                                    [180.0, 22.0],
                                    egui::TextEdit::singleline(&mut self.draft_req.auth_key)
                                        .hint_text("Username"),
                                );
                                ui.label("Pass:");
                                ui.add_sized(
                                    [ui.available_width().max(120.0), 22.0],
                                    egui::TextEdit::singleline(&mut self.draft_req.auth_secret)
                                        .password(!self.show_auth_secret)
                                        .hint_text("Password"),
                                );
                            });
                        }
                        AuthType::ApiKeyHeader | AuthType::ApiKeyQuery => {
                            let key_label = if self.draft_req.auth_type == AuthType::ApiKeyHeader {
                                "Header:"
                            } else {
                                "Param:"
                            };
                            ui.horizontal(|ui| {
                                ui.label(key_label);
                                ui.add_sized(
                                    [150.0, 22.0],
                                    egui::TextEdit::singleline(&mut self.draft_req.auth_key)
                                        .hint_text("X-API-Key"),
                                );
                                ui.label("Value:");
                                ui.add_sized(
                                    [ui.available_width().max(120.0), 22.0],
                                    egui::TextEdit::singleline(&mut self.draft_req.auth_secret)
                                        .password(!self.show_auth_secret)
                                        .hint_text("Key value"),
                                );
                            });
                        }
                    }

                    if self.draft_req.method == HttpMethod::Post {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("POST Body Type:");
                            egui::ComboBox::from_id_salt("body_type_combo")
                                .width(220.0)
                                .selected_text(self.draft_req.body_type.label())
                                .show_ui(ui, |ui| {
                                    for bt in [
                                        BodyContentType::Json,
                                        BodyContentType::FormUrlEncoded,
                                        BodyContentType::PlainText,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.draft_req.body_type,
                                            bt,
                                            bt.label(),
                                        );
                                    }
                                });
                        });
                        ui.add_sized(
                            [ui.available_width(), 64.0],
                            egui::TextEdit::multiline(&mut self.draft_req.body)
                                .code_editor()
                                .hint_text("{\"query\": \"value\"}"),
                        );
                    }

                    ui.add_space(4.0);
                    egui::CollapsingHeader::new("Custom Headers (optional)")
                        .default_open(!self.draft_req.extra_headers.trim().is_empty())
                        .show(ui, |ui| {
                            ui.weak("One header per line in 'Key: Value' format:");
                            ui.add_sized(
                                [ui.available_width(), 48.0],
                                egui::TextEdit::multiline(&mut self.draft_req.extra_headers)
                                    .code_editor()
                                    .hint_text("Accept-Language: fa-IR\nX-Custom-Header: 123"),
                            );
                        });

                    if self.discovering {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Fetching JSON fields...");
                        });
                    }
                    if let Some(err) = &self.discovery_error {
                        ui.colored_label(
                            egui::Color32::from_rgb(240, 90, 90),
                            prepare_display_text(err),
                        );
                    }

                    if !self.discovered_fields.is_empty() {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(format!("Discovered {} fields:", self.discovered_fields.len()));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.field_filter)
                                    .hint_text("Filter field path or value..."),
                            );
                        });

                        let filter = self.field_filter.to_lowercase();
                        let mut to_add: Option<(String, String)> = None;

                        ui.push_id("discovered_scroll", |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(165.0)
                                .show(ui, |ui| {
                                    egui::Grid::new("discovered_grid")
                                        .striped(true)
                                        .num_columns(3)
                                        .show(ui, |ui| {
                                            ui.strong("JSON Field Path");
                                            ui.strong("Current Value");
                                            ui.strong("Action");
                                            ui.end_row();

                                            for (path, sample) in &self.discovered_fields {
                                                if !filter.is_empty()
                                                    && !path.to_lowercase().contains(&filter)
                                                    && !sample.to_lowercase().contains(&filter)
                                                {
                                                    continue;
                                                }
                                                ui.monospace(prepare_display_text(path));
                                                let preview =
                                                    prepare_display_text(&truncate_chars(sample, 40));
                                                ui.label(preview);
                                                if ui.button("Add").clicked() {
                                                    to_add = Some((path.clone(), sample.clone()));
                                                }
                                                ui.end_row();
                                            }
                                        });
                                });
                        });

                        if let Some((path, sample)) = to_add {
                            if let Some(spec) = &self.discovered_spec {
                                let id = self.config.next_field_id;
                                self.config.next_field_id += 1;
                                let label = default_label_for_path(&path);
                                self.config.fields.push(ApiField {
                                    id,
                                    req: spec.clone(),
                                    json_path: path,
                                    label,
                                    interval_secs: 60,
                                });
                                self.field_runtime.insert(
                                    id,
                                    FieldRuntime {
                                        value: sample,
                                        error: None,
                                        last_fetch: Some(Instant::now()),
                                        in_flight: false,
                                    },
                                );
                                config_changed = true;
                            }
                        }
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.heading("2. Active Displayed Fields");
                    ui.add_space(4.0);

                    if self.config.fields.is_empty() {
                        ui.weak(
                            "No fields added yet. Fetch an API URL above and click Add on any field.",
                        );
                    } else {
                        let mut remove_idx: Option<usize> = None;
                        let mut move_up_idx: Option<usize> = None;
                        let mut move_down_idx: Option<usize> = None;
                        let mut load_spec: Option<ApiRequestSpec> = None;
                        let len = self.config.fields.len();

                        for (idx, field) in self.config.fields.iter_mut().enumerate() {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Label:");
                                    if ui
                                        .add_sized(
                                            [150.0, 22.0],
                                            egui::TextEdit::singleline(&mut field.label),
                                        )
                                        .changed()
                                    {
                                        config_changed = true;
                                    }

                                    ui.label("Interval (s):");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut field.interval_secs)
                                                .range(1..=86400)
                                                .speed(1),
                                        )
                                        .changed()
                                    {
                                        config_changed = true;
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.button("Delete").clicked() {
                                                remove_idx = Some(idx);
                                            }
                                            if idx + 1 < len && ui.button("Down").clicked() {
                                                move_down_idx = Some(idx);
                                            }
                                            if idx > 0 && ui.button("Up").clicked() {
                                                move_up_idx = Some(idx);
                                            }
                                            if ui
                                                .button("Reuse API")
                                                .on_hover_text(
                                                    "Load this field's URL, method, auth & body into section 1",
                                                )
                                                .clicked()
                                            {
                                                load_spec = Some(field.req.clone());
                                            }
                                        },
                                    );
                                });

                                ui.horizontal(|ui| {
                                    ui.weak("Field:");
                                    ui.monospace(prepare_display_text(&field.json_path));
                                    if let Some(rt) = self.field_runtime.get(&field.id) {
                                        ui.weak("|");
                                        if let Some(err) = &rt.error {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(240, 90, 90),
                                                prepare_display_text(&truncate_chars(err, 60)),
                                            );
                                        } else {
                                            ui.label(format!(
                                                "Value: {}",
                                                prepare_display_text(&truncate_chars(&rt.value, 60))
                                            ));
                                        }
                                    }
                                });
                                ui.weak(format!(
                                    "[{} | Auth: {}] {}",
                                    field.req.method.as_str(),
                                    field.req.auth_type.label(),
                                    field.req.url
                                ));
                            });
                            ui.add_space(4.0);
                        }

                        if let Some(spec) = load_spec {
                            self.draft_req = spec;
                        }
                        if let Some(i) = remove_idx {
                            let removed = self.config.fields.remove(i);
                            self.field_runtime.remove(&removed.id);
                            config_changed = true;
                        } else if let Some(i) = move_up_idx {
                            self.config.fields.swap(i, i - 1);
                            config_changed = true;
                        } else if let Some(i) = move_down_idx {
                            self.config.fields.swap(i, i + 1);
                            config_changed = true;
                        }
                    }
                }

                SettingsTab::Appearance => {
                    ui.heading("Fit-Content Layout");
                    ui.add_space(6.0);

                    egui::Grid::new("layout_settings_grid")
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Arrangement:");
                            ui.horizontal(|ui| {
                                config_changed |= ui
                                    .selectable_value(
                                        &mut self.config.layout_mode,
                                        LayoutMode::Row,
                                        "Single Row",
                                    )
                                    .changed();
                                config_changed |= ui
                                    .selectable_value(
                                        &mut self.config.layout_mode,
                                        LayoutMode::Column,
                                        "Single Column",
                                    )
                                    .changed();
                                config_changed |= ui
                                    .selectable_value(
                                        &mut self.config.layout_mode,
                                        LayoutMode::Grid,
                                        "Multi Row / Col",
                                    )
                                    .changed();
                            });
                            ui.end_row();

                            if self.config.layout_mode == LayoutMode::Grid {
                                ui.label("Columns per Row:");
                                config_changed |= ui
                                    .add(egui::Slider::new(&mut self.config.grid_columns, 1..=12))
                                    .changed();
                                ui.end_row();
                            }

                            ui.label("Label Placement:");
                            ui.horizontal(|ui| {
                                config_changed |= ui
                                    .selectable_value(
                                        &mut self.config.item_style,
                                        ItemStyle::Inline,
                                        "Inline (Label: Val)",
                                    )
                                    .changed();
                                config_changed |= ui
                                    .selectable_value(
                                        &mut self.config.item_style,
                                        ItemStyle::Stacked,
                                        "Stacked",
                                    )
                                    .changed();
                            });
                            ui.end_row();

                            ui.label("Font Size:");
                            config_changed |= ui
                                .add(egui::Slider::new(&mut self.config.font_size, 9.0..=32.0))
                                .changed();
                            ui.end_row();

                            ui.label("Custom UTF-8 Font (.ttf/.otf):");
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [240.0, 22.0],
                                    egui::TextEdit::singleline(&mut self.config.custom_font_path)
                                        .hint_text(r"Optional e.g. C:\Fonts\Vazirmatn.ttf"),
                                );
                                if ui.button("Apply Font").clicked() {
                                    self.font_status = configure_unicode_fonts(
                                        root_ctx,
                                        &self.config.custom_font_path,
                                    );
                                    config_changed = true;
                                }
                            });
                            ui.end_row();

                            if let Some(msg) = &self.font_status {
                                ui.label("");
                                ui.weak(msg);
                                ui.end_row();
                            }

                            ui.label("Horizontal Padding:");
                            config_changed |= ui
                                .add(egui::Slider::new(&mut self.config.pad_x, 2.0..=32.0))
                                .changed();
                            ui.end_row();

                            ui.label("Vertical Padding:");
                            config_changed |= ui
                                .add(egui::Slider::new(&mut self.config.pad_y, 2.0..=24.0))
                                .changed();
                            ui.end_row();

                            ui.label("Item Spacing:");
                            config_changed |= ui
                                .add(egui::Slider::new(&mut self.config.item_spacing, 2.0..=32.0))
                                .changed();
                            ui.end_row();

                            ui.label("Corner Rounding:");
                            config_changed |= ui
                                .add(egui::Slider::new(&mut self.config.rounding, 0.0..=20.0))
                                .changed();
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.heading("Colors");
                    ui.add_space(6.0);

                    egui::Grid::new("color_settings_grid")
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Background Color (with opacity):");
                            config_changed |= ui
                                .color_edit_button_srgba_unmultiplied(&mut self.config.bg_color)
                                .changed();
                            ui.end_row();

                            ui.label("Border Color:");
                            config_changed |= ui
                                .color_edit_button_srgba_unmultiplied(&mut self.config.border_color)
                                .changed();
                            ui.end_row();

                            ui.label("Label Text Color:");
                            config_changed |= ui
                                .color_edit_button_srgba_unmultiplied(&mut self.config.label_color)
                                .changed();
                            ui.end_row();

                            ui.label("Value Text Color:");
                            config_changed |= ui
                                .color_edit_button_srgba_unmultiplied(&mut self.config.text_color)
                                .changed();
                            ui.end_row();
                        });
                }

                SettingsTab::System => {
                    ui.heading("Window & Startup");
                    ui.add_space(6.0);

                    if ui
                        .checkbox(&mut self.config.always_on_top, "Always on Top")
                        .changed()
                    {
                        config_changed = true;
                    }

                    if ui
                        .checkbox(
                            &mut self.config.run_at_startup,
                            "Start automatically with Windows",
                        )
                        .changed()
                    {
                        match platform::set_run_at_startup(self.config.run_at_startup) {
                            Ok(()) => {
                                self.startup_status = Some(if self.config.run_at_startup {
                                    "Added to Windows startup.".to_string()
                                } else {
                                    "Removed from Windows startup.".to_string()
                                });
                                config_changed = true;
                            }
                            Err(e) => {
                                self.config.run_at_startup = !self.config.run_at_startup;
                                self.startup_status = Some(format!("Failed: {e}"));
                            }
                        }
                    }

                    if let Some(msg) = &self.startup_status {
                        ui.weak(msg);
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "Saved Window Position: ({:.0}, {:.0})",
                            self.config.pos_x, self.config.pos_y
                        ));
                        if ui.button("Reset to (120, 120)").clicked() {
                            self.config.pos_x = 120.0;
                            self.config.pos_y = 120.0;
                            self.pending_reset_pos = true;
                            config_changed = true;
                        }
                    });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.heading("Windows 10 / 11 Taskbar Integration");
                    ui.add_space(4.0);
                    ui.weak(
                        "Pins directly onto the Windows 10/11 taskbar, stays visible after taskbar clicks, and auto-hides for fullscreen apps.",
                    );
                    ui.add_space(6.0);

                    egui::Grid::new("taskbar_settings_grid")
                        .num_columns(2)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Mode:");
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_value(
                                        &mut self.config.taskbar_mode,
                                        TaskbarDockMode::Off,
                                        "Floating Window",
                                    )
                                    .changed()
                                {
                                    config_changed = true;
                                    self.last_taskbar_sync =
                                        Instant::now() - Duration::from_secs(10);
                                }
                                if ui
                                    .selectable_value(
                                        &mut self.config.taskbar_mode,
                                        TaskbarDockMode::Taskbar,
                                        "Pin to Taskbar (Win 10/11)",
                                    )
                                    .changed()
                                {
                                    config_changed = true;
                                    self.last_taskbar_sync =
                                        Instant::now() - Duration::from_secs(10);
                                }
                            });
                            ui.end_row();

                            if self.config.taskbar_mode != TaskbarDockMode::Off {
                                ui.label("Taskbar Anchor:");
                                ui.horizontal(|ui| {
                                    config_changed |= ui
                                        .selectable_value(
                                            &mut self.config.taskbar_anchor,
                                            TaskbarAnchor::BeforeTray,
                                            "Before System Tray",
                                        )
                                        .changed();
                                    config_changed |= ui
                                        .selectable_value(
                                            &mut self.config.taskbar_anchor,
                                            TaskbarAnchor::LeftEdge,
                                            "Left Edge",
                                        )
                                        .changed();
                                    config_changed |= ui
                                        .selectable_value(
                                            &mut self.config.taskbar_anchor,
                                            TaskbarAnchor::CustomX,
                                            "Custom X",
                                        )
                                        .changed();
                                });
                                ui.end_row();

                                ui.label("Horizontal Offset (px):");
                                config_changed |= ui
                                    .add(egui::Slider::new(
                                        &mut self.config.taskbar_offset_x,
                                        -1200..=1200,
                                    ))
                                    .changed();
                                ui.end_row();

                                ui.label("Vertical Offset (px):");
                                config_changed |= ui
                                    .add(egui::Slider::new(
                                        &mut self.config.taskbar_offset_y,
                                        -20..=20,
                                    ))
                                    .changed();
                                ui.end_row();

                                ui.label("Fullscreen Behavior:");
                                config_changed |= ui
                                    .checkbox(
                                        &mut self.config.taskbar_hide_fullscreen,
                                        "Auto-hide when a fullscreen app is active",
                                    )
                                    .changed();
                                ui.end_row();
                            }
                        });

                    if config_changed && self.config.taskbar_mode != TaskbarDockMode::Off {
                        self.last_taskbar_sync = Instant::now() - Duration::from_secs(10);
                    }
                }
            });
        });

        if config_changed {
            self.config.save();
            root_ctx.request_repaint();
        }
    }
}

impl eframe::App for Api2UiApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.last_update_ms.store(now_epoch_ms(), Ordering::Relaxed);
        ctx.request_repaint_after(Duration::from_millis(200));

        self.handle_tray_commands(ctx);
        self.drain_worker_messages();

        // Handle exit immediately before doing any further UI/window work
        if self.pending_exit {
            self.exiting.store(true, Ordering::SeqCst);
            self.show_settings = false;
            self.config.save();
            self.platform.detach_if_needed();
            self.tray = None; // Immediately removes the tray icon
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let force_refresh = std::mem::take(&mut self.pending_refresh_all);
        self.poll_due_fields(ctx, force_refresh);

        // Apply always-on-top changes when floating
        if self.config.always_on_top != self.prev_always_on_top {
            self.prev_always_on_top = self.config.always_on_top;
            if self.config.taskbar_mode == TaskbarDockMode::Off {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                    if self.config.always_on_top {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    },
                ));
            }
        }

        if std::mem::take(&mut self.pending_reset_pos) {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                self.config.pos_x,
                self.config.pos_y,
            )));
        }

        // Remember window position when floating (ignoring minimized/off-screen coordinates)
        if self.config.taskbar_mode == TaskbarDockMode::Off && !self.platform.is_minimized() {
            if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                let (x, y) = (rect.min.x, rect.min.y);
                if platform::is_on_virtual_screen(x, y)
                    && ((x - self.last_saved_pos.0).abs() > 1.0
                        || (y - self.last_saved_pos.1).abs() > 1.0)
                {
                    self.config.pos_x = x;
                    self.config.pos_y = y;
                    if self.last_pos_save_time.elapsed() >= Duration::from_millis(500) {
                        self.last_saved_pos = (x, y);
                        self.last_pos_save_time = Instant::now();
                        self.config.save();
                    }
                }
            }
        }

        let mut measured_size = self.last_window_size;
        let mut right_clicked = false;
        let mut drag_started = false;
        let mut drag_delta_x = 0.0_f32;

        // When suppressed for fullscreen, skip drawing so the surface stays 100% transparent & click-through
        if !self.suppressed_for_fullscreen {
            let bg = egui::Color32::from_rgba_unmultiplied(
                self.config.bg_color[0],
                self.config.bg_color[1],
                self.config.bg_color[2],
                self.config.bg_color[3],
            );
            let border = egui::Color32::from_rgba_unmultiplied(
                self.config.border_color[0],
                self.config.border_color[1],
                self.config.border_color[2],
                self.config.border_color[3],
            );

            let frame = egui::Frame::none()
                .fill(bg)
                .stroke(egui::Stroke::new(1.0_f32, border))
                .rounding(egui::Rounding::same(self.config.rounding))
                .inner_margin(egui::Margin::symmetric(self.config.pad_x, self.config.pad_y));

            egui::Area::new(egui::Id::new("api2ui_widget_root"))
                .fixed_pos(egui::pos2(0.0, 0.0))
                .constrain(false)
                .show(ctx, |ui| {
                    let frame_resp = frame.show(ui, |ui| {
                        ui.spacing_mut().item_spacing =
                            egui::vec2(self.config.item_spacing, self.config.item_spacing * 0.5);

                        if self.config.fields.is_empty() {
                            let text_col = egui::Color32::from_rgba_unmultiplied(
                                self.config.text_color[0],
                                self.config.text_color[1],
                                self.config.text_color[2],
                                self.config.text_color[3],
                            );
                            ui.label(
                                egui::RichText::new("API2UI  •  Right-click for Settings")
                                    .font(egui::FontId::proportional(self.config.font_size))
                                    .color(text_col),
                            );
                        } else {
                            match self.config.layout_mode {
                                LayoutMode::Row => {
                                    ui.horizontal(|ui| {
                                        for field in &self.config.fields {
                                            self.render_field_cell(ui, field);
                                        }
                                    });
                                }
                                LayoutMode::Column => {
                                    ui.vertical(|ui| {
                                        for field in &self.config.fields {
                                            self.render_field_cell(ui, field);
                                        }
                                    });
                                }
                                LayoutMode::Grid => {
                                    let cols = self.config.grid_columns.max(1);
                                    egui::Grid::new("api2ui_field_grid")
                                        .spacing([
                                            self.config.item_spacing,
                                            self.config.item_spacing * 0.5,
                                        ])
                                        .show(ui, |ui| {
                                            for (idx, field) in self.config.fields.iter().enumerate()
                                            {
                                                self.render_field_cell(ui, field);
                                                if (idx + 1) % cols == 0 {
                                                    ui.end_row();
                                                }
                                            }
                                        });
                                }
                            }
                        }
                    });

                    let rect = frame_resp.response.rect;
                    measured_size = rect.size();

                    let interact = ui.interact(
                        rect,
                        egui::Id::new("api2ui_drag_and_context"),
                        egui::Sense::click_and_drag(),
                    );

                    if interact.drag_started_by(egui::PointerButton::Primary) {
                        drag_started = true;
                    }
                    if interact.dragged_by(egui::PointerButton::Primary) {
                        drag_delta_x = interact.drag_delta().x;
                    }
                    if interact.secondary_clicked() {
                        right_clicked = true;
                    }

                    #[cfg(not(target_os = "windows"))]
                    if self.show_fallback_menu {
                        egui::Window::new("menu")
                            .title_bar(false)
                            .fixed_pos(egui::pos2(4.0, 4.0))
                            .show(ctx, |ui| {
                                if ui.button("Settings...").clicked() {
                                    self.show_fallback_menu = false;
                                    self.apply_context_action(ContextAction::OpenSettings);
                                }
                                if ui.button("Refresh Now").clicked() {
                                    self.show_fallback_menu = false;
                                    self.apply_context_action(ContextAction::RefreshNow);
                                }
                                if ui.button("Exit").clicked() {
                                    self.show_fallback_menu = false;
                                    self.apply_context_action(ContextAction::Exit);
                                }
                            });
                    }
                });
        }

        // Handle dragging
        if self.config.taskbar_mode == TaskbarDockMode::Off {
            if drag_started {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        } else if drag_delta_x.abs() > 0.5 {
            self.config.taskbar_offset_x += (drag_delta_x * ctx.pixels_per_point()).round() as i32;
            self.last_taskbar_sync = Instant::now() - Duration::from_secs(10);
            self.config.save();
        }

        // Handle right-click context menu
        if right_clicked {
            #[cfg(target_os = "windows")]
            {
                if let Some(action) = self.platform.show_context_menu(
                    self.config.always_on_top,
                    self.config.taskbar_mode != TaskbarDockMode::Off,
                ) {
                    self.apply_context_action(action);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                self.show_fallback_menu = !self.show_fallback_menu;
            }
        }

        // Fit window tightly to rendered content
        let target_size = egui::vec2(
            measured_size.x.ceil().max(64.0),
            measured_size.y.ceil().max(24.0),
        );
        let size_changed =
            !self.suppressed_for_fullscreen && (target_size - self.last_window_size).length() > 1.5;
        if size_changed {
            self.last_window_size = target_size;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
        }

        // Sync Windows 10/11 taskbar docking
        let sync_interval = if self.config.taskbar_mode != TaskbarDockMode::Off {
            Duration::from_millis(200)
        } else {
            Duration::from_secs(2)
        };
        if size_changed || self.last_taskbar_sync.elapsed() >= sync_interval {
            self.last_taskbar_sync = Instant::now();
            let ppp = ctx.pixels_per_point();
            let phys_w = (self.last_window_size.x * ppp).ceil() as i32;
            let phys_h = (self.last_window_size.y * ppp).ceil() as i32;
            self.suppressed_for_fullscreen = self.platform.sync_taskbar(
                self.config.taskbar_mode,
                self.config.taskbar_anchor,
                self.config.taskbar_offset_x,
                self.config.taskbar_offset_y,
                self.config.taskbar_hide_fullscreen,
                phys_w,
                phys_h,
                self.config.always_on_top,
                (
                    (self.config.pos_x * ppp) as i32,
                    (self.config.pos_y * ppp) as i32,
                ),
            );
        }

        // Separate decorated OS window for Settings
        if self.show_settings {
            let root_ctx = ctx.clone();
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("api2ui_settings_viewport"),
                egui::ViewportBuilder::default()
                    .with_title("API2UI Settings")
                    .with_inner_size([700.0, 620.0])
                    .with_min_inner_size([560.0, 440.0])
                    .with_resizable(true)
                    .with_always_on_top(),
                |settings_ctx, _class| {
                    self.render_settings_window(settings_ctx, &root_ctx);
                },
            );
        }

        if self.pending_exit {
            self.exiting.store(true, Ordering::SeqCst);
            self.show_settings = false;
            self.config.save();
            self.platform.detach_if_needed();
            self.tray = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.exiting.store(true, Ordering::SeqCst);
        self.config.save();
        self.platform.detach_if_needed();
        self.tray = None;
    }
}

fn main() -> eframe::Result {
    let config = AppConfig::load();

    let viewport = egui::ViewportBuilder::default()
        .with_title(MAIN_WINDOW_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_position([config.pos_x, config.pos_y])
        .with_inner_size([220.0, 44.0])
        .with_window_level(if config.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        });

    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "API2UI",
        options,
        Box::new(move |cc| Ok(Box::new(Api2UiApp::new(cc, config)))),
    )
}
